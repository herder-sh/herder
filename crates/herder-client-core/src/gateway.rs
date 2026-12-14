//! This device's herder daemon as the way out for every connection the client makes
//! (`docs/remote-access.md`, The daemon is the brain).
//!
//! Where a daemon of the user's runs on the device itself (a Mac with herder's background
//! service, a Linux box with `herder service install`), that daemon owns every outside
//! connection: its routes, the WireGuard configs imported on the device, herder's WireGuard on
//! the hub. The client then opens no socket of its own to another machine. It asks the daemon,
//! over loopback and signed in to it as its owner, for a stream to the address
//! ([`RelayRoute::Gateway`]), and runs its own TLS to the machine inside that stream, so the
//! daemon carries ciphertext only and grants nothing.
//!
//! The client finds the daemon by trying each of its machines at this device's loopback,
//! pinned to the machine's certificate, on the ports its addresses name and herder's own. It
//! looks once per list of machines, and again at a wake. A daemon that does not take the
//! client as a gateway (a hub, a daemon from before, or one the device is no owner of) is not
//! used. One that does not answer at all, as when its service is stopped, leaves the client
//! connecting directly, as it does where no daemon runs, and saying so
//! ([`GatewayState::Down`]) until it answers again. iOS runs no daemon, so it never looks.

use std::collections::{BTreeSet, HashMap};
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::task::{Context, Poll};
use std::time::Duration;

use anyhow::Context as _;
use herder_protocol::{HostId, RelayError, RelayErrorCode, RelayRoute};
use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_tungstenite::tungstenite;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

use crate::address;
use crate::auth::{DeviceKey, client_config};
use crate::profile::SavedMachine;
use crate::supervisor::Supervisor;
use crate::tunnel::{self, Frames, Io};

/// How long the daemon on this device gets to take a connection: it is on loopback.
const LOCAL_TIMEOUT: Duration = Duration::from_secs(2);

/// The port a daemon listens on unless its config says otherwise.
const DEFAULT_PORT: u16 = 7447;

/// What a daemon is asked for to tell whether it takes this client as a gateway: port 0, of no
/// machine, so it dials nothing. A gateway answers that it opens no connection there; a hub, a
/// daemon from before or one this device is no owner of refuses the request itself.
const PROBE: &str = "127.0.0.1:0";

/// How this client's connections to other machines leave the device.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum GatewayState {
    /// Each on its own: no herder daemon of the user's runs on this device, as on an iPhone.
    #[default]
    Direct,
    /// Through the herder daemon on this device, the machine `host_id`, which owns every
    /// route, VPN and tunnel.
    Through {
        /// The machine whose daemon runs on this device.
        host_id: HostId,
    },
    /// Directly for now: the herder daemon on this device, the machine `host_id`, does not
    /// answer, as when its service is stopped. Its connections go back through it once it does.
    Down {
        /// The machine whose daemon runs on this device.
        host_id: HostId,
        /// Why it did not answer.
        error: String,
    },
}

/// The daemons on this device the client found, and whether the one in use answers.
#[derive(Default)]
pub(crate) struct Gateway {
    /// The client's machines, among which the daemon on this device is looked for.
    machines: OnceLock<Weak<Mutex<Vec<Arc<Supervisor>>>>>,
    /// Told when the state changes, for the apps to show it.
    changed: OnceLock<Arc<watch::Sender<u64>>>,
    state: Mutex<State>,
    /// Held while looking, so connections that wait for it look once.
    looking: tokio::sync::Mutex<()>,
    /// How many streams through the daemon each imported WireGuard tunnel carries now.
    carried: Carried,
}

type Carried = Arc<Mutex<HashMap<String, usize>>>;

#[derive(Default)]
struct State {
    /// The machines the daemons were looked for among; `None` to look again.
    looked_among: Option<BTreeSet<HostId>>,
    /// The daemons on this device, of the client's machines, that may take it, in its order.
    found: Vec<Local>,
    /// Why the first of `found` last did not answer, while it has not since.
    down: Option<String>,
}

/// A daemon on this device: one of the client's machines, at a loopback address.
#[derive(Clone)]
struct Local {
    host_id: HostId,
    address: String,
    fingerprint: String,
    device_key: String,
}

/// Why a stream through a daemon on this device was not opened.
enum Failure {
    /// The daemon did not answer: the client connects directly meanwhile.
    Down(anyhow::Error),
    /// The daemon takes no client as a gateway, or not this one.
    NotAGateway,
    /// The daemon could not reach the address: the route failed.
    Refused(anyhow::Error),
    /// The daemon opens no connection to the address: it is of no machine in the device's
    /// profile, as one being signed in to. The client opens it itself.
    Unknown,
}

impl Gateway {
    /// Looks for the daemon on this device among `machines`, telling `changed` what it finds.
    pub(crate) fn serve(
        &self,
        machines: Weak<Mutex<Vec<Arc<Supervisor>>>>,
        changed: Arc<watch::Sender<u64>>,
    ) {
        let _ = self.machines.set(machines);
        let _ = self.changed.set(changed);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        // Every change leaves the state whole.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Has the next connection look for the daemon again, as after the device woke.
    pub(crate) fn look_again(&self) {
        self.lock().looked_among = None;
    }

    /// How connections leave the device now.
    pub(crate) fn state(&self) -> GatewayState {
        let state = self.lock();
        match (state.found.first(), &state.down) {
            (None, _) => GatewayState::Direct,
            (Some(local), None) => GatewayState::Through {
                host_id: local.host_id.clone(),
            },
            (Some(local), Some(error)) => GatewayState::Down {
                host_id: local.host_id.clone(),
                error: error.clone(),
            },
        }
    }

    /// Whether a stream through the daemon runs in the imported WireGuard tunnel `id`.
    pub(crate) fn carries(&self, id: &str) -> bool {
        self.carried
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .is_some_and(|streams| *streams > 0)
    }

    /// A stream to `target`, an address of `machine` (`None` for one being signed in to),
    /// through the daemon on this device; `None` when the client connects directly: no daemon
    /// runs here, it is `machine` itself, or it does not answer.
    pub(crate) async fn open(
        &self,
        machine: Option<&HostId>,
        target: &str,
    ) -> Option<anyhow::Result<Box<dyn Io>>> {
        if cfg!(target_os = "ios") {
            return None;
        }
        let found = self.found().await;
        // The daemon itself is reached at its own addresses.
        if found.iter().any(|local| Some(&local.host_id) == machine) {
            return None;
        }
        for local in found {
            match stream(&local, target).await {
                Ok(stream) => {
                    self.answered();
                    return Some(Ok(self.carry(stream, target)));
                }
                Err(Failure::Refused(err)) => {
                    self.answered();
                    return Some(Err(err));
                }
                Err(Failure::Unknown) => {
                    self.answered();
                    return None;
                }
                Err(Failure::NotAGateway) => {
                    self.lock()
                        .found
                        .retain(|kept| kept.host_id != local.host_id);
                    self.tell();
                }
                Err(Failure::Down(err)) => {
                    let error = format!("{err:#}");
                    let mut state = self.lock();
                    let changed = state.down.as_ref() != Some(&error);
                    state.down = Some(error);
                    drop(state);
                    if changed {
                        tracing::info!(
                            host = %local.host_id,
                            "this device's herder does not answer; connecting directly: {err:#}"
                        );
                        self.tell();
                    }
                    return None;
                }
            }
        }
        None
    }

    /// The daemon in use answered.
    fn answered(&self) {
        if self.lock().down.take().is_some() {
            self.tell();
        }
    }

    fn tell(&self) {
        if let Some(changed) = self.changed.get() {
            changed.send_modify(|version| *version += 1);
        }
    }

    /// `stream`, counted for the imported tunnel `target` goes through while it is open.
    fn carry(&self, stream: Box<dyn Io>, target: &str) -> Box<dyn Io> {
        let tunnel = address::wireguard(target)
            .map(|(tunnel, _)| tunnel)
            .filter(|tunnel| *tunnel != crate::wireguard::HUB);
        let Some(tunnel) = tunnel else {
            return stream;
        };
        *self
            .carried
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(tunnel.to_owned())
            .or_default() += 1;
        Box::new(Counted {
            stream,
            carried: Arc::clone(&self.carried),
            tunnel: tunnel.to_owned(),
        })
    }

    /// The daemons on this device among the client's machines, looked for when the machines
    /// changed since, or after a wake.
    async fn found(&self) -> Vec<Local> {
        let machines: Vec<SavedMachine> = self
            .machines
            .get()
            .and_then(Weak::upgrade)
            .map(|machines| {
                // Every update leaves the list whole, so a poisoned list is consistent.
                let machines = machines.lock().unwrap_or_else(PoisonError::into_inner);
                machines.iter().map(|machine| machine.saved()).collect()
            })
            .unwrap_or_default();
        let among: BTreeSet<HostId> = machines.iter().map(|m| m.host_id.clone()).collect();
        let current = |state: &State| state.looked_among.as_ref() == Some(&among);
        {
            let state = self.lock();
            if current(&state) {
                return state.found.clone();
            }
        }
        let _looking = self.looking.lock().await;
        {
            let state = self.lock();
            if current(&state) {
                return state.found.clone();
            }
        }
        let mut found = look(&machines).await;
        let mut state = self.lock();
        // A daemon found before that nothing answers for now, as its service stopped, is
        // still this device's: it is down, not gone.
        if found.is_empty()
            && let Some(before) = state.found.first()
            && among.contains(&before.host_id)
        {
            found.push(before.clone());
            state
                .down
                .get_or_insert_with(|| "it does not answer".to_owned());
        }
        let before: Vec<HostId> = state.found.iter().map(|l| l.host_id.clone()).collect();
        state.looked_among = Some(among);
        state.found.clone_from(&found);
        let changed = before != found.iter().map(|l| l.host_id.clone()).collect::<Vec<_>>();
        if changed {
            state.down = None;
        }
        drop(state);
        if changed {
            for local in &found {
                tracing::info!(host = %local.host_id, address = local.address, "found this device's herder");
            }
            self.tell();
        }
        found
    }
}

/// The daemons among `machines` that run on this device and take this client as a gateway:
/// each that answers at loopback pinned to its certificate, on a port one of the machines'
/// addresses names or herder's own, and answers a gateway request ([`PROBE`]).
async fn look(machines: &[SavedMachine]) -> Vec<Local> {
    if cfg!(target_os = "ios") {
        return Vec::new();
    }
    let ports: BTreeSet<u16> = machines
        .iter()
        .flat_map(|machine| machine.addresses.iter())
        .filter(|address| !address.contains("://"))
        .filter_map(|address| address.rsplit_once(':')?.1.parse().ok())
        .chain([DEFAULT_PORT])
        .collect();
    let listening = futures_util::future::join_all(ports.into_iter().map(|port| async move {
        let reached = tokio::time::timeout(LOCAL_TIMEOUT, TcpStream::connect(("127.0.0.1", port)));
        matches!(reached.await, Ok(Ok(_))).then_some(port)
    }))
    .await;
    let listening: Vec<u16> = listening.into_iter().flatten().collect();
    let mut found = Vec::new();
    for machine in machines {
        for port in &listening {
            let local = Local {
                host_id: machine.host_id.clone(),
                address: format!("127.0.0.1:{port}"),
                fingerprint: machine.fingerprint.clone(),
                device_key: machine.device_key.clone(),
            };
            match stream(&local, PROBE).await {
                Ok(_) | Err(Failure::Refused(_) | Failure::Unknown) => {
                    found.push(local);
                    break;
                }
                // The machine is here, and no gateway.
                Err(Failure::NotAGateway) => break,
                Err(Failure::Down(_)) => {}
            }
        }
    }
    found
}

/// The TLS to `local`, pinned to its certificate.
async fn secure(local: &Local) -> anyhow::Result<TlsStream<TcpStream>> {
    let device = DeviceKey::from_pem(&local.device_key)?;
    let connector = TlsConnector::from(Arc::new(client_config(&local.fingerprint, &device)?));
    let reaching = async {
        let tcp = TcpStream::connect(&local.address)
            .await
            .context("connecting")?;
        tcp.set_nodelay(true)?;
        // The certificate is pinned by fingerprint, so the name is never checked.
        let name = ServerName::try_from("herder").context("the TLS server name")?;
        connector.connect(name, tcp).await.context("TLS")
    };
    tokio::time::timeout(LOCAL_TIMEOUT, reaching)
        .await
        .unwrap_or_else(|_| Err(anyhow::anyhow!("no answer in {LOCAL_TIMEOUT:?}")))
}

/// A stream to `target` through `local`, once the daemon reached it.
async fn stream(local: &Local, target: &str) -> Result<Box<dyn Io>, Failure> {
    let tls = secure(local).await.map_err(|err| {
        Failure::Down(err.context(format!("this device's herder at {}", local.address)))
    })?;
    let url = format!(
        "wss://herder{}",
        RelayRoute::Gateway(target.to_owned()).path()
    );
    let request = url
        .into_client_request()
        .map_err(|err| Failure::Refused(err.into()))?;
    match tokio_tungstenite::client_async_with_config(request, tls, Some(tunnel::config())).await {
        Ok((ws, _)) => Ok(Box::new(Frames::new(ws))),
        Err(tungstenite::Error::Http(response)) => {
            let refusal = response
                .body()
                .as_deref()
                .and_then(|body| serde_json::from_slice::<RelayError>(body).ok());
            match refusal {
                Some(error) if error.code == RelayErrorCode::UnknownHost => Err(Failure::Unknown),
                Some(error)
                    if matches!(
                        error.code,
                        RelayErrorCode::Unreachable | RelayErrorCode::BadRequest
                    ) =>
                {
                    Err(Failure::Refused(anyhow::anyhow!(
                        "through this device's herder: {}",
                        error.message
                    )))
                }
                _ => Err(Failure::NotAGateway),
            }
        }
        Err(err) => Err(Failure::Refused(
            anyhow::Error::new(err).context("through this device's herder"),
        )),
    }
}

/// A stream through the daemon in an imported WireGuard tunnel, counted while open.
struct Counted {
    stream: Box<dyn Io>,
    carried: Carried,
    tunnel: String,
}

impl Drop for Counted {
    fn drop(&mut self) {
        let mut carried = self.carried.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(streams) = carried.get_mut(&self.tunnel) {
            *streams -= 1;
            if *streams == 0 {
                carried.remove(&self.tunnel);
            }
        }
    }
}

impl AsyncRead for Counted {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl AsyncWrite for Counted {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}
