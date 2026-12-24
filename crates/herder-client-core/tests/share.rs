//! A link shared right after the device connects to its hub, before the hub said it is one,
//! still carries the hub's sign-in pass: whether the hub's status is still on its way, or the
//! hub, just started, has not sent one yet but lists its hosts.
//!
//! The hub is `herder_daemon::hub::Server`, in this process; it signs relay tokens, so it
//! gives a pass, for a relay that is never reached. The device reaches it only through
//! [`Slow`], which holds back the hub's status ([`Hold`]).

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use herder_client_core::auth::{DeviceKey, client_config};
use herder_client_core::{Client, ConnectionState, Machine};
use herder_daemon::auth::Auth;
use herder_daemon::auth::authenticator::Join;
use herder_daemon::config::Retention;
use herder_daemon::hub::{HubStore, LIVENESS_TIMEOUT, Server};
use herder_daemon::ws::{Host, Tls};
use herder_protocol::{ClientMessage, DeviceId, HostId, Role, ServerMessage};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::{TlsAcceptor, TlsConnector};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_util::sync::CancellationToken;

const TIMEOUT: Duration = Duration::from_secs(30);

/// How long [`Slow`] holds back the hub's status.
const HELD: Duration = Duration::from_secs(2);

/// What [`Slow`] holds back.
#[derive(Clone, Copy)]
enum Hold {
    /// The hub's status and everything after it, as a slow network does.
    Behind,
    /// The hub's status alone, as a hub just started sends it: after all else it sends a new
    /// connection.
    Late,
}

/// A hub in this process that signs relay tokens, and so gives a sign-in pass.
struct Hub {
    addr: SocketAddr,
    fingerprint: String,
    auth: Arc<Auth>,
    shutdown: CancellationToken,
}

impl Hub {
    /// Starts a hub on `dir`; one that lists the host `devbox` if `listed`.
    async fn start(dir: &Path, listed: bool) -> Self {
        std::fs::create_dir_all(dir.join("tls")).unwrap();
        let tls = Tls::load_or_create(&dir.join("tls"), "hub").unwrap();
        let fingerprint = tls.fingerprint().to_owned();
        let auth = Arc::new(Auth::open(dir).unwrap());
        let host = Host {
            id: HostId::new("hub"),
            name: "hub".into(),
        };
        let mut store = HubStore::open(dir.join("hub.db")).unwrap();
        if listed {
            let device = DeviceId::new("devbox-device");
            let paired = std::slice::from_ref(&device);
            let host = HostId::new("devbox");
            assert!(store.bind(&device, &host, "devbox", None, paired).unwrap());
        }
        let server = Server::new(
            tls,
            Arc::clone(&auth),
            store,
            host,
            LIVENESS_TIMEOUT,
            Retention::default(),
            None,
        );
        // Nothing listens there: the pass only needs the hub to sign a token for it.
        server.use_cloudflare_relay("http://127.0.0.1:9", "relay-secret-for-tests");
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let shutdown = CancellationToken::new();
        tokio::spawn(server.run(vec![listener], shutdown.clone()));
        Self {
            addr,
            fingerprint,
            auth,
            shutdown,
        }
    }
}

/// Forwards a device's connections to the hub, with the hub's certificate and the device's
/// key, and holds back the hub's status for [`HELD`], as `hold` says.
struct Slow {
    addr: SocketAddr,
}

impl Slow {
    async fn to(hub: &Hub, hub_dir: &Path, device: &DeviceKey, hold: Hold) -> Self {
        let pem = |file: &str| std::fs::read(hub_dir.join("tls").join(file)).unwrap();
        let cert = CertificateDer::from_pem_slice(&pem("cert.pem")).unwrap();
        let key = PrivateKeyDer::from_pem_slice(&pem("key.pem")).unwrap();
        let provider = Arc::new(ring_provider());
        let served = rustls::ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .unwrap();
        let acceptor = TlsAcceptor::from(Arc::new(served));
        let connector =
            TlsConnector::from(Arc::new(client_config(&hub.fingerprint, device).unwrap()));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hub_addr = hub.addr;
        tokio::spawn(async move {
            while let Ok((near, _)) = listener.accept().await {
                let (acceptor, connector) = (acceptor.clone(), connector.clone());
                tokio::spawn(async move {
                    let Ok(near) = acceptor.accept(near).await else {
                        return;
                    };
                    let Ok(near) = tokio_tungstenite::accept_async(near).await else {
                        return;
                    };
                    let far = TcpStream::connect(hub_addr).await.unwrap();
                    let name = ServerName::try_from("herder").unwrap();
                    let far = connector.connect(name, far).await.unwrap();
                    let request = "wss://herder/".into_client_request().unwrap();
                    let (far, _) = tokio_tungstenite::client_async(request, far).await.unwrap();
                    forward(near, far, hold).await;
                });
            }
        });
        Self { addr }
    }
}

/// rustls's *ring* provider, as herder serves with; deprecated by rustls 0.23.48 for lacking
/// post-quantum key exchange, with no undeprecated *ring* replacement (`auth::ring_provider`).
#[expect(deprecated)]
fn ring_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// Carries messages both ways until either side ends.
async fn forward<N, F>(near: N, far: F, hold: Hold)
where
    N: StreamExt<Item = tokio_tungstenite::tungstenite::Result<Message>> + SinkExt<Message> + Unpin,
    F: StreamExt<Item = tokio_tungstenite::tungstenite::Result<Message>> + SinkExt<Message> + Unpin,
{
    let (mut near_tx, mut near_rx) = near.split();
    let (mut far_tx, mut far_rx) = far.split();
    let up = async {
        while let Some(Ok(message)) = near_rx.next().await {
            // Plain text both ways, so that the hub's status can be told apart.
            let message = match &message {
                Message::Text(text) => match serde_json::from_str(text) {
                    Ok(ClientMessage::Hello(mut hello)) => {
                        hello.deflate = false;
                        let hello = ClientMessage::Hello(hello);
                        Message::text(serde_json::to_string(&hello).unwrap())
                    }
                    _ => message,
                },
                _ => message,
            };
            if far_tx.send(message).await.is_err() {
                return;
            }
        }
    };
    let (late_tx, mut late_rx) = tokio::sync::mpsc::unbounded_channel();
    let down = async {
        let mut held = false;
        loop {
            let message = tokio::select! {
                Some(Ok(message)) = far_rx.next() => message,
                Some(message) = late_rx.recv() => message,
                else => return,
            };
            if let Message::Text(text) = &message
                && !held
                && matches!(serde_json::from_str(text), Ok(ServerMessage::HubStatus(_)))
            {
                held = true;
                match hold {
                    Hold::Behind => tokio::time::sleep(HELD).await,
                    Hold::Late => {
                        let late_tx = late_tx.clone();
                        tokio::spawn(async move {
                            tokio::time::sleep(HELD).await;
                            let _ = late_tx.send(message);
                        });
                        continue;
                    }
                }
            }
            if near_tx.send(message).await.is_err() {
                return;
            }
        }
    };
    tokio::select! {
        () = up => {}
        () = down => {}
    }
}

/// The key the device signs in to `host` with, as the client saved it.
fn device_key(config_dir: &Path, host: &HostId) -> DeviceKey {
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(config_dir.join("machines.json")).unwrap()).unwrap();
    let machine = saved["machines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|machine| machine["host_id"] == host.as_str())
        .unwrap();
    DeviceKey::from_pem(machine["device_key"].as_str().unwrap()).unwrap()
}

async fn machine_when(client: &Client, ready: impl Fn(&Machine) -> bool) -> Machine {
    let changes = client.changes();
    tokio::time::timeout(TIMEOUT, async {
        loop {
            if let Some(machine) = client.machines().into_iter().find(&ready) {
                return machine;
            }
            changes.next().await;
        }
    })
    .await
    .expect("the client never saw it")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_link_shared_while_the_hubs_status_is_on_its_way_carries_its_pass() {
    shared_before_the_status(false, Hold::Behind).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_link_shared_before_a_hub_just_started_sends_its_status_carries_its_pass() {
    shared_before_the_status(true, Hold::Late).await;
}

/// Shares a link as soon as a fresh client connects to a hub, which lists a host if `listed`,
/// through [`Slow`] holding the hub's status as `hold` says; the link must carry the pass.
async fn shared_before_the_status(listed: bool, hold: Hold) {
    let tmp = tempfile::tempdir().unwrap();
    let hub_dir = tmp.path().join("hub");
    let hub = Hub::start(&hub_dir, listed).await;
    let config_dir = tmp.path().join("client");
    let client = Client::open(
        config_dir.to_str().unwrap().to_owned(),
        "herder-test".into(),
    )
    .unwrap();
    let (_, on_hub) = Join::open(&hub.auth, Role::Owner)
        .join(
            &client,
            vec![hub.addr.to_string()],
            &hub.fingerprint,
            "alice",
        )
        .await;
    let hub_id = on_hub.host_id;

    // From now on the device reaches the hub only through the slow network; and the hub is
    // at home too, which a link names.
    let slow = Slow::to(&hub, &hub_dir, &device_key(&config_dir, &hub_id), hold).await;
    let home = "192.0.2.1:7447".to_owned();
    client
        .set_addresses(hub_id.clone(), vec![slow.addr.to_string(), home.clone()])
        .unwrap();
    drop(client);

    // The app opens and shares as soon as the hub answers, before its status came.
    let client = Client::open(
        config_dir.to_str().unwrap().to_owned(),
        "herder-test".into(),
    )
    .unwrap();
    let machine = machine_when(&client, |m| {
        m.host_id == hub_id && m.connection == ConnectionState::Connected
    })
    .await;
    assert_eq!(machine.hub, None, "the status came first");
    let link = tokio::time::timeout(TIMEOUT, client.share())
        .await
        .unwrap()
        .unwrap();
    let on_link = &link.machines[0];
    let pass = on_link.pass.as_ref().expect("the hub's pass");
    assert!(pass.relay.is_some(), "{pass:?}");
    assert_eq!(on_link.hosts, [home]);
    assert_eq!(on_link.host_id.as_ref(), Some(&hub_id));
    hub.shutdown.cancel();
}
