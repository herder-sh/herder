//! The bridge: how the web app in a browser on this computer reaches this daemon's hub, or
//! this daemon, when the browser can't (`docs/specs/web-local-bridge.md`).
//!
//! A page at `https://app.herder.sh` can open only a `wss://` WebSocket with a web-PKI
//! certificate, or a `ws://` one to loopback. A hub reachable only on the home network, with
//! herder's own pinned certificate, offers neither. So the daemon listens on loopback
//! ([`herder_protocol::BRIDGE_PORT`]) for WebSocket upgrades from the web app, each naming by
//! fingerprint the machine it pins ([`herder_protocol::bridge_path`]), and runs the page's
//! connection to that machine in the binary frames, as a tunnel listener does. The page's TLS,
//! pinned and with its own device key, runs inside, so the daemon forwards ciphertext only.
//!
//! - **To the hub**, it opens a byte stream by the hub link's own routes and copies frames to
//!   it and back. It dials only addresses it holds, never one the request names, so it is no
//!   open proxy. At most [`HUB_STREAMS`] are open at once, so that a flood on this computer
//!   can't fill the hub's gate for its peer address, which the host's own link needs.
//! - **To this daemon**, there is no socket: the stream is served as a tunnel listener's
//!   connection is, never as a direct one, where only a key would stand between a page and the
//!   gateway. It passes a gate of its own ([`OWN_UNAUTHENTICATED`]).
//!
//! A request is refused, before any dial, unless it is a WebSocket upgrade (400) whose `Host`
//! is exactly the bridge's loopback address (403, against DNS rebinding) and whose `Origin`
//! is exactly the web app's (403: another site's page can't use the bridge; loopback pages
//! may too in a debug build, for `trunk serve`), to a fingerprint the daemon knows (404), with
//! room under the caps (429). The request gets [`REQUEST_TIMEOUT`] and 8 KiB.
//!
//! For each open stream to the hub the bridge keeps what it can vouch for: the `Origin` it
//! admitted, the target, and its upstream socket. `inspect_bridge` answers from that, for the
//! herder app on this computer to tell a login that came through here
//! (`waiting_login.peer`). The record lives exactly as long as the stream.

use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use futures_util::SinkExt as _;
use herder_protocol::{
    BridgeHello, BridgeHub, BridgeMachine, RelayError, RelayErrorCode, Timestamp, bridge_path,
    bridge_target,
};
use tokio::io::{AsyncRead, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_util::sync::CancellationToken;
use tracing::{Instrument as _, debug, info, warn};

use super::tunnel::{self, Frames, Gate, Transport};
use super::{Backend, Shared, conn};
use crate::auth::{LoginOrigin, canonical};
use crate::config::HubConfig;
use crate::hub::upgrade;

/// Streams to the hub open at once. A browser holds one to the hub and one for each machine
/// it reaches through the hub; at 16, a flood from this computer leaves the hub's per-peer
/// gate (32) room for the host's own link.
pub(crate) const HUB_STREAMS: usize = 16;

/// Streams to this daemon not authenticated yet, behind their own gate: a local flood can't
/// starve the clients the tunnel listener takes.
pub(crate) const OWN_UNAUTHENTICATED: usize = 8;

/// How long an upgrade request gets to arrive.
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a dial to the hub gets, as the gateway's.
const DIAL_TIMEOUT: Duration = Duration::from_secs(10);

/// The largest frame, and message, the bridge reads, as the tunnel listener.
const FRAME_BYTES: usize = 256 * 1024;

/// Whether a loopback `http://` page may use the bridge: in a debug build only, for
/// `trunk serve`. Any local dev server serves such pages, and script injected into one would
/// otherwise reach the hub through here.
const LOOPBACK_ORIGINS: bool = cfg!(debug_assertions);

/// The bridge of a daemon listening at `port`: its gate and the streams it carries.
pub(crate) struct Bridge {
    port: u16,
    gate: Arc<Gate>,
    streams: Mutex<Streams>,
}

#[derive(Default)]
struct Streams {
    /// Streams to the hub, from before their dial until they end.
    to_hub: usize,
    next: u64,
    /// What the bridge vouches for, of each stream to the hub that is open.
    open: HashMap<u64, Record>,
}

struct Record {
    origin: String,
    target: String,
    upstream: SocketAddr,
    opened_at: Timestamp,
}

/// A place among the streams to the hub, held from before the dial until the stream ends.
struct Place {
    bridge: Arc<Bridge>,
    id: u64,
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut streams = self.bridge.lock();
        streams.to_hub -= 1;
        streams.open.remove(&self.id);
    }
}

impl Bridge {
    pub(crate) fn new(port: u16) -> Arc<Self> {
        Arc::new(Self {
            port,
            gate: Gate::new(OWN_UNAUTHENTICATED, OWN_UNAUTHENTICATED),
            streams: Mutex::default(),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Streams> {
        // Every change is a few field writes.
        self.streams.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A place for one more stream to the hub, unless [`HUB_STREAMS`] are open.
    fn take_place(self: &Arc<Self>) -> Option<Place> {
        let mut streams = self.lock();
        if streams.to_hub >= HUB_STREAMS {
            return None;
        }
        streams.to_hub += 1;
        streams.next += 1;
        Some(Place {
            bridge: Arc::clone(self),
            id: streams.next,
        })
    }

    fn record(&self, place: &Place, record: Record) {
        self.lock().open.insert(place.id, record);
    }

    /// The `Origin` and opening time of the stream open now to `target` whose upstream socket
    /// is `peer`; `None` when there is none, or `peer` is no socket address.
    pub(crate) fn vouch(&self, target: &str, peer: &str) -> Option<(String, Timestamp)> {
        let peer = canonical(peer.parse().ok()?);
        self.lock()
            .open
            .values()
            .find(|record| record.target == target && canonical(record.upstream) == peer)
            .map(|record| (record.origin.clone(), record.opened_at))
    }
}

/// Where a request is for.
#[derive(Debug, PartialEq, Eq)]
enum Target {
    Hub,
    Own,
    /// The web app's probe, `/bridge/` with no machine: answered, without a dial, with one
    /// [`BridgeHello`] naming this machine and its hub, then closed. So the page learns that
    /// herder runs on this computer, and which machines it may pin. A browser tells a
    /// WebSocket that opened from one refused, but not a refusal from nothing listening.
    Probe,
}

/// Why a request is refused, before any dial: its HTTP status, and for the log.
type Refusal = (u16, &'static str);

/// Where an upgrade request with `origin`, `host` and `path` may go, for a bridge at `port` of
/// a daemon with the certificate `own` and linked to the hub `hub`, if any.
fn admit(
    (origin, host, path): (Option<&str>, Option<&str>, &str),
    port: u16,
    hub: Option<&str>,
    own: &str,
    loopback_origins: bool,
) -> Result<Target, Refusal> {
    let host_ok = host.is_some_and(|host| {
        host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}")
    });
    if !host_ok {
        return Err((403, "its Host is not this bridge's loopback address"));
    }
    let origin_ok = origin.is_some_and(|origin| {
        origin == tunnel::WEB_APP_ORIGIN || (loopback_origins && tunnel::admitted(origin))
    });
    if !origin_ok {
        return Err((403, "its Origin is not the web app's"));
    }
    if path.split_once('?').map_or(path, |(path, _)| path) == bridge_path("") {
        return Ok(Target::Probe);
    }
    match bridge_target(path) {
        Some(target) if Some(target) == hub => Ok(Target::Hub),
        Some(target) if target == own => Ok(Target::Own),
        _ => Err((404, "it names neither this machine's hub nor this machine")),
    }
}

/// Takes the web app's streams on `listener` until `shutdown`.
pub(super) async fn run<B: Backend>(
    listener: TcpListener,
    bridge: Arc<Bridge>,
    shared: Arc<Shared<B>>,
    shutdown: CancellationToken,
) {
    loop {
        let accepted = tokio::select! {
            () = shutdown.cancelled() => return,
            accepted = listener.accept() => accepted,
        };
        match accepted {
            Ok((stream, peer)) => {
                let (bridge, shared) = (Arc::clone(&bridge), Arc::clone(&shared));
                let span = tracing::info_span!("bridge", %peer);
                tokio::spawn(
                    serve(stream, peer, bridge, shared, shutdown.child_token()).instrument(span),
                );
            }
            Err(err) => {
                // Usually out of file descriptors; back off instead of spinning.
                warn!("the bridge cannot accept a connection: {err}");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

/// Serves one connection to the bridge, from `peer`.
async fn serve<B: Backend>(
    stream: TcpStream,
    peer: SocketAddr,
    bridge: Arc<Bridge>,
    shared: Arc<Shared<B>>,
    cancel: CancellationToken,
) {
    if let Err(err) = stream.set_nodelay(true) {
        debug!("cannot disable Nagle's algorithm: {err}");
    }
    let upgrade = match tokio::time::timeout(REQUEST_TIMEOUT, upgrade::read_or_return(stream)).await
    {
        Ok(Ok(upgrade)) => upgrade,
        Ok(Err((mut stream, err))) => {
            debug!("refused a bridge request: {err:#}");
            let _ = upgrade::refuse(&mut stream, 400, None).await;
            return;
        }
        Err(_) => return debug!("no upgrade request in {REQUEST_TIMEOUT:?}"),
    };
    let hub = shared.link.get().and_then(|link| link.hub());
    let admitted = admit(
        (upgrade.origin(), upgrade.host(), upgrade.path()),
        bridge.port,
        hub.as_ref().map(|hub| hub.fingerprint.as_str()),
        shared.tls.fingerprint(),
        LOOPBACK_ORIGINS,
    );
    let origin = upgrade.origin().unwrap_or_default().to_owned();
    let path = upgrade.path().to_owned();
    match admitted {
        Err((status, why)) => {
            info!(origin, path, "refused a bridge stream: {why}");
            let _ = upgrade.refuse(status, None).await;
        }
        Ok(Target::Probe) => {
            let said = hello(&shared, hub.as_ref());
            if let Ok(mut ws) = upgrade.accept(frames()).await {
                let _ = tokio::time::timeout(REQUEST_TIMEOUT, async {
                    let text = serde_json::to_string(&said).unwrap_or_default();
                    ws.send(Message::text(text)).await?;
                    ws.close(None).await
                })
                .await;
            }
        }
        Ok(Target::Own) => own(upgrade, peer, &bridge, shared, cancel).await,
        Ok(Target::Hub) => {
            let target = hub.map(|hub| hub.fingerprint).unwrap_or_default();
            to_hub(upgrade, (origin, target), &bridge, &shared, cancel).await;
        }
    }
}

/// What the probe says: this machine, and the hub it is linked to, `hub`.
fn hello<B: Backend>(shared: &Shared<B>, hub: Option<&HubConfig>) -> BridgeHello {
    BridgeHello {
        machine: BridgeMachine {
            host_id: shared.host.id.clone(),
            name: shared.host.name.clone(),
            fingerprint: shared.tls.fingerprint().to_owned(),
        },
        hub: hub.map(|hub| {
            let named = shared
                .link
                .get()
                .and_then(|link| link.hub_named(&hub.fingerprint));
            let (host_id, name) = named.unzip();
            BridgeHub {
                fingerprint: hub.fingerprint.clone(),
                name,
                host_id,
            }
        }),
    }
}

/// The WebSocket config of the page's frames.
fn frames() -> WebSocketConfig {
    tunnel::config()
        .max_frame_size(Some(FRAME_BYTES))
        .max_message_size(Some(FRAME_BYTES))
}

/// Serves a stream to this daemon, as a tunnel listener's connection.
async fn own<B: Backend>(
    upgrade: upgrade::Upgrade<TcpStream>,
    peer: SocketAddr,
    bridge: &Bridge,
    shared: Arc<Shared<B>>,
    cancel: CancellationToken,
) {
    let Some(mut pass) = bridge.gate.enter(Some("bridge")) else {
        warn!("refused a bridge stream to this daemon: too many are not signed in yet");
        let _ = upgrade.refuse(429, None).await;
        return;
    };
    pass.origin = LoginOrigin::direct(peer);
    let ws = match upgrade.accept(frames()).await {
        Ok(ws) => ws,
        Err(err) => return debug!("bridge upgrade failed: {err:#}"),
    };
    info!("bridge stream to this daemon opened");
    let transport = Transport::Tunnel(Box::new(Frames::new(ws)));
    let handshake = tokio::time::timeout(
        conn::HANDSHAKE_TIMEOUT,
        conn::handshake(&shared.tls, pass.meter(transport)),
    );
    let ws = tokio::select! {
        () = cancel.cancelled() => return,
        ws = handshake => ws,
    };
    match ws {
        Ok(Ok((ws, device))) => conn::serve(ws, device, None, pass, peer, shared, cancel).await,
        Ok(Err(err)) => info!("bridged handshake failed: {err:#}"),
        Err(_) => info!("bridged handshake timed out"),
    }
}

/// Serves a stream to the hub whose fingerprint is `target`, for a page that says it is
/// `origin`.
async fn to_hub<B: Backend>(
    upgrade: upgrade::Upgrade<TcpStream>,
    (origin, target): (String, String),
    bridge: &Arc<Bridge>,
    shared: &Shared<B>,
    cancel: CancellationToken,
) {
    let refuse = |code: RelayErrorCode, message: String| RelayError { code, message };
    let Some(place) = bridge.take_place() else {
        warn!("refused a bridge stream to the hub: {HUB_STREAMS} are open");
        let refusal = refuse(RelayErrorCode::Busy, "too many streams".to_owned());
        let _ = upgrade.refuse(refusal.code.status(), Some(&refusal)).await;
        return;
    };
    let Some(link) = shared.link.get() else {
        let _ = upgrade.refuse(404, None).await;
        return;
    };
    let dialled = tokio::select! {
        () = cancel.cancelled() => return,
        dialled = tokio::time::timeout(DIAL_TIMEOUT, link.bridge()) => dialled,
    }
    .unwrap_or_else(|_| Err(anyhow::anyhow!("no answer in {DIAL_TIMEOUT:?}")));
    let (far, upstream, route) = match dialled {
        Ok(dialled) => dialled,
        Err(err) => {
            info!(
                origin,
                target, "a bridge stream found no way to the hub: {err:#}"
            );
            // Why stays in this daemon's log: the page learns nothing of the hub's addresses.
            let refusal = refuse(
                RelayErrorCode::Unreachable,
                "herder on this computer cannot reach the hub".to_owned(),
            );
            let _ = upgrade.refuse(refusal.code.status(), Some(&refusal)).await;
            return;
        }
    };
    if let Some(upstream) = upstream {
        let record = Record {
            origin: origin.clone(),
            target: target.clone(),
            upstream,
            opened_at: Timestamp::now(),
        };
        bridge.record(&place, record);
    }
    let ws = match upgrade.accept(frames()).await {
        Ok(ws) => ws,
        Err(err) => return debug!("bridge upgrade failed: {err:#}"),
    };
    let upstream = upstream.map(|upstream| upstream.to_string());
    info!(
        origin,
        target, route, upstream, "bridge stream to the hub opened"
    );
    // Either side ending ends the stream, so a page gone doesn't hold the hub's pass.
    let (sent, received) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
    let (near_read, mut near_write) = tokio::io::split(Frames::new(ws));
    let (far_read, mut far_write) = tokio::io::split(far);
    let mut near_read = Counted(near_read, Arc::clone(&sent));
    let mut far_read = Counted(far_read, Arc::clone(&received));
    let ended = tokio::select! {
        () = cancel.cancelled() => "the daemon is shutting down".to_owned(),
        copied = tokio::io::copy(&mut near_read, &mut far_write) => ended("the page", copied),
        copied = tokio::io::copy(&mut far_read, &mut near_write) => ended("the hub", copied),
    };
    drop(place);
    info!(
        origin,
        target,
        sent = sent.load(Ordering::Relaxed),
        received = received.load(Ordering::Relaxed),
        "bridge stream to the hub ended: {ended}"
    );
}

/// How a stream's copy from `side` ended.
fn ended(side: &str, copied: io::Result<u64>) -> String {
    match copied {
        Ok(_) => format!("{side} closed it"),
        Err(err) => format!("{side}: {err}"),
    }
}

/// A reader that counts the bytes read through it.
struct Counted<R>(R, Arc<AtomicU64>);

impl<R: AsyncRead + Unpin> AsyncRead for Counted<R> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let polled = Pin::new(&mut self.0).poll_read(cx, buf);
        let read = buf.filled().len() - before;
        self.1.fetch_add(read as u64, Ordering::Relaxed);
        polled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PORT: u16 = 7450;

    fn hub() -> String {
        "ab".repeat(32)
    }

    fn own() -> String {
        "cd".repeat(32)
    }

    fn admits(origin: Option<&str>, host: Option<&str>, path: &str) -> Result<Target, u16> {
        admit((origin, host, path), PORT, Some(&hub()), &own(), false).map_err(|(s, _)| s)
    }

    #[test]
    fn only_the_web_app_at_this_bridge_reaches_the_hub_or_this_daemon() {
        let web = Some("https://app.herder.sh");
        let host = Some("127.0.0.1:7450");
        let to_hub = format!("/bridge/{}", hub());
        let to_own = format!("/bridge/{}", own());
        assert_eq!(admits(web, host, &to_hub), Ok(Target::Hub));
        assert_eq!(
            admits(web, Some("localhost:7450"), &to_own),
            Ok(Target::Own)
        );
        // Another site's page, no page at all, or a look-alike.
        for origin in [
            None,
            Some("https://evil.example"),
            Some("https://herder.sh"),
            Some("https://app.herder.sh.evil.example"),
            Some("http://app.herder.sh"),
            Some("null"),
        ] {
            assert_eq!(admits(origin, host, &to_hub), Err(403), "{origin:?}");
        }
        // A name rebound to loopback, another port, or none.
        for host in [
            None,
            Some("evil.example:7450"),
            Some("127.0.0.1:7451"),
            Some("127.0.0.1"),
            Some("[::1]:7450"),
        ] {
            assert_eq!(admits(web, host, &to_hub), Err(403), "{host:?}");
        }
        // The web app's probe, which names no machine, is answered.
        assert_eq!(admits(web, host, "/bridge/"), Ok(Target::Probe));
        assert_eq!(
            admits(Some("https://evil.example"), host, "/bridge/"),
            Err(403)
        );
        // A fingerprint neither the hub's nor this daemon's, or none at all.
        for path in [
            format!("/bridge/{}", "ef".repeat(32)),
            "/bridge".to_owned(),
            "/".to_owned(),
            format!("/gateway/{}", hub()),
        ] {
            assert_eq!(admits(web, host, &path), Err(404), "{path}");
        }
        // Unlinked, the hub's fingerprint is no target.
        assert_eq!(
            admit((web, host, &to_hub), PORT, None, &own(), false).map_err(|(s, _)| s),
            Err(404)
        );
    }

    #[test]
    fn a_loopback_page_is_admitted_in_a_debug_build_only() {
        let page = Some("http://127.0.0.1:8080");
        let request = (page, Some("127.0.0.1:7450"), "");
        let path = format!("/bridge/{}", hub());
        let request = (request.0, request.1, path.as_str());
        assert_eq!(
            admit(request, PORT, Some(&hub()), &own(), false).map_err(|(s, _)| s),
            Err(403),
            "a release build"
        );
        assert_eq!(
            admit(request, PORT, Some(&hub()), &own(), true),
            Ok(Target::Hub)
        );
        assert_eq!(LOOPBACK_ORIGINS, cfg!(debug_assertions));
    }

    #[test]
    fn the_bridge_vouches_for_an_open_stream_to_the_hub_only_while_it_is_open() {
        let bridge = Bridge::new(PORT);
        let place = bridge.take_place().unwrap();
        bridge.record(
            &place,
            Record {
                origin: tunnel::WEB_APP_ORIGIN.into(),
                target: hub(),
                upstream: "192.168.1.20:52114".parse().unwrap(),
                opened_at: Timestamp::now(),
            },
        );
        let (origin, _) = bridge.vouch(&hub(), "192.168.1.20:52114").unwrap();
        assert_eq!(origin, tunnel::WEB_APP_ORIGIN);
        // The same socket as an IPv4-mapped address, as a hub on IPv6 may name it.
        assert!(
            bridge
                .vouch(&hub(), "[::ffff:192.168.1.20]:52114")
                .is_some()
        );
        // Another socket, another target, or no socket at all.
        assert!(bridge.vouch(&hub(), "192.168.1.20:52115").is_none());
        assert!(bridge.vouch(&own(), "192.168.1.20:52114").is_none());
        assert!(bridge.vouch(&hub(), "192.168.1.20").is_none());
        drop(place);
        assert!(bridge.vouch(&hub(), "192.168.1.20:52114").is_none());
    }

    #[test]
    fn at_most_sixteen_streams_go_to_the_hub() {
        let bridge = Bridge::new(PORT);
        let places: Vec<_> = (0..HUB_STREAMS)
            .map(|_| bridge.take_place().unwrap())
            .collect();
        assert!(bridge.take_place().is_none());
        drop(places);
        assert!(bridge.take_place().is_some());
    }
}
