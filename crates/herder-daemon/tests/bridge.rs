//! The bridge of the web app on this computer (`docs/specs/web-local-bridge.md`): a host
//! daemon, linked to a hub, takes the web app's WebSocket on loopback and carries its
//! connection to the hub by the link's own routes, its herder WireGuard among them; and it
//! vouches, with `inspect_bridge`, for the streams it carries, which a login's
//! `waiting_login.peer` on the hub names.
//!
//! The hub and the host are `herder_daemon::hub::serve` and `herder_daemon::serve`, in this
//! process. The browser is a client-core client whose address for the hub is the bridge, through
//! [`Page`]: a forwarder that names the web app's origin on the upgrade, as a browser does for
//! a page of `https://app.herder.sh`.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use herder_client_core::{Client, ConnectionState, Error, FleetMachine, Machine};
use herder_daemon::auth::PENDING_LOGINS_PER_CLIENT;
use herder_daemon::auth::authenticator::{Authenticator, Join};
use herder_daemon::auth::control::{self, Request, Response};
use herder_protocol::{
    CommandBody, CommandResult, ErrorCode, HostId, LoginRoute, RemoteAccessSettings,
    WireGuardSettings, bridge_path,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

const TIMEOUT: Duration = Duration::from_secs(30);

/// The web app's origin, as a browser names it.
const WEB_APP: &str = "https://app.herder.sh";

/// A daemon's data dir and the task serving it.
struct Daemon {
    data_dir: PathBuf,
    shutdown: CancellationToken,
    task: JoinHandle<anyhow::Result<()>>,
}

impl Daemon {
    /// Starts a hub on `dir`, or a host whose bridge listens on `bridge`; again on the config
    /// it left, when it ran there before.
    async fn start(dir: &Path, bridge: Option<u16>) -> Self {
        let hub = bridge.is_none();
        let data_dir = dir.join("data");
        let config = dir.join("daemon.toml");
        let mode = if hub { "mode = \"hub\"\n" } else { "" };
        let bridge = bridge.map_or(String::new(), |port| {
            format!("bridge = \"127.0.0.1:{port}\"\n")
        });
        std::fs::create_dir_all(dir).unwrap();
        // Started again, it keeps the config it changed, its hub link among it.
        if !config.exists() {
            std::fs::write(
                &config,
            format!(
                "listen = \"127.0.0.1:0\"\n{bridge}data_dir = {:?}\nprofile_dir = {:?}\n{mode}\n[projects]\ndir = {:?}\n",
                data_dir.to_str().unwrap(),
                dir.join("profile").to_str().unwrap(),
                dir.join("Projects").to_str().unwrap()
            ),
            )
            .unwrap();
        }
        let loaded = herder_daemon::Config::load(Some(&config)).unwrap();
        let shutdown = CancellationToken::new();
        let mut task = tokio::spawn({
            let shutdown = shutdown.clone();
            async move {
                if hub {
                    return herder_daemon::hub::serve(&loaded, shutdown).await;
                }
                let (adapters, accounts) = (Default::default(), Default::default());
                herder_daemon::serve(
                    &loaded,
                    adapters,
                    Default::default(),
                    accounts,
                    None,
                    shutdown,
                )
                .await
            }
        });
        // The socket's file comes with its bind, before it listens: it is up once it answers.
        let socket = data_dir.join(control::SOCKET);
        let deadline = tokio::time::Instant::now() + TIMEOUT;
        while tokio::net::UnixStream::connect(&socket).await.is_err() {
            if task.is_finished() {
                panic!("the daemon ended as it started: {:?}", (&mut task).await);
            }
            assert!(tokio::time::Instant::now() < deadline, "no control socket");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Self {
            data_dir,
            shutdown,
            task,
        }
    }

    /// The code that claims the daemon, the addresses it listens on and its fingerprint.
    async fn claim_code(&self) -> (String, Vec<String>, String) {
        let data_dir = self.data_dir.clone();
        let own = tokio::task::spawn_blocking(move || control::request(&data_dir, &Request::Own));
        let Response::Own(info) = own.await.unwrap().unwrap() else {
            panic!("no claim code");
        };
        (info.code, info.addresses, info.fingerprint)
    }

    async fn stop(self) {
        self.shutdown.cancel();
        self.task.await.unwrap().unwrap();
    }
}

/// Forwards connections to `to`, counting them: the hub's address as the host knows it.
/// Connections it carried can be cut, and it can close, as an address that stopped answering.
struct Door {
    addr: SocketAddr,
    /// Each connection carried, in the order it came, by what cuts it.
    carried: Arc<Mutex<Vec<CancellationToken>>>,
    /// How many of them are open now.
    open: Arc<AtomicUsize>,
    task: JoinHandle<()>,
}

/// Counts a connection of a [`Door`] open until it drops.
struct Open(Arc<AtomicUsize>);

impl Open {
    fn new(open: &Arc<AtomicUsize>) -> Self {
        open.fetch_add(1, Ordering::SeqCst);
        Self(Arc::clone(open))
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Door {
    async fn to(to: String) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let carried = Arc::new(Mutex::new(Vec::new()));
        let open = Arc::new(AtomicUsize::new(0));
        let task = tokio::spawn({
            let (carried, open) = (Arc::clone(&carried), Arc::clone(&open));
            async move {
                while let Ok((mut near, _)) = listener.accept().await {
                    let cut = CancellationToken::new();
                    carried.lock().unwrap().push(cut.clone());
                    let to = to.clone();
                    let open = Open::new(&open);
                    tokio::spawn(async move {
                        let _open = open;
                        let Ok(mut far) = TcpStream::connect(to).await else {
                            return;
                        };
                        tokio::select! {
                            () = cut.cancelled() => {}
                            _ = tokio::io::copy_bidirectional(&mut near, &mut far) => {}
                        }
                    });
                }
            }
        });
        Self {
            addr,
            carried,
            open,
            task,
        }
    }

    /// How many connections it took.
    fn accepted(&self) -> usize {
        self.carried.lock().unwrap().len()
    }

    /// How many connections it carries now.
    fn open(&self) -> usize {
        self.open.load(Ordering::SeqCst)
    }

    /// Cuts the first `n` connections it took.
    fn cut_first(&self, n: usize) {
        for cut in self.carried.lock().unwrap().iter().take(n) {
            cut.cancel();
        }
    }

    /// Stops answering at all: connections are refused, as at an address with nothing behind it.
    async fn close(&mut self) {
        self.task.abort();
        // The listener is closed only once its task has ended.
        let _ = (&mut self.task).await;
        for cut in self.carried.lock().unwrap().iter() {
            cut.cancel();
        }
    }
}

/// A browser's page at `origin` opening WebSockets to the bridge on `port`: forwards each
/// connection, naming the origin and the bridge's loopback host on its upgrade request, as a
/// browser does. A client-core client, whose native WebSocket names no origin, dials it as
/// the bridge.
struct Page {
    addr: SocketAddr,
}

impl Page {
    async fn at(origin: &'static str, port: u16) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut near, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    let mut byte = [0; 1];
                    while !head.ends_with(b"\r\n\r\n") {
                        if near.read(&mut byte).await.unwrap_or(0) == 0 {
                            return;
                        }
                        head.push(byte[0]);
                    }
                    let head = String::from_utf8(head).unwrap();
                    let mut lines = head.split("\r\n");
                    let mut request = format!("{}\r\n", lines.next().unwrap());
                    request.push_str(&format!("Host: 127.0.0.1:{port}\r\nOrigin: {origin}\r\n"));
                    for line in lines.filter(|line| !line.is_empty()) {
                        let name = line.split(':').next().unwrap().to_ascii_lowercase();
                        if name != "host" && name != "origin" {
                            request.push_str(&format!("{line}\r\n"));
                        }
                    }
                    request.push_str("\r\n");
                    let Ok(mut far) = TcpStream::connect(("127.0.0.1", port)).await else {
                        return;
                    };
                    far.write_all(request.as_bytes()).await.unwrap();
                    let _ = tokio::io::copy_bidirectional(&mut near, &mut far).await;
                });
            }
        });
        Self { addr }
    }

    /// The bridge's URL for the machine with the certificate `fingerprint`, through this page.
    fn url(&self, fingerprint: &str) -> String {
        format!("ws://{}{}", self.addr, bridge_path(fingerprint))
    }
}

/// A port on localhost nothing listens on now, TCP or UDP, for a listener that opens later. It
/// is below those a system gives to outgoing connections and to port 0 (from 32768 on Linux,
/// 49152 on macOS), where another process could take it before that listener opens.
fn free_port() -> u16 {
    static TAKEN: AtomicU64 = AtomicU64::new(0);
    // Each test may run in a process of its own: they start apart.
    let first = u64::from(std::process::id()) * 16;
    (0..10_000)
        .map(|_| {
            let next = first + TAKEN.fetch_add(1, Ordering::Relaxed);
            u16::try_from(20_000 + next % 10_000).unwrap()
        })
        .find(|port| {
            std::net::TcpListener::bind(("127.0.0.1", *port)).is_ok()
                && std::net::UdpSocket::bind(("0.0.0.0", *port)).is_ok()
        })
        .expect("a free port")
}

async fn machine_when(client: &Client, ready: impl Fn(&Machine) -> bool) -> Machine {
    let changes = client.changes();
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    loop {
        if let Some(machine) = client.machines().into_iter().find(&ready) {
            return machine;
        }
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        let _ = tokio::time::timeout(left.min(Duration::from_millis(100)), changes.next()).await;
        assert!(
            tokio::time::Instant::now() < deadline,
            "the client never saw it"
        );
    }
}

async fn send(client: &Client, machine: &HostId, command: CommandBody) -> CommandResult {
    tokio::time::timeout(TIMEOUT, client.send(machine.clone(), command))
        .await
        .unwrap()
        .unwrap()
}

/// Has `browser` log in to `machine`; the code it shows, and the login, which ends once approved.
async fn log_in(
    browser: &Client,
    machine: FleetMachine,
) -> (String, JoinHandle<Result<Machine, Error>>) {
    let (shown, code) = tokio::sync::oneshot::channel();
    let login = {
        let browser = browser.clone();
        tokio::spawn(async move {
            browser
                .log_in(machine, move |code, _| {
                    let _ = shown.send(code.to_owned());
                })
                .await
        })
    };
    let Ok(code) = tokio::time::timeout(TIMEOUT, code).await.unwrap() else {
        panic!("the login ended showing no code: {:?}", login.await);
    };
    (code, login)
}

/// The code a machine refuses `command` with.
async fn refused(client: &Client, machine: &HostId, command: CommandBody) -> ErrorCode {
    match tokio::time::timeout(TIMEOUT, client.send(machine.clone(), command))
        .await
        .unwrap()
    {
        Err(Error::Rejected { info }) => info.code,
        other => panic!("not refused: {other:?}"),
    }
}

/// A hub, and a host with its bridge, linked to the hub at `hub_at` (a [`Door`] to the hub's
/// address), both owned by `owner`'s person, who has `passkey`.
struct Fleet {
    _tmp: tempfile::TempDir,
    hub: Daemon,
    host: Daemon,
    owner: Client,
    passkey: Authenticator,
    host_passkey: Authenticator,
    hub_id: HostId,
    host_id: HostId,
    hub_fingerprint: String,
    host_fingerprint: String,
    hub_address: String,
    bridge: u16,
    hub_at: Door,
}

impl Fleet {
    /// With `wireguard`, the hub's WireGuard is on, and the host enrolled in it. With
    /// `through_door`, the host knows the hub's address as `hub_at`'s, which, as source NAT
    /// would, hides the host's sockets from the hub; else as the hub's own.
    async fn start(wireguard: bool, through_door: bool) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let hub = Daemon::start(&tmp.path().join("hub"), None).await;
        let bridge = free_port();
        let host = Daemon::start(&tmp.path().join("host"), Some(bridge)).await;
        let owner = Client::open(
            tmp.path().join("owner").to_str().unwrap().to_owned(),
            "herder-test".into(),
        )
        .unwrap();
        let (code, addresses, hub_fingerprint) = hub.claim_code().await;
        let hub_address = addresses[0].clone();
        let (passkey, on_hub) = Join::claim(code)
            .join(&owner, addresses, &hub_fingerprint, "alice")
            .await;
        let (code, addresses, host_fingerprint) = host.claim_code().await;
        let (host_passkey, on_host) = Join::claim(code)
            .join(&owner, addresses, &host_fingerprint, "alice")
            .await;
        let (hub_id, host_id) = (on_hub.host_id.clone(), on_host.host_id.clone());
        machine_when(&owner, |m| m.host_id == hub_id && m.role.is_some()).await;
        machine_when(&owner, |m| m.host_id == host_id && m.role.is_some()).await;
        if wireguard {
            let port = free_port();
            let set = CommandBody::SetRemoteAccess {
                settings: Box::new(RemoteAccessSettings {
                    wireguard: Some(WireGuardSettings {
                        port,
                        endpoint: format!("127.0.0.1:{port}"),
                    }),
                    cloudflare: None,
                }),
            };
            assert!(matches!(
                send(&owner, &hub_id, set).await,
                CommandResult::RemoteAccess { .. }
            ));
        }
        let hub_at = Door::to(hub_address.clone()).await;
        let pairing = CommandBody::PairHubHost {
            host_name: "devbox".into(),
        };
        let CommandResult::HostPairing { code, .. } = send(&owner, &hub_id, pairing).await else {
            panic!("no host code");
        };
        let linked_at = if through_door {
            hub_at.addr.to_string()
        } else {
            hub_address.clone()
        };
        let linking = CommandBody::LinkHub {
            addresses: vec![linked_at],
            fingerprint: hub_fingerprint.clone(),
            pairing_code: code,
            backup: true,
            secrets: true,
        };
        assert_eq!(
            send(&owner, &host_id, linking).await,
            CommandResult::Applied
        );
        let fleet = Self {
            _tmp: tmp,
            hub,
            host,
            owner,
            passkey,
            host_passkey,
            hub_id,
            host_id,
            hub_fingerprint,
            host_fingerprint,
            hub_address,
            bridge,
            hub_at,
        };
        fleet.host_online().await;
        if wireguard {
            let saved = fleet.host.data_dir.join("hub-wireguard.json");
            let deadline = tokio::time::Instant::now() + TIMEOUT;
            while !std::fs::read_to_string(&saved).is_ok_and(|text| text.contains("\"enrolled\"")) {
                assert!(
                    tokio::time::Instant::now() < deadline,
                    "the host never enrolled"
                );
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
        fleet
    }

    /// Waits until the hub lists the host online.
    async fn host_online(&self) {
        let host_id = self.host_id.clone();
        machine_when(&self.owner, |m| {
            m.host_id == self.hub_id && m.hosts.iter().any(|h| h.host_id == host_id && h.online)
        })
        .await;
    }

    /// A new browser on `config`, which reaches the hub only at `hosts`.
    fn browser(&self, config: &str) -> Client {
        Client::open(
            self._tmp.path().join(config).to_str().unwrap().to_owned(),
            "herder-web/test".into(),
        )
        .unwrap()
    }

    /// Has `browser` log in to the hub at `hosts`, as [`log_in`].
    async fn log_in(
        &self,
        browser: &Client,
        hosts: Vec<String>,
    ) -> (String, JoinHandle<Result<Machine, Error>>) {
        log_in(
            browser,
            FleetMachine::at(hosts, self.hub_fingerprint.clone()),
        )
        .await
    }

    /// The device and socket the hub names for the login waiting with `code`, by the route.
    async fn waiting(&self, code: &str) -> (String, String, LoginRoute) {
        let inspect = CommandBody::InspectLogin { code: code.into() };
        let CommandResult::WaitingLogin {
            device,
            peer,
            route,
            ..
        } = send(&self.owner, &self.hub_id, inspect).await
        else {
            panic!("expected the waiting login");
        };
        (
            device.unwrap(),
            peer.expect("the hub names the socket"),
            route,
        )
    }

    /// What the host's bridge says of a stream to the hub from `peer`.
    async fn vouches(&self, peer: &str) -> Result<String, ErrorCode> {
        let inspect = CommandBody::InspectBridge {
            target: self.hub_fingerprint.clone(),
            peer: peer.to_owned(),
        };
        match tokio::time::timeout(TIMEOUT, self.owner.send(self.host_id.clone(), inspect))
            .await
            .unwrap()
        {
            Ok(CommandResult::BridgeStream { origin, .. }) => Ok(origin),
            Ok(other) => panic!("{other:?}"),
            Err(Error::Rejected { info }) => Err(info.code),
            Err(err) => panic!("{err}"),
        }
    }

    /// Approves the login waiting with `code`, for `device` when given.
    async fn approve(&self, code: &str, device: Option<String>) -> Result<(), ErrorCode> {
        let CommandResult::PasskeyChallenge { challenge, .. } =
            send(&self.owner, &self.hub_id, CommandBody::PasskeyChallenge).await
        else {
            panic!("expected a passkey challenge");
        };
        let approve = CommandBody::ApproveLogin {
            code: code.into(),
            assertion: Box::new(self.passkey.assert(&challenge)),
            device,
        };
        match tokio::time::timeout(TIMEOUT, self.owner.send(self.hub_id.clone(), approve))
            .await
            .unwrap()
        {
            Ok(CommandResult::LoginApproved { .. }) => Ok(()),
            Ok(other) => panic!("{other:?}"),
            Err(Error::Rejected { info }) => Err(info.code),
            Err(err) => panic!("{err}"),
        }
    }

    /// Stops the host and starts it again on its data dir and bridge port, as an update
    /// restarts it.
    async fn restart_host(self) -> Self {
        let dir = self.host.data_dir.parent().unwrap().to_owned();
        let Self { host, .. } = self;
        host.stop().await;
        let host = Daemon::start(&dir, Some(self.bridge)).await;
        Self { host, ..self }
    }

    async fn stop(self) {
        drop(self.owner);
        self.host.stop().await;
        self.hub.stop().await;
    }
}

/// A browser on the host's computer signs in to the hub through the bridge. The hub names the
/// socket the login came in on, and the host vouches for it as a stream of its bridge, from
/// the web app, while the stream is open: an approval can say the login came through herder on
/// this computer. A login made elsewhere is vouched for by nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_through_the_bridge_is_vouched_for_while_its_stream_is_open() {
    let fleet = Fleet::start(false, false).await;
    let page = Page::at(WEB_APP, fleet.bridge).await;
    let browser = fleet.browser("browser");
    let (code, login) = fleet
        .log_in(&browser, vec![page.url(&fleet.hub_fingerprint)])
        .await;
    let (device, peer, route) = fleet.waiting(&code).await;
    assert_eq!(route, LoginRoute::Direct);
    assert_eq!(fleet.vouches(&peer).await, Ok(WEB_APP.to_owned()));
    // Another socket, or the host's own fingerprint as the target, is vouched for by nothing.
    assert_eq!(fleet.vouches("127.0.0.1:1").await, Err(ErrorCode::NotFound));
    let other = CommandBody::InspectBridge {
        target: "ef".repeat(32),
        peer: peer.clone(),
    };
    assert_eq!(
        refused(&fleet.owner, &fleet.host_id, other).await,
        ErrorCode::NotFound
    );

    // Approved for the device the approver looked at, the browser is signed in, through the
    // bridge.
    assert_eq!(
        fleet.approve(&code, Some("00".repeat(32))).await,
        Err(ErrorCode::Conflict)
    );
    fleet.approve(&code, Some(device)).await.unwrap();
    let machine = tokio::time::timeout(TIMEOUT, login)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(machine.host_id, fleet.hub_id);
    machine_when(&browser, |m| {
        m.host_id == fleet.hub_id && m.connection == ConnectionState::Connected
    })
    .await;

    // The browser gone, its stream ends, and the bridge vouches for it no more.
    drop(browser);
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    while fleet.vouches(&peer).await.is_ok() {
        assert!(tokio::time::Instant::now() < deadline, "still vouched for");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // A login at the hub's own address came through no bridge.
    let elsewhere = fleet.browser("elsewhere");
    let (code, _login) = fleet
        .log_in(&elsewhere, vec![fleet.hub_address.clone()])
        .await;
    let (_, peer, _) = fleet.waiting(&code).await;
    assert_eq!(fleet.vouches(&peer).await, Err(ErrorCode::NotFound));

    drop(elsewhere);
    fleet.stop().await;
}

/// The status the bridge answers an upgrade request with `origin` and `host`, to `path`.
async fn upgrade(port: u16, path: &str, origin: Option<&str>, host: Option<&str>) -> u16 {
    let mut request = format!("GET {path} HTTP/1.1\r\n");
    if let Some(host) = host {
        request.push_str(&format!("Host: {host}\r\n"));
    }
    if let Some(origin) = origin {
        request.push_str(&format!("Origin: {origin}\r\n"));
    }
    request.push_str(
        "Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n",
    );
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    let mut byte = [0; 1];
    while !answer.ends_with(b"\r\n") {
        assert_ne!(stream.read(&mut byte).await.unwrap(), 0, "no answer");
        answer.push(byte[0]);
    }
    let answer = String::from_utf8(answer).unwrap();
    answer.split(' ').nth(1).unwrap().parse().unwrap()
}

/// The bridge refuses another site's page, a request with no page, a name rebound to loopback,
/// and a fingerprint of neither the hub nor the host, each before it dials anything; and a
/// request that is no WebSocket upgrade at all. The web app's probe opens and dials nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_bridge_refuses_what_is_not_the_web_app_without_dialling() {
    let fleet = Fleet::start(false, true).await;
    let port = fleet.bridge;
    let to_hub = bridge_path(&fleet.hub_fingerprint);
    let host = format!("127.0.0.1:{port}");
    // The host's link opens its connections to the hub first; then the door counts only the
    // bridge's.
    let mut before = fleet.hub_at.accepted();
    loop {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let now = fleet.hub_at.accepted();
        if now == before {
            break;
        }
        before = now;
    }
    for (origin, host, path, status) in [
        (
            Some("https://evil.example"),
            Some(host.as_str()),
            &to_hub,
            403,
        ),
        (None, Some(host.as_str()), &to_hub, 403),
        (Some(WEB_APP), Some("evil.example"), &to_hub, 403),
        (Some(WEB_APP), None, &to_hub, 403),
        (
            Some(WEB_APP),
            Some(host.as_str()),
            &bridge_path(&"ef".repeat(32)),
            404,
        ),
        // The web app's probe opens, so the page learns herder runs here, but dials nothing.
        (
            Some(WEB_APP),
            Some(host.as_str()),
            &"/bridge/".to_owned(),
            101,
        ),
        (
            Some("https://evil.example"),
            Some(host.as_str()),
            &"/bridge/".to_owned(),
            403,
        ),
    ] {
        assert_eq!(
            upgrade(port, path, origin, host).await,
            status,
            "{origin:?} {host:?} {path}"
        );
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        fleet.hub_at.accepted(),
        before,
        "the bridge dialled the hub"
    );

    // Not a WebSocket upgrade: 400.
    let mut plain = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    plain
        .write_all(format!("GET / HTTP/1.1\r\nHost: {host}\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut answer = String::new();
    plain.read_to_string(&mut answer).await.unwrap();
    assert!(answer.starts_with("HTTP/1.1 400"), "{answer}");

    // The web app's request is taken.
    assert_eq!(
        upgrade(port, &to_hub, Some(WEB_APP), Some(&host)).await,
        101
    );

    // Where something on the way translates the bridge's socket, as the door does here and
    // source NAT would, the hub names a socket the bridge never opened: nothing is vouched for,
    // and an approval shows the ordinary sheet.
    let page = Page::at(WEB_APP, port).await;
    let browser = fleet.browser("browser");
    let (code, _login) = fleet
        .log_in(&browser, vec![page.url(&fleet.hub_fingerprint)])
        .await;
    let (_, peer, _) = fleet.waiting(&code).await;
    assert_eq!(fleet.vouches(&peer).await, Err(ErrorCode::NotFound));
    drop(browser);
    fleet.stop().await;
}

/// What the bridge's probe says before it closes, read as the web app reads it.
async fn probe(port: u16) -> herder_protocol::BridgeHello {
    use futures_util::StreamExt as _;
    use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest as _};
    let mut request = format!("ws://127.0.0.1:{port}{}", bridge_path(""))
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("Origin", WEB_APP.parse().unwrap());
    let (mut ws, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    let Some(Ok(Message::Text(text))) = ws.next().await else {
        panic!("the probe said nothing");
    };
    // Then it closes.
    assert!(matches!(
        ws.next().await,
        Some(Ok(Message::Close(_))) | None
    ));
    serde_json::from_str(&text).unwrap()
}

/// The web app's probe learns, with no link, which machine runs the bridge and the hub it is
/// linked to, by the fingerprints it pins them by and the names the hub gave.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_probe_names_this_machine_and_its_hub() {
    let fleet = Fleet::start(false, false).await;
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    let hello = loop {
        let hello = probe(fleet.bridge).await;
        // The hub names itself in its hello to the host, which may still be on its way.
        if hello.hub.as_ref().is_some_and(|hub| hub.name.is_some()) {
            break hello;
        }
        assert!(tokio::time::Instant::now() < deadline, "{hello:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(hello.machine.host_id, fleet.host_id);
    assert_eq!(hello.machine.fingerprint, fleet.host_fingerprint);
    assert_eq!(hello.machine.name, herder_daemon::host_name());
    let hub = hello.hub.unwrap();
    assert_eq!(hub.fingerprint, fleet.hub_fingerprint);
    assert_eq!(hub.host_id, Some(fleet.hub_id.clone()));
    assert_eq!(
        hub.name,
        Some(herder_daemon::hub::hub_name(&herder_daemon::host_name()))
    );
    // The hello's fingerprints are the bridge's targets.
    assert_eq!(
        upgrade(
            fleet.bridge,
            &bridge_path(&hub.fingerprint),
            Some(WEB_APP),
            Some(&format!("127.0.0.1:{}", fleet.bridge))
        )
        .await,
        101
    );

    // Unlinked, it names this machine only.
    let unlink = CommandBody::UnlinkHub;
    send(&fleet.owner, &fleet.host_id, unlink).await;
    let hello = probe(fleet.bridge).await;
    assert_eq!(hello.machine.fingerprint, fleet.host_fingerprint);
    assert_eq!(hello.hub, None);
    fleet.stop().await;
}

/// The hub's address no longer answers, as for a laptop away from home: the bridge reaches the
/// hub through the host's herder WireGuard enrollment, and the hub names the login's socket
/// inside the tunnel, which the bridge vouches for.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_bridge_reaches_the_hub_through_its_wireguard_when_its_address_fails() {
    let mut fleet = Fleet::start(true, true).await;
    fleet.hub_at.close().await;
    let page = Page::at(WEB_APP, fleet.bridge).await;
    let browser = fleet.browser("browser");
    let (code, login) = fleet
        .log_in(&browser, vec![page.url(&fleet.hub_fingerprint)])
        .await;
    let (device, peer, route) = fleet.waiting(&code).await;
    assert_eq!(route, LoginRoute::Hub, "inside the hub's WireGuard");
    assert!(peer.starts_with("10.247."), "{peer}");
    assert_eq!(fleet.vouches(&peer).await, Ok(WEB_APP.to_owned()));
    fleet.approve(&code, Some(device)).await.unwrap();
    tokio::time::timeout(TIMEOUT, login)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    drop(browser);
    fleet.stop().await;
}

/// Logins parked through the bridge, waiting for approval: the hub takes as many from one
/// address as it lets wait ([`PENDING_LOGINS_PER_CLIENT`]) and refuses the next; the bridge
/// carries at most sixteen streams to the hub and refuses a seventeenth; and the host's own link
/// to the hub still reconnects beside them all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn logins_parked_through_the_bridge_leave_the_hosts_link_room() {
    let fleet = Fleet::start(false, true).await;
    let page = Page::at(WEB_APP, fleet.bridge).await;
    let url = page.url(&fleet.hub_fingerprint);
    // Every connection the door took so far is the host link's. The hub lists the host online
    // while the link's first check is connected, before the link opens its own sockets. Those
    // come in order, the check, then control, then backup, which waits for control's hello:
    // once the door carries two, its control socket is among them.
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    while fleet.hub_at.open() < 2 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the link never opened its sockets"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let linked = fleet.hub_at.accepted();
    let mut parked = Vec::new();
    let mut browsers = Vec::new();
    for n in 0..PENDING_LOGINS_PER_CLIENT {
        let browser = fleet.browser(&format!("browser-{n}"));
        parked.push(fleet.log_in(&browser, vec![url.clone()]).await);
        browsers.push(browser);
    }
    // The bridge's other places, taken by streams that never sign in.
    let mut held = Vec::new();
    for _ in PENDING_LOGINS_PER_CLIENT..16 {
        let (status, stream) = open_stream(fleet.bridge, &fleet.hub_fingerprint).await;
        assert_eq!(status, 101);
        held.push(stream);
    }
    let (status, _) = open_stream(fleet.bridge, &fleet.hub_fingerprint).await;
    assert_ne!(status, 101, "a seventeenth stream was carried");
    // With a place free again, the hub refuses one login more from the same address.
    drop(held.pop());
    let over = fleet.browser("one-too-many");
    let machine = FleetMachine::at(vec![url.clone()], fleet.hub_fingerprint.clone());
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    let refused = loop {
        let tried = tokio::time::timeout(TIMEOUT, over.log_in(machine.clone(), |_, _| {}))
            .await
            .unwrap();
        match tried {
            Err(Error::Rejected { info }) => break info.code,
            // The dropped stream's place may not be free yet.
            Err(_) if tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(
        refused,
        ErrorCode::Unavailable,
        "a login past the hub's cap"
    );

    // The link drops; it reconnects with every parked login still waiting.
    let before = fleet.hub_at.accepted();
    fleet.hub_at.cut_first(linked);
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    while fleet.hub_at.accepted() == before {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the link never redialled"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    fleet.host_online().await;
    for (code, _) in &parked {
        fleet.waiting(code).await;
    }

    drop((parked, browsers, over, held));
    fleet.stop().await;
}

/// Opens a stream to `target` through the bridge on `port`, as the web app does: the status it
/// is answered with, and the stream, which holds its place while it stays open.
async fn open_stream(port: u16, target: &str) -> (u16, TcpStream) {
    let request = format!(
        "GET {} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {WEB_APP}\r\n\
         Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n",
        bridge_path(target)
    );
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    let mut byte = [0; 1];
    while !answer.ends_with(b"\r\n\r\n") {
        let read = tokio::time::timeout(TIMEOUT, stream.read(&mut byte))
            .await
            .unwrap()
            .unwrap();
        assert_ne!(read, 0, "no answer");
        answer.push(byte[0]);
    }
    let answer = String::from_utf8(answer).unwrap();
    (answer.split(' ').nth(1).unwrap().parse().unwrap(), stream)
}

/// The bridge also reaches the daemon it belongs to: a browser on the computer signs in to it,
/// served as a tunnel listener's connection, and an approval sees where from.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_browser_signs_in_to_this_daemon_through_its_own_bridge() {
    let fleet = Fleet::start(false, false).await;
    let page = Page::at(WEB_APP, fleet.bridge).await;
    let browser = fleet.browser("browser");
    let machine = FleetMachine::at(
        vec![page.url(&fleet.host_fingerprint)],
        fleet.host_fingerprint.clone(),
    );
    let (code, login) = log_in(&browser, machine).await;
    let inspect = CommandBody::InspectLogin { code: code.clone() };
    let CommandResult::WaitingLogin { address, route, .. } =
        send(&fleet.owner, &fleet.host_id, inspect).await
    else {
        panic!("expected the waiting login");
    };
    assert_eq!(
        (address.as_deref(), route),
        (Some("127.0.0.1"), LoginRoute::Direct)
    );
    let CommandResult::PasskeyChallenge { challenge, .. } =
        send(&fleet.owner, &fleet.host_id, CommandBody::PasskeyChallenge).await
    else {
        panic!("expected a passkey challenge");
    };
    let approve = CommandBody::ApproveLogin {
        code,
        assertion: Box::new(fleet.host_passkey.assert(&challenge)),
        device: None,
    };
    assert!(matches!(
        send(&fleet.owner, &fleet.host_id, approve).await,
        CommandResult::LoginApproved { .. }
    ));
    let machine = tokio::time::timeout(TIMEOUT, login)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(machine.host_id, fleet.host_id);
    drop(browser);
    fleet.stop().await;
}

/// The daemon on the browser's computer restarts, as an update restarts it: the browser's
/// connection to the hub through its bridge drops with it, and comes back by itself once the
/// bridge listens again, with nothing for the person to do.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_browser_reconnects_through_the_bridge_when_its_daemon_restarts() {
    let fleet = Fleet::start(false, false).await;
    let page = Page::at(WEB_APP, fleet.bridge).await;
    let browser = fleet.browser("browser");
    let (code, login) = fleet
        .log_in(&browser, vec![page.url(&fleet.hub_fingerprint)])
        .await;
    fleet.approve(&code, None).await.unwrap();
    tokio::time::timeout(TIMEOUT, login)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let hub_id = fleet.hub_id.clone();
    let before = machine_when(&browser, |m| {
        m.host_id == hub_id && m.connection == ConnectionState::Connected
    })
    .await;

    let fleet = fleet.restart_host().await;
    let after = machine_when(&browser, |m| {
        m.host_id == hub_id
            && m.connection == ConnectionState::Connected
            && m.quality.reconnects > before.quality.reconnects
    })
    .await;
    assert_eq!(after.address, Some(page.url(&fleet.hub_fingerprint)));
    drop(browser);
    fleet.stop().await;
}

/// The hub doesn't answer, and the host has no other way to it: the page hears that herder on
/// this computer can't reach the hub, and nothing of where the hub is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_the_bridge_cannot_reach_is_named_to_the_page_by_nothing_but_that() {
    let mut fleet = Fleet::start(false, true).await;
    fleet.hub_at.close().await;
    let request = format!(
        "GET {} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nOrigin: {WEB_APP}\r\nConnection: Upgrade\r\n\
         Upgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n",
        bridge_path(&fleet.hub_fingerprint),
        fleet.bridge
    );
    let mut stream = TcpStream::connect(("127.0.0.1", fleet.bridge))
        .await
        .unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    tokio::time::timeout(TIMEOUT, stream.read_to_end(&mut answer))
        .await
        .unwrap()
        .unwrap();
    let answer = String::from_utf8_lossy(&answer);
    assert!(
        answer.starts_with("HTTP/1.1 5"),
        "refused as unreachable: {answer}"
    );
    assert!(answer.contains("cannot reach the hub"), "{answer}");
    let door = fleet.hub_at.addr.to_string();
    let (door_ip, door_port) = door.rsplit_once(':').unwrap();
    assert!(
        !answer.contains(&door) && !answer.contains(&format!(":{door_port}")),
        "the page learns where the hub is: {answer} ({door_ip})"
    );
    fleet.stop().await;
}
