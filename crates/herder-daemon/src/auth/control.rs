//! The local control socket `herder pair`, `herder login` and `herder claim` talk to, at
//! `<data_dir>/control.sock`.
//!
//! Only this user can reach it: the data dir is private to them. Each connection carries one
//! JSON request line and gets one JSON response line back. Both ends are the same binary, so
//! these types are not part of the wire protocol.

use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::unix::net::UnixStream as StdUnixStream;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use herder_protocol::{DeviceId, Role, RouteStatus, SecretValue, Timestamp, UserInfo};
use nix::ifaddrs::getifaddrs;
use nix::net::if_::InterfaceFlags;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};

use super::{Auth, DeviceRole, PAIRING_TTL, Pairing};
use crate::hub::remote_access::RemoteAccessHub;
use crate::hub::route::LinkState;
use crate::hub::{Admin, Forgot, Link};
use crate::settings::PublicAddresses;

/// File name of the socket in the data dir.
pub const SOCKET: &str = "control.sock";

/// Longest request line accepted.
const MAX_REQUEST: u64 = 64 * 1024;

/// Time a request gets to arrive.
const TIMEOUT: Duration = Duration::from_secs(5);

/// Time the daemon gets to answer: a loaded machine can take well over a few seconds.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(30);

/// What `herder pair`, `herder login` and `herder claim` ask the daemon.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    /// Mint a pairing code for a host to replicate to this hub, and only that.
    PairHost {
        /// The host's name; the user its device acts as.
        host: String,
    },
    /// Where the daemon listens and its certificate, for `herder login`.
    Address,
    /// List the users and their paired devices.
    Users,
    /// Unpair a device.
    Revoke {
        /// The device.
        device_id: DeviceId,
    },
    /// Drop a host and everything it replicated from this hub (`herder hub forget-host`).
    ForgetHost {
        /// The host's name or id.
        host: String,
    },
    /// Open the window in which a daemon with no owner takes its first (`herder service
    /// install`).
    Own,
    /// Open the window in which a daemon takes a new owner though it has owners (`herder
    /// claim`), for someone who lost every device.
    Claim,
    /// Set the hub's managed Cloudflare Tunnel up, or change it (`herder hub tunnel set-up`).
    TunnelSetUp {
        /// The Cloudflare account; the one set before, if not given.
        account_id: Option<String>,
        /// The hostname.
        hostname: String,
        /// The API token, put as a hub secret; the one named before, if not given.
        api_token: Option<SecretValue>,
    },
    /// Delete the hub's managed tunnel (`herder hub tunnel remove`).
    TunnelRemove,
    /// Show the hub's managed tunnel (`herder hub tunnel status`).
    TunnelStatus,
    /// The host's link to its hub (`herder doctor`).
    HubLink,
}

/// The daemon's answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    /// A pairing code was minted.
    Paired(PairingInfo),
    /// Where the daemon listens.
    Address {
        /// SHA-256 of its TLS certificate, lowercase hex.
        fingerprint: String,
        /// Addresses it listens on, as `host:port`, most likely reachable first.
        addresses: Vec<String>,
    },
    /// The users and their paired devices.
    Users {
        /// Oldest first.
        users: Vec<UserInfo>,
    },
    /// The device was unpaired and disconnected.
    Revoked,
    /// The host was forgotten.
    ForgotHost(Forgot),
    /// The window for a first owner is open.
    Own(OwnInfo),
    /// The hub's managed tunnel as it is now.
    Tunnel {
        /// `None` when there is none.
        tunnel: Option<RouteStatus>,
    },
    /// The host's link to its hub.
    HubLink {
        /// Whether the daemon connects to a hub: it links to one, with backup or secrets on.
        connects: bool,
        /// `None` before the daemon first tried to connect.
        link: Option<LinkState>,
    },
    /// The request failed.
    Error {
        /// Why.
        message: String,
    },
}

/// Everything a device needs to pair.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingInfo {
    /// The one-time code.
    pub code: String,
    /// User the device will act as.
    pub user: String,
    /// That user's role.
    pub role: Role,
    /// What the device will connect as.
    pub device_role: DeviceRole,
    /// When the code stops working.
    pub expires_at: Timestamp,
    /// SHA-256 of the daemon's TLS certificate, lowercase hex.
    pub fingerprint: String,
    /// Addresses the daemon listens on, as `host:port`, most likely reachable first.
    pub addresses: Vec<String>,
}

/// Everything an app needs to claim a daemon with no owner: what a `herder://own` link names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnInfo {
    /// The code the app shows for the person to compare, `XXX-XXX`.
    pub code: String,
    /// When the window closes.
    pub expires_at: Timestamp,
    /// SHA-256 of the daemon's TLS certificate, lowercase hex.
    pub fingerprint: String,
    /// Addresses the daemon listens on, as `host:port`, most likely reachable first.
    pub addresses: Vec<String>,
}

/// What the daemon tells `herder pair` about itself.
#[derive(Clone)]
pub struct Daemon {
    /// SHA-256 of its TLS certificate.
    pub fingerprint: String,
    /// The addresses its WebSocket server is bound to, as configured.
    pub listen: Vec<SocketAddr>,
    /// Where other devices reach it from outside its networks, advertised after `listen`'s.
    pub public: Arc<PublicAddresses>,
    /// What it holds, when it is a hub: the only daemon hosts pair with, and that forgets
    /// them.
    pub hub: Option<Admin>,
    /// How a hub is reached from outside.
    pub remote_access: Option<Arc<RemoteAccessHub>>,
    /// The host's link to its hub; `None` on a hub.
    pub link: Option<Arc<Link>>,
}

impl Daemon {
    /// Where the daemon tells devices to reach it ([`advertised`]).
    fn advertised(&self) -> Vec<String> {
        advertised(&self.listen, &self.public.get())
    }
}

/// Binds the socket in `data_dir`, replacing a stale one; the caller holds the data-dir lock,
/// so no other daemon owns it.
pub fn bind(data_dir: &Path) -> Result<UnixListener> {
    let path = data_dir.join(SOCKET);
    match std::fs::remove_file(&path) {
        Ok(()) => {}
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => return Err(err).with_context(|| format!("removing {}", path.display())),
    }
    UnixListener::bind(&path).with_context(|| format!("binding {}", path.display()))
}

/// Answers requests on `listener` until `shutdown`.
pub async fn serve(
    listener: UnixListener,
    auth: Arc<Auth>,
    daemon: Daemon,
    shutdown: CancellationToken,
) {
    let daemon = Arc::new(daemon);
    loop {
        let accepted = tokio::select! {
            () = shutdown.cancelled() => return,
            accepted = listener.accept() => accepted,
        };
        match accepted {
            Ok((stream, _)) => {
                let (auth, daemon) = (Arc::clone(&auth), Arc::clone(&daemon));
                tokio::spawn(async move {
                    if let Err(err) = answer(stream, &auth, &daemon).await {
                        debug!("control request failed: {err:#}");
                    }
                });
            }
            Err(err) => {
                warn!("cannot accept a control connection: {err}");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

async fn answer(stream: UnixStream, auth: &Auth, daemon: &Daemon) -> Result<()> {
    let (read, mut write) = stream.into_split();
    let mut line = String::new();
    tokio::time::timeout(
        TIMEOUT,
        tokio::io::BufReader::new(read.take(MAX_REQUEST)).read_line(&mut line),
    )
    .await
    .context("no request in time")??;
    let response = match serde_json::from_str(&line) {
        Ok(request) => handle(request, auth, daemon).await,
        Err(err) => Response::Error {
            message: format!("invalid request: {err}"),
        },
    };
    let mut text = serde_json::to_string(&response)?;
    text.push('\n');
    write.write_all(text.as_bytes()).await?;
    Ok(())
}

/// The window `opened`, as a `herder://own` link names it.
fn own(opened: anyhow::Result<(String, Timestamp)>, daemon: &Daemon) -> Response {
    match opened {
        Ok((code, expires_at)) => Response::Own(OwnInfo {
            code,
            expires_at,
            fingerprint: daemon.fingerprint.clone(),
            addresses: daemon.advertised(),
        }),
        Err(err) => Response::Error {
            message: format!("{err:#}"),
        },
    }
}

async fn handle(request: Request, auth: &Auth, daemon: &Daemon) -> Response {
    let failed = |err: anyhow::Error| Response::Error {
        message: format!("{err:#}"),
    };
    match request {
        Request::PairHost { .. } if daemon.hub.is_none() => Response::Error {
            message: "hosts pair with a hub; `--host` works on the hub only".to_owned(),
        },
        Request::PairHost { host } => match auth.mint_host(&host, PAIRING_TTL) {
            Ok(pairing) => paired(pairing, daemon),
            Err(err) => failed(err),
        },
        Request::Address => Response::Address {
            fingerprint: daemon.fingerprint.clone(),
            addresses: daemon.advertised(),
        },
        Request::Users => Response::Users {
            users: auth.users(),
        },
        Request::Revoke { device_id } => match auth.revoke(&device_id) {
            Ok(true) => Response::Revoked,
            Ok(false) => Response::Error {
                message: format!("no paired device {device_id}"),
            },
            Err(err) => failed(err),
        },
        Request::Own => own(auth.open_claim(), daemon),
        Request::Claim => own(auth.open_recovery(), daemon),
        Request::ForgetHost { host } => match &daemon.hub {
            Some(admin) => match admin.forget_host(&host).await {
                Ok(forgot) => Response::ForgotHost(forgot),
                Err(err) => failed(err),
            },
            None => Response::Error {
                message: "only a hub forgets hosts; run this on the hub".to_owned(),
            },
        },
        Request::HubLink => Response::HubLink {
            connects: daemon.link.as_ref().is_some_and(|link| link.connects()),
            link: daemon.link.as_ref().and_then(|link| link.link_state()),
        },
        request @ (Request::TunnelSetUp { .. } | Request::TunnelRemove | Request::TunnelStatus) => {
            match &daemon.remote_access {
                Some(remote_access) => tunnel_request(remote_access, request).await,
                None => Response::Error {
                    message: "only a hub runs a managed tunnel; run this on the hub".to_owned(),
                },
            }
        }
    }
}

/// Answers a request about the hub's managed tunnel, through its `remote_access`.
async fn tunnel_request(remote_access: &RemoteAccessHub, request: Request) -> Response {
    let answer = match request {
        Request::TunnelSetUp {
            account_id,
            hostname,
            api_token,
        } => {
            remote_access
                .set_tunnel(account_id, Some(hostname), api_token)
                .await
        }
        Request::TunnelRemove => remote_access.set_tunnel(None, None, None).await,
        _ => Ok(remote_access.get(true, false).await),
    };
    match answer {
        Ok(access) => Response::Tunnel {
            tunnel: access.tunnel,
        },
        Err(err) => Response::Error {
            message: err.message,
        },
    }
}

fn paired(pairing: Pairing, daemon: &Daemon) -> Response {
    Response::Paired(PairingInfo {
        code: pairing.code,
        user: pairing.user,
        role: pairing.role,
        device_role: pairing.device_role,
        expires_at: pairing.expires_at,
        fingerprint: daemon.fingerprint.clone(),
        addresses: daemon.advertised(),
    })
}

/// Sends `request` to the daemon running on `data_dir` and waits for its answer.
pub fn request(data_dir: &Path, request: &Request) -> Result<Response> {
    request_within(data_dir, request, ANSWER_TIMEOUT)
}

/// The daemon took the request but did not answer in time: [`request_within`]'s error then.
/// Callers that retry tell it apart, to say what their own wait came to.
#[derive(Debug, thiserror::Error)]
#[error(
    "the herder daemon did not answer within {} s: this machine may be busy. The daemon may \
     still have done what you asked; check before you try again",
    .waited.as_secs()
)]
pub struct NoAnswer {
    /// How long the request waited for the answer.
    pub waited: Duration,
}

/// [`request`], waiting `timeout` for the answer.
pub fn request_within(data_dir: &Path, request: &Request, timeout: Duration) -> Result<Response> {
    let path = data_dir.join(SOCKET);
    let mut stream = StdUnixStream::connect(&path).with_context(|| {
        format!(
            "cannot reach the herder daemon at {}; is it running?",
            path.display()
        )
    })?;
    // A zero timeout is refused; a caller's deadline that just ran out leaves one.
    stream.set_read_timeout(Some(timeout.max(Duration::from_millis(1))))?;
    let mut text = serde_json::to_string(request)?;
    text.push('\n');
    stream.write_all(text.as_bytes())?;
    let mut line = String::new();
    if let Err(err) = BufReader::new(stream).read_line(&mut line) {
        // What a read that timed out fails with depends on the system.
        if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) {
            return Err(NoAnswer { waited: timeout }.into());
        }
        return Err(err).context("reading the daemon's answer");
    }
    serde_json::from_str(&line).context("the daemon sent an invalid answer")
}

/// What the daemon tells other devices to reach it at: the addresses `listen` accepts on
/// ([`addresses`]), then `public`, where they reach it from outside its networks. In a
/// Kubernetes pod only `public`: the pod's own addresses are reached from inside the cluster
/// only, and a device outside it would spend a timeout on each.
pub(crate) fn advertised(listen: &[SocketAddr], public: &[String]) -> Vec<String> {
    advertised_from(listen, public, in_kubernetes())
}

/// Whether the daemon runs in a Kubernetes pod, which Kubernetes tells every container.
fn in_kubernetes() -> bool {
    std::env::var_os("KUBERNETES_SERVICE_HOST").is_some()
}

/// [`advertised`], `in_pod` or not.
fn advertised_from(listen: &[SocketAddr], public: &[String], in_pod: bool) -> Vec<String> {
    let mut all = if in_pod {
        Vec::new()
    } else {
        addresses(listen)
    };
    for address in public {
        if !all.contains(address) {
            all.push(address.clone());
        }
    }
    all
}

/// Name prefixes of container and VM bridges: other devices cannot reach their addresses.
const LOCAL_BRIDGES: [&str; 7] = ["docker", "br-", "veth", "virbr", "podman", "cni", "lxcbr"];

/// Where clients can reach a daemon bound to every one of `listen`, in that order and none
/// twice: each specific address itself, and for a wildcard bind the addresses of this machine's
/// interfaces that are up, except container bridges. Loopback addresses are left out unless
/// there is nothing else.
pub(crate) fn addresses(listen: &[SocketAddr]) -> Vec<String> {
    let mut found: Vec<SocketAddr> = Vec::new();
    for &bound in listen {
        let reachable = if bound.ip().is_unspecified() {
            interface_addresses(bound)
        } else {
            vec![bound]
        };
        for address in reachable {
            if !found.contains(&address) {
                found.push(address);
            }
        }
    }
    if found.iter().any(|address| !address.ip().is_loopback()) {
        found.retain(|address| !address.ip().is_loopback());
    } else if found.is_empty() {
        // Only wildcard binds, on a machine with no interface but loopback up.
        for bound in listen {
            let loopback = match bound {
                SocketAddr::V4(_) => IpAddr::V4(Ipv4Addr::LOCALHOST),
                SocketAddr::V6(_) => IpAddr::V6(Ipv6Addr::LOCALHOST),
            };
            let address = SocketAddr::new(loopback, bound.port());
            if !found.contains(&address) {
                found.push(address);
            }
        }
    }
    found.iter().map(SocketAddr::to_string).collect()
}

/// The addresses of this machine's interfaces a wildcard bind to `wildcard` accepts on, except
/// loopback and container bridges; IPv4 first, in interface order.
fn interface_addresses(wildcard: SocketAddr) -> Vec<SocketAddr> {
    let mut found: Vec<IpAddr> = Vec::new();
    for interface in getifaddrs().into_iter().flatten() {
        let name = &interface.interface_name;
        if !interface.flags.contains(InterfaceFlags::IFF_UP)
            || interface.flags.contains(InterfaceFlags::IFF_LOOPBACK)
            || LOCAL_BRIDGES.iter().any(|prefix| name.starts_with(prefix))
        {
            continue;
        }
        let Some(address) = interface.address else {
            continue;
        };
        let ip = if let Some(v4) = address.as_sockaddr_in() {
            IpAddr::V4(v4.ip())
        } else if let Some(v6) = address.as_sockaddr_in6() {
            // A wildcard IPv4 bind does not accept IPv6, and link-local addresses need a
            // scope a link cannot carry.
            if wildcard.is_ipv4() || v6.ip().is_unicast_link_local() {
                continue;
            }
            IpAddr::V6(v6.ip())
        } else {
            continue;
        };
        if !found.contains(&ip) {
            found.push(ip);
        }
    }
    // Stable, so IPv4 first in interface order.
    found.sort_by_key(IpAddr::is_ipv6);
    found
        .into_iter()
        .map(|ip| SocketAddr::new(ip, wildcard.port()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pod_advertises_only_its_public_addresses() {
        let listen: Vec<SocketAddr> = ["0.0.0.0:7447", "10.42.3.196:7447"]
            .iter()
            .map(|addr| addr.parse().unwrap())
            .collect();
        let public = ["172.20.40.200:7447".to_owned()];
        assert_eq!(
            advertised_from(&listen, &public, true),
            ["172.20.40.200:7447"]
        );
        assert!(advertised_from(&listen, &[], true).is_empty());
        // Outside a pod its own addresses come first.
        let anywhere = advertised_from(&listen, &public, false);
        assert!(anywhere.contains(&"10.42.3.196:7447".to_owned()));
        assert_eq!(anywhere.last().unwrap(), "172.20.40.200:7447");
    }

    #[test]
    fn a_specific_bind_is_its_own_address() {
        let listen = ["127.0.0.1:7447".parse().unwrap()];
        assert_eq!(addresses(&listen), ["127.0.0.1:7447"]);
    }

    #[test]
    fn a_list_gives_its_addresses_in_order_without_loopback() {
        let listen: Vec<SocketAddr> = [
            "127.0.0.1:7447",
            "100.124.135.114:7447",
            "[fd7a:115c:a1e0::1]:7447",
            "192.168.1.5:7000",
        ]
        .iter()
        .map(|addr| addr.parse().unwrap())
        .collect();
        assert_eq!(
            addresses(&listen),
            [
                "100.124.135.114:7447",
                "[fd7a:115c:a1e0::1]:7447",
                "192.168.1.5:7000"
            ]
        );
    }

    #[test]
    fn loopback_only_lists_keep_every_address() {
        let listen: Vec<SocketAddr> = ["127.0.0.1:7447", "[::1]:7447"]
            .iter()
            .map(|addr| addr.parse().unwrap())
            .collect();
        assert_eq!(addresses(&listen), ["127.0.0.1:7447", "[::1]:7447"]);
    }

    #[test]
    fn a_wildcard_in_a_list_expands_once_after_the_addresses_before_it() {
        let wildcard = addresses(&["0.0.0.0:7447".parse().unwrap()]);
        let first: SocketAddr = wildcard[0].parse().unwrap();
        let listen = [
            "10.99.0.1:7447".parse().unwrap(),
            "0.0.0.0:7447".parse().unwrap(),
            first,
        ];
        let found = addresses(&listen);
        assert_eq!(found[0], "10.99.0.1:7447");
        if first.ip().is_loopback() {
            // No interface up but loopback: the specific address is all there is.
            assert_eq!(found, ["10.99.0.1:7447"]);
        } else {
            let expected: Vec<String> = std::iter::once("10.99.0.1:7447".to_owned())
                .chain(wildcard.into_iter().filter(|addr| addr != "10.99.0.1:7447"))
                .collect();
            assert_eq!(found, expected);
        }
    }

    #[test]
    fn a_wildcard_bind_lists_interface_addresses() {
        let found = addresses(&["0.0.0.0:7447".parse().unwrap()]);
        assert!(!found.is_empty());
        let found: Vec<SocketAddr> = found.iter().map(|addr| addr.parse().unwrap()).collect();
        assert!(
            found
                .iter()
                .all(|addr| addr.is_ipv4() && addr.port() == 7447)
        );
        assert!(found.len() == 1 || found.iter().all(|addr| !addr.ip().is_loopback()));
    }

    #[tokio::test]
    async fn requests_are_answered_over_the_socket() {
        let tmp = tempfile::tempdir().unwrap();
        let auth = Arc::new(Auth::open(tmp.path()).unwrap());
        let listener = bind(tmp.path()).unwrap();
        let daemon = Daemon {
            fingerprint: "ab".repeat(32),
            listen: vec!["127.0.0.1:7447".parse().unwrap()],
            public: Arc::default(),
            hub: None,
            remote_access: None,
            link: None,
        };
        let shutdown = CancellationToken::new();
        let server = tokio::spawn(serve(listener, auth, daemon, shutdown.clone()));
        let dir = tmp.path().to_owned();
        let ask = move |req: Request| {
            let dir = dir.clone();
            tokio::task::spawn_blocking(move || request(&dir, &req).unwrap())
        };

        assert_eq!(
            ask(Request::Address).await.unwrap(),
            Response::Address {
                fingerprint: "ab".repeat(32),
                addresses: vec!["127.0.0.1:7447".into()],
            }
        );
        assert_eq!(
            ask(Request::Users).await.unwrap(),
            Response::Users { users: Vec::new() }
        );
        assert_eq!(
            ask(Request::HubLink).await.unwrap(),
            Response::HubLink {
                connects: false,
                link: None
            }
        );
        let host = Request::PairHost {
            host: "devbox".into(),
        };
        let Response::Error { message } = ask(host).await.unwrap() else {
            panic!("expected a refusal");
        };
        assert!(message.contains("hub only"), "{message}");
        let revoke = Request::Revoke {
            device_id: DeviceId::new("nope"),
        };
        assert!(matches!(ask(revoke).await.unwrap(), Response::Error { .. }));
        shutdown.cancel();
        server.await.unwrap();
    }

    #[test]
    fn a_daemon_that_does_not_answer_in_time_is_said_to_be_busy() {
        let tmp = tempfile::tempdir().unwrap();
        // It takes the connection, as a loaded daemon's socket does, and never answers.
        let _listener = std::os::unix::net::UnixListener::bind(tmp.path().join(SOCKET)).unwrap();
        let timeout = Duration::from_secs(1);
        let err = request_within(tmp.path(), &Request::Claim, timeout).unwrap_err();
        let message = format!("{err:#}");
        assert!(message.contains("did not answer within 1 s"), "{message}");
        assert!(message.contains("check before you try again"), "{message}");
        assert!(!message.contains("os error"), "{message}");
    }

    #[tokio::test]
    async fn herder_claim_opens_the_owner_window_though_the_daemon_has_an_owner() {
        let tmp = tempfile::tempdir().unwrap();
        let auth = Auth::open(tmp.path()).unwrap();
        let daemon = Daemon {
            fingerprint: "ab".repeat(32),
            listen: vec!["127.0.0.1:7447".parse().unwrap()],
            public: Arc::default(),
            hub: None,
            remote_access: None,
            link: None,
        };
        auth.legacy_user("alice", Role::Owner, "fp-a");
        let Response::Error { message } = handle(Request::Own, &auth, &daemon).await else {
            panic!("a daemon with an owner opens no first-owner window");
        };
        assert!(message.contains("owner already"), "{message}");
        let Response::Own(info) = handle(Request::Claim, &auth, &daemon).await else {
            panic!("herder claim opens the window");
        };
        assert_eq!(info.code.len(), "XXX-XXX".len());
        assert_eq!(info.fingerprint, daemon.fingerprint);
        assert_eq!(info.addresses, ["127.0.0.1:7447"]);
    }

    #[tokio::test]
    async fn claim_links_name_the_public_addresses_after_the_listen_ones() {
        let tmp = tempfile::tempdir().unwrap();
        let auth = Auth::open(tmp.path()).unwrap();
        let public = PublicAddresses::new(vec!["wss://box.example.com".into()]);
        let daemon = Daemon {
            fingerprint: "ab".repeat(32),
            listen: vec!["192.0.2.10:7447".parse().unwrap()],
            public: Arc::new(public),
            hub: None,
            remote_access: None,
            link: None,
        };
        let Response::Own(info) = handle(Request::Own, &auth, &daemon).await else {
            panic!("a daemon with no owner opens the window");
        };
        assert_eq!(info.addresses, ["192.0.2.10:7447", "wss://box.example.com"]);
        let Response::Address { addresses, .. } = handle(Request::Address, &auth, &daemon).await
        else {
            panic!("the daemon says where it is");
        };
        assert_eq!(addresses, ["192.0.2.10:7447", "wss://box.example.com"]);
    }

    #[tokio::test]
    async fn a_hub_pairs_hosts_and_lists_device_roles() {
        let tmp = tempfile::tempdir().unwrap();
        let auth = Arc::new(Auth::open(tmp.path()).unwrap());
        let daemon = Daemon {
            fingerprint: "ab".repeat(32),
            listen: vec!["127.0.0.1:7447".parse().unwrap()],
            public: Arc::default(),
            hub: Some(hub_admin(tmp.path(), &auth)),
            remote_access: None,
            link: None,
        };
        let pair_host = Request::PairHost {
            host: "devbox".into(),
        };
        let Response::Paired(info) = handle(pair_host, &auth, &daemon).await else {
            panic!("expected a pairing code");
        };
        assert_eq!(
            (info.user.as_str(), info.device_role),
            ("devbox", DeviceRole::Host)
        );
        auth.authenticate(
            "fp-h",
            Some(&info.code),
            "herder/test",
            DeviceRole::Host,
            &CancellationToken::new(),
        )
        .unwrap();
        let Response::Users { users } = handle(Request::Users, &auth, &daemon).await else {
            panic!("expected the users");
        };
        assert_eq!(users.len(), 1);
        assert_eq!(users[0].name, "devbox");
        assert!(users[0].devices[0].host_only, "{users:?}");
    }

    /// The admin of a hub keeping its database in `dir`.
    fn hub_admin(dir: &Path, auth: &Arc<Auth>) -> Admin {
        std::fs::create_dir_all(dir.join("tls")).unwrap();
        let tls = crate::ws::Tls::load_or_create(&dir.join("tls"), "hub").unwrap();
        let store = crate::hub::HubStore::open(dir.join("hub.db")).unwrap();
        let host = crate::ws::Host {
            id: herder_protocol::HostId::new("hub"),
            name: "hub".into(),
        };
        crate::hub::Server::new(
            tls,
            Arc::clone(auth),
            store,
            host,
            crate::hub::LIVENESS_TIMEOUT,
            crate::config::Retention::default(),
            None,
        )
        .admin()
    }

    #[tokio::test]
    async fn only_a_hub_forgets_hosts_and_only_ones_it_holds() {
        let tmp = tempfile::tempdir().unwrap();
        let auth = Arc::new(Auth::open(tmp.path()).unwrap());
        let mut daemon = Daemon {
            fingerprint: "ab".repeat(32),
            listen: vec!["127.0.0.1:7447".parse().unwrap()],
            public: Arc::default(),
            hub: None,
            remote_access: None,
            link: None,
        };
        let forget = || Request::ForgetHost {
            host: "devbox".into(),
        };
        let Response::Error { message } = handle(forget(), &auth, &daemon).await else {
            panic!("expected a refusal");
        };
        assert!(message.contains("only a hub"), "{message}");
        daemon.hub = Some(hub_admin(tmp.path(), &auth));
        let Response::Error { message } = handle(forget(), &auth, &daemon).await else {
            panic!("expected a refusal");
        };
        assert!(message.contains("no host devbox"), "{message}");
    }
}
