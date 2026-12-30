//! A host's second way to its hub: herder's WireGuard on the hub (`docs/remote-access.md`),
//! for when the hub's address cannot be reached, as from a laptop away from the hub's network.
//!
//! The host enrolls a WireGuard key of its own with the hub, as a client device does
//! (`enroll_wireguard`), over each connection it makes to the hub, and keeps the enrollment
//! beside its device key in `hub-wireguard.json`, private to the daemon's user. A connection
//! that cannot be made at the hub's address is then made through the tunnel, to the hub's
//! herder port inside it, which serves it as any other: the same TLS, device key and
//! protocol. The tunnel opens with the first connection that needs it, and closes once none
//! uses it and the hub's address answers again. A hub with WireGuard off answers the
//! enrollment with `unsupported`, and the host forgets any it had.
//!
//! Without that enrollment, or when its tunnel fails, a connection goes through a WireGuard
//! config the user imported into herder on this machine (`herder vpn import`, kept in the
//! client profile's `wireguard.json`) whose `AllowedIPs` cover the hub's address: the same
//! "own VPN" the apps and the TUI on the machine reach the hub through.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use herder_client_core::wireguard::Tunnels;
use herder_protocol::WireGuardEnrollment;
use herder_wireguard::{KEEPALIVE, Key, TcpStream, Tunnel, TunnelConfig};
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use crate::data_dir::write_private;

/// Where the key and the enrollment are kept, in the data dir.
const FILE: &str = "hub-wireguard.json";

/// How long after the hub's address failed connections go through the tunnel first: away
/// from the hub's network, each would otherwise wait for the address to fail. Past it, the
/// next one tries the address again, as the host may be back.
const PREFER_TUNNEL: Duration = Duration::from_secs(5 * 60);

/// The host's route to its hub through the hub's WireGuard or one imported on its machine.
pub struct HubRoute {
    data_dir: PathBuf,
    /// The WireGuard configs imported on this machine, as tunnels shared with the connections
    /// the daemon opens for its clients: one tunnel per config.
    own_vpn: Option<Arc<Tunnels>>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    up: Option<Up>,
    /// The id of the imported config last used.
    imported: Option<String>,
    /// When the hub's address last failed, while it has not answered since.
    direct_failed: Option<Instant>,
    /// The way the last connection went.
    used: Option<Way>,
    /// The host's control link to the hub, once it has tried to connect.
    link: Option<LinkState>,
}

/// A way to the hub.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Way {
    /// At the hub's address.
    Address,
    /// Through the hub's own WireGuard, with the host's enrollment (`hub-wireguard.json`).
    HubWireguard,
    /// Through a WireGuard config imported on this machine (`herder vpn import`); its name
    /// when known.
    Imported {
        /// The config's name.
        name: Option<String>,
    },
}

/// A way a connection to the hub tried that failed, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tried {
    /// The way.
    pub way: Way,
    /// Why it failed.
    pub error: String,
}

/// The host's control link to its hub, as `herder doctor` reports it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkState {
    /// The way the link is connected; `None` while it is not.
    pub connected: Option<Way>,
    /// While not connected, the ways the last attempt tried and why each failed.
    pub tried: Vec<Tried>,
    /// While not connected, why the link last failed or dropped.
    pub error: Option<String>,
}

/// The tunnel while it is open.
struct Up {
    tunnel: Arc<Tunnel>,
    /// The enrollment it was opened with: another one, as after the hub's endpoint moved,
    /// opens it afresh.
    opened_with: WireGuardEnrollment,
}

/// What `hub-wireguard.json` holds.
#[derive(Clone, Serialize, Deserialize)]
struct Saved {
    /// The host's private WireGuard key, base64.
    private_key: String,
    /// The hub's answer to enrolling the key's public half, with the fingerprint of the hub
    /// that gave it: a host linked to another hub since has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    enrolled: Option<Enrolled>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Enrolled {
    hub: String,
    enrollment: WireGuardEnrollment,
}

impl HubRoute {
    /// The route kept in `data_dir`, also through `own_vpn`, the WireGuard configs imported
    /// on this machine.
    pub fn new(data_dir: PathBuf, own_vpn: Option<Arc<Tunnels>>) -> Arc<Self> {
        Arc::new(Self {
            data_dir,
            own_vpn,
            state: Mutex::default(),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        // Every change is a field write.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn load(&self) -> Result<Option<Saved>> {
        let path = self.data_dir.join(FILE);
        match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .with_context(|| format!("reading {}", path.display())),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err).with_context(|| format!("reading {}", path.display())),
        }
    }

    fn save(&self, saved: &Saved) -> Result<()> {
        write_private(&self.data_dir, FILE, &serde_json::to_vec_pretty(saved)?)
    }

    /// The public half of the host's key, to enroll; the key is made the first time.
    pub(super) fn public_key(&self) -> Result<String> {
        let saved = match self.load()? {
            Some(saved) => saved,
            None => {
                let key = Key::generate().map_err(|err| anyhow!(err))?;
                let saved = Saved {
                    private_key: key.to_base64(),
                    enrolled: None,
                };
                self.save(&saved)?;
                saved
            }
        };
        let key: Key = saved
            .private_key
            .parse()
            .map_err(|err: String| anyhow!(err))?;
        Ok(key.public().to_base64())
    }

    /// Keeps `enrollment`, the answer of the hub pinned to `hub`, or forgets the one kept when
    /// `None`: the hub's WireGuard is off.
    pub(super) fn set_enrollment(
        &self,
        hub: &str,
        enrollment: Option<WireGuardEnrollment>,
    ) -> Result<()> {
        let Some(mut saved) = self.load()? else {
            return Ok(());
        };
        saved.enrolled = enrollment.map(|enrollment| Enrolled {
            hub: hub.to_owned(),
            enrollment,
        });
        self.save(&saved)
    }

    /// A connection to the hub pinned to `hub` at `address` through a WireGuard, and the
    /// address it reaches: the hub's own, else an imported config's that covers `address`;
    /// `None` when there is neither.
    pub(super) async fn connect(
        &self,
        hub: &str,
        address: &str,
    ) -> Result<Option<(TcpStream, SocketAddr)>> {
        let connected = self.connect_trying(hub, address, &mut Vec::new()).await?;
        Ok(connected.map(|(stream, remote, _)| (stream, remote)))
    }

    /// [`Self::connect`], also the way it went; adds to `tried` each way that failed or was
    /// not there, and why.
    pub(super) async fn connect_trying(
        &self,
        hub: &str,
        address: &str,
        tried: &mut Vec<Tried>,
    ) -> Result<Option<(TcpStream, SocketAddr, Way)>> {
        let hub_failed = match self.through_hub(hub).await {
            Ok(Some((stream, remote))) => {
                self.lock().used = Some(Way::HubWireguard);
                return Ok(Some((stream, remote, Way::HubWireguard)));
            }
            Ok(None) => {
                tried.push(Tried {
                    way: Way::HubWireguard,
                    error: "not enrolled with this hub".to_owned(),
                });
                None
            }
            Err(err) => {
                tried.push(Tried {
                    way: Way::HubWireguard,
                    error: format!("{err:#}"),
                });
                Some(err)
            }
        };
        match self.through_imported(address).await {
            Ok(Ok(connected)) => Ok(Some(connected)),
            Ok(Err(absent)) => {
                tried.push(Tried {
                    way: Way::Imported { name: None },
                    error: absent,
                });
                hub_failed.map_or(Ok(None), Err)
            }
            Err(err) => {
                tried.push(Tried {
                    way: Way::Imported { name: None },
                    error: format!("{err:#}"),
                });
                Err(match hub_failed {
                    Some(hub_failed) => hub_failed.context(format!("{err:#}")),
                    None => err,
                })
            }
        }
    }

    /// A connection to `address` through the first WireGuard config imported on this machine
    /// whose `AllowedIPs` cover it; why there is none, when none does or `address` is not an
    /// IP address.
    async fn through_imported(
        &self,
        address: &str,
    ) -> Result<Result<(TcpStream, SocketAddr, Way), String>> {
        let Some(own_vpn) = &self.own_vpn else {
            return Ok(Err("none imported on this machine".to_owned()));
        };
        let Ok(remote) = address.parse::<SocketAddr>() else {
            return Ok(Err(format!("{address} is not an IP address")));
        };
        let Some((id, name, stream)) = own_vpn
            .connect_covering(address)
            .await
            .context("through the imported WireGuard")?
        else {
            return Ok(Err(format!(
                "none imported on this machine covers {address}"
            )));
        };
        let way = Way::Imported { name: Some(name) };
        let mut state = self.lock();
        state.used = Some(way.clone());
        state.imported = Some(id);
        Ok(Ok((stream, remote, way)))
    }

    /// A connection to the herder port of the hub pinned to `hub` through its WireGuard, and
    /// the address it reaches; `None` when the host holds no enrollment with that hub.
    pub(super) async fn through_hub(&self, hub: &str) -> Result<Option<(TcpStream, SocketAddr)>> {
        let Some(saved) = self.load()? else {
            return Ok(None);
        };
        let Some(enrolled) = saved.enrolled.filter(|enrolled| enrolled.hub == hub) else {
            return Ok(None);
        };
        let enrollment = enrolled.enrollment;
        let remote: SocketAddr = enrollment
            .hub_address
            .parse()
            .with_context(|| format!("{} is not an IP address and port", enrollment.hub_address))?;
        let tunnel = self.tunnel(&saved.private_key, enrollment).await?;
        let stream = tunnel
            .connect(remote)
            .await
            .context("connecting through the hub's WireGuard")?;
        Ok(Some((stream, remote)))
    }

    /// The tunnel of `enrollment`, opened unless it is up.
    async fn tunnel(
        &self,
        private_key: &str,
        enrollment: WireGuardEnrollment,
    ) -> Result<Arc<Tunnel>> {
        let held = self
            .lock()
            .up
            .as_ref()
            .filter(|up| up.opened_with == enrollment)
            .map(|up| Arc::clone(&up.tunnel));
        if let Some(tunnel) = held {
            return Ok(tunnel);
        }
        let config = tunnel_config(private_key, &enrollment)?;
        let tunnel =
            Arc::new(Tunnel::open(config).await.with_context(|| {
                format!("opening the hub's WireGuard at {}", enrollment.endpoint)
            })?);
        let mut state = self.lock();
        // Another connection may have opened it meanwhile: the first one stays, as replacing it
        // would close it under that connection.
        if let Some(up) = &state.up
            && up.opened_with == enrollment
        {
            return Ok(Arc::clone(&up.tunnel));
        }
        state.up = Some(Up {
            tunnel: Arc::clone(&tunnel),
            opened_with: enrollment,
        });
        Ok(tunnel)
    }

    /// The hub's address answered: closes the tunnel unless a connection still runs in it.
    pub(super) fn reached_directly(&self) {
        let mut state = self.lock();
        state.direct_failed = None;
        state.used = Some(Way::Address);
        if state
            .up
            .as_ref()
            .is_some_and(|up| up.tunnel.connections() == 0)
        {
            state.up = None;
        }
        // An imported config's tunnel closes once idle, with the others the daemon holds.
        state.imported = None;
    }

    /// The hub's address did not answer.
    pub(super) fn direct_failed(&self) {
        self.lock().direct_failed.get_or_insert_with(Instant::now);
    }

    /// Whether to try the tunnel before the hub's address: it failed a short while ago.
    pub(super) fn prefers_tunnel(&self) -> bool {
        self.lock()
            .direct_failed
            .is_some_and(|since| since.elapsed() < PREFER_TUNNEL)
    }

    /// The way the last connection to the hub went, for the log: `false` at its address,
    /// `hub` through its WireGuard, `imported:<name>` through the config imported as `<name>`.
    pub fn used(&self) -> String {
        match &self.lock().used {
            None | Some(Way::Address) => "false".to_owned(),
            Some(Way::HubWireguard) => "hub".to_owned(),
            Some(Way::Imported { name }) => format!("imported:{}", name.as_deref().unwrap_or("")),
        }
    }

    /// The host's control link connected, by `way`.
    pub(super) fn link_connected(&self, way: Way) {
        self.lock().link = Some(LinkState {
            connected: Some(way),
            tried: Vec::new(),
            error: None,
        });
    }

    /// The host's control link failed or dropped, with `error`, after trying the ways in
    /// `tried`: none when it dropped once connected.
    pub(super) fn link_failed(&self, error: String, tried: Vec<Tried>) {
        self.lock().link = Some(LinkState {
            connected: None,
            tried,
            error: Some(error),
        });
    }

    /// The host's control link is to start afresh, as it links anew: what the last one heard
    /// no longer holds.
    pub(super) fn link_reset(&self) {
        self.lock().link = None;
    }

    /// The host's control link to the hub; `None` before it first tried.
    pub fn link(&self) -> Option<LinkState> {
        self.lock().link.clone()
    }

    /// Whether a tunnel is open.
    pub fn is_up(&self) -> bool {
        let state = self.lock();
        let imported = state.imported.as_ref().zip(self.own_vpn.as_ref());
        state.up.is_some() || imported.is_some_and(|(id, own_vpn)| own_vpn.is_up(id))
    }
}

/// What `herder-wireguard` opens the tunnel with.
fn tunnel_config(private_key: &str, enrollment: &WireGuardEnrollment) -> Result<TunnelConfig> {
    let key = |text: &str| text.parse::<Key>().map_err(|err| anyhow!(err));
    let address = enrollment
        .address
        .parse()
        .with_context(|| format!("{} is not an IP address", enrollment.address))?;
    Ok(TunnelConfig {
        private_key: key(private_key)?,
        peer_public_key: key(&enrollment.hub_public_key)?,
        preshared_key: None,
        endpoint: enrollment.endpoint.clone(),
        addresses: vec![(address, 32)],
        persistent_keepalive: KEEPALIVE,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enrollment(endpoint: &str) -> WireGuardEnrollment {
        WireGuardEnrollment {
            endpoint: endpoint.into(),
            hub_public_key: Key::generate().unwrap().public().to_base64(),
            address: "10.247.0.3".into(),
            hub_address: "10.247.0.1:7447".into(),
        }
    }

    /// The key is made once and kept; an enrollment is used only with the hub that gave it,
    /// and forgotten when the hub says its WireGuard is off.
    #[tokio::test]
    async fn the_key_stays_and_an_enrollment_is_the_hubs_that_gave_it() {
        let dir = tempfile::tempdir().unwrap();
        let route = HubRoute::new(dir.path().to_owned(), None);
        let key = route.public_key().unwrap();
        assert_eq!(
            HubRoute::new(dir.path().to_owned(), None)
                .public_key()
                .unwrap(),
            key
        );
        assert!(
            route
                .connect("hub-a", "192.0.2.1:7447")
                .await
                .unwrap()
                .is_none()
        );

        route
            .set_enrollment("hub-a", Some(enrollment("127.0.0.1:9")))
            .unwrap();
        let saved = route.load().unwrap().unwrap();
        assert_eq!(saved.enrolled.unwrap().hub, "hub-a");
        assert_eq!(route.public_key().unwrap(), key);
        // Another hub's connection does not go through hub A's tunnel.
        assert!(
            route
                .connect("hub-b", "192.0.2.1:7447")
                .await
                .unwrap()
                .is_none()
        );

        route.set_enrollment("hub-a", None).unwrap();
        assert!(
            route
                .connect("hub-a", "192.0.2.1:7447")
                .await
                .unwrap()
                .is_none()
        );
        assert!(!route.is_up());
    }

    /// What the control link heard holds until it links anew.
    #[test]
    fn the_link_state_is_what_the_control_link_last_heard_until_it_links_anew() {
        let dir = tempfile::tempdir().unwrap();
        let route = HubRoute::new(dir.path().to_owned(), None);
        assert_eq!(route.link(), None);
        route.link_connected(Way::HubWireguard);
        assert_eq!(route.link().unwrap().connected, Some(Way::HubWireguard));
        let tried = vec![Tried {
            way: Way::Address,
            error: "no answer in 5s".into(),
        }];
        route.link_failed("no answer in 5s".into(), tried.clone());
        let link = route.link().unwrap();
        assert_eq!(link.connected, None);
        assert_eq!(link.tried, tried);
        assert_eq!(link.error.as_deref(), Some("no answer in 5s"));
        route.link_reset();
        assert_eq!(route.link(), None);
    }

    /// Two connections at once, as the host's link and the web app's when the hub's address
    /// fails, share one tunnel: a second would close the first under its connection.
    #[tokio::test]
    async fn connections_at_once_share_one_tunnel() {
        let dir = tempfile::tempdir().unwrap();
        let route = HubRoute::new(dir.path().to_owned(), None);
        let key = Key::generate().unwrap().to_base64();
        // A name to look up, so both are opening theirs before either has it.
        let enrollment = enrollment("localhost:9");
        let (one, other) = tokio::join!(
            route.tunnel(&key, enrollment.clone()),
            route.tunnel(&key, enrollment)
        );
        assert!(Arc::ptr_eq(&one.unwrap(), &other.unwrap()));
    }

    /// After the hub's address failed, connections go through the tunnel first until it
    /// answers again.
    #[test]
    fn a_failed_address_puts_the_tunnel_first_until_it_answers() {
        let dir = tempfile::tempdir().unwrap();
        let route = HubRoute::new(dir.path().to_owned(), None);
        assert!(!route.prefers_tunnel());
        route.direct_failed();
        assert!(route.prefers_tunnel());
        route.reached_directly();
        assert!(!route.prefers_tunnel());
    }
}
