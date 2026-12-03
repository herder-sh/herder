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

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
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

/// The host's route through its hub's WireGuard.
pub struct HubRoute {
    data_dir: PathBuf,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    up: Option<Up>,
    /// When the hub's address last failed, while it has not answered since.
    direct_failed: Option<Instant>,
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
    /// The route kept in `data_dir`.
    pub fn new(data_dir: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            data_dir,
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

    /// A connection to the herder port of the hub pinned to `hub` through its WireGuard, and
    /// the address it reaches; `None` when the host holds no enrollment with that hub.
    pub(super) async fn connect(&self, hub: &str) -> Result<Option<(TcpStream, SocketAddr)>> {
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
        let held = self
            .lock()
            .up
            .as_ref()
            .filter(|up| up.opened_with == enrollment)
            .map(|up| Arc::clone(&up.tunnel));
        let tunnel = match held {
            Some(tunnel) => tunnel,
            None => {
                let config = tunnel_config(&saved.private_key, &enrollment)?;
                let tunnel = Arc::new(Tunnel::open(config).await.with_context(|| {
                    format!("opening the hub's WireGuard at {}", enrollment.endpoint)
                })?);
                self.lock().up = Some(Up {
                    tunnel: Arc::clone(&tunnel),
                    opened_with: enrollment,
                });
                tunnel
            }
        };
        let stream = tunnel
            .connect(remote)
            .await
            .context("connecting through the hub's WireGuard")?;
        Ok(Some((stream, remote)))
    }

    /// The hub's address answered: closes the tunnel unless a connection still runs in it.
    pub(super) fn reached_directly(&self) {
        let mut state = self.lock();
        state.direct_failed = None;
        if state
            .up
            .as_ref()
            .is_some_and(|up| up.tunnel.connections() == 0)
        {
            state.up = None;
        }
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

    /// Whether the tunnel is open.
    pub fn is_up(&self) -> bool {
        self.lock().up.is_some()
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
        let route = HubRoute::new(dir.path().to_owned());
        let key = route.public_key().unwrap();
        assert_eq!(
            HubRoute::new(dir.path().to_owned()).public_key().unwrap(),
            key
        );
        assert!(route.connect("hub-a").await.unwrap().is_none());

        route
            .set_enrollment("hub-a", Some(enrollment("127.0.0.1:9")))
            .unwrap();
        let saved = route.load().unwrap().unwrap();
        assert_eq!(saved.enrolled.unwrap().hub, "hub-a");
        assert_eq!(route.public_key().unwrap(), key);
        // Another hub's connection does not go through hub A's tunnel.
        assert!(route.connect("hub-b").await.unwrap().is_none());

        route.set_enrollment("hub-a", None).unwrap();
        assert!(route.connect("hub-a").await.unwrap().is_none());
        assert!(!route.is_up());
    }

    /// After the hub's address failed, connections go through the tunnel first until it
    /// answers again.
    #[test]
    fn a_failed_address_puts_the_tunnel_first_until_it_answers() {
        let dir = tempfile::tempdir().unwrap();
        let route = HubRoute::new(dir.path().to_owned());
        assert!(!route.prefers_tunnel());
        route.direct_failed();
        assert!(route.prefers_tunnel());
        route.reached_directly();
        assert!(!route.prefers_tunnel());
    }
}
