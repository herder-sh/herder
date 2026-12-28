//! `herder hub wireguard` as an owner runs it: the real binary, signed in through `herder login`
//! to a hub in this process, turning herder's WireGuard on the hub on, reading it back and
//! turning it off, through `get_remote_access` and `set_remote_access`.

use std::path::Path;
use std::process::Output;
use std::sync::Arc;
use std::time::Duration;

use herder_client_core::LoginUri;
use herder_daemon::auth::Auth;
use herder_daemon::auth::authenticator;
use herder_daemon::config::Retention;
use herder_daemon::hub::cloudflare::ManagedTunnel;
use herder_daemon::hub::{HubStore, LIVENESS_TIMEOUT, Server};
use herder_daemon::ws::{Host, Identity, Tls};
use herder_protocol::{HostId, Role};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

const TIMEOUT: Duration = Duration::from_secs(30);

struct Hub {
    auth: Arc<Auth>,
    owner: Identity,
    address: String,
    fingerprint: String,
}

/// A hub named `draugelis` on `dir`, setting up remote access, owned by `tomas`.
async fn hub(dir: &Path, shutdown: CancellationToken) -> Hub {
    std::fs::create_dir_all(dir.join("tls")).unwrap();
    let tls = Tls::load_or_create(&dir.join("tls"), "draugelis").unwrap();
    let auth = Arc::new(Auth::open(dir).unwrap());
    let (_, owner) = authenticator::enroll(&auth, "tomas", Role::Owner, "fp-owner-app");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hub = Hub {
        auth: Arc::clone(&auth),
        owner,
        address: listener.local_addr().unwrap().to_string(),
        fingerprint: tls.fingerprint().to_owned(),
    };
    let server = Server::new(
        tls,
        auth,
        HubStore::open(dir.join("hub.db")).unwrap(),
        Host {
            id: HostId::new("draugelis"),
            name: "draugelis".into(),
        },
        LIVENESS_TIMEOUT,
        Retention::default(),
        None,
    );
    // Cloudflare stays unset, so its API is never called.
    let api = "http://127.0.0.1:9";
    let tunnel = ManagedTunnel::open(dir, api, None).unwrap();
    let port = listener.local_addr().unwrap().port();
    server
        .use_remote_access(dir, api, tunnel, port, shutdown.clone())
        .unwrap();
    tokio::spawn(server.run(vec![listener], shutdown));
    hub
}

/// Signs the terminal of the profile in `home` in to `hub`, approved by the owner's app.
async fn log_in(home: &Path, hub: &Hub) {
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_herder"))
        .args(["login", &hub.address, "--fingerprint", &hub.fingerprint])
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let link = tokio::time::timeout(TIMEOUT, async {
        while let Some(line) = lines.next_line().await.unwrap() {
            if let Some((_, link)) = line.split_once("open ") {
                return link.to_owned();
            }
        }
        panic!("herder login showed no link");
    })
    .await
    .unwrap();
    let code = link.parse::<LoginUri>().unwrap().code;
    hub.auth.approve_login(&hub.owner, &code, None).unwrap();
    while lines.next_line().await.unwrap().is_some() {}
    let status = tokio::time::timeout(TIMEOUT, child.wait()).await.unwrap();
    assert!(status.unwrap().success());
}

async fn herder(home: &Path, args: &[&str]) -> Output {
    let child = tokio::process::Command::new(env!("CARGO_BIN_EXE_herder"))
        .args(args)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .kill_on_drop(true)
        .output();
    tokio::time::timeout(TIMEOUT, child).await.unwrap().unwrap()
}

fn stdout(output: &Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// A UDP port free now, for the hub's WireGuard to bind.
fn free_udp_port() -> u16 {
    std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_owner_turns_the_hubs_wireguard_on_and_off() {
    let dir = tempfile::tempdir().unwrap();
    let shutdown = CancellationToken::new();
    let hub = hub(&dir.path().join("hub"), shutdown.clone()).await;
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    log_in(&home, &hub).await;

    let off = "herder's WireGuard on draugelis is off";
    assert_eq!(
        stdout(&herder(&home, &["hub", "wireguard", "status"]).await),
        off
    );

    let port = free_udp_port().to_string();
    let on = format!(
        "herder's WireGuard on draugelis is on: devices send to home.example.net:51900; \
         forward UDP port {port} to draugelis"
    );
    let args = [
        "hub",
        "wireguard",
        "on",
        "--endpoint",
        "home.example.net:51900",
        "--port",
        &port,
        "--machine",
        "draugelis",
    ];
    assert_eq!(stdout(&herder(&home, &args).await), on);
    assert_eq!(
        stdout(&herder(&home, &["hub", "wireguard", "status"]).await),
        on
    );

    assert_eq!(
        stdout(&herder(&home, &["hub", "wireguard", "off"]).await),
        off
    );
    assert_eq!(
        stdout(&herder(&home, &["hub", "wireguard", "status"]).await),
        off
    );
    shutdown.cancel();
}

/// `herder login` with the `herder://fleet` link an app of the person shares, on a terminal
/// that reaches the hub at no address of its own: it gets there through the link's sign-in
/// pass, shows a code the owner approves, enrolls its own WireGuard key, and saves no pass.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_terminal_away_from_home_logs_in_with_a_fleet_link_through_the_hubs_pass() {
    let dir = tempfile::tempdir().unwrap();
    let shutdown = CancellationToken::new();
    let hub = hub(&dir.path().join("hub"), shutdown.clone()).await;
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    log_in(&home, &hub).await;
    let port = free_udp_port().to_string();
    let endpoint = format!("127.0.0.1:{port}");
    let args = [
        "hub",
        "wireguard",
        "on",
        "--endpoint",
        &endpoint,
        "--port",
        &port,
        "--machine",
        "draugelis",
    ];
    stdout(&herder(&home, &args).await);

    // The person's device shares the link. The hub is at home for it, at an address the
    // terminal away from home does not reach: a link leaves out loopback.
    let sharing = herder_client_core::Client::open(
        home.join("config/herder").to_str().unwrap().to_owned(),
        "herder-test".into(),
    )
    .unwrap();
    let hub_id = HostId::new("draugelis");
    sharing
        .set_addresses(
            hub_id.clone(),
            vec!["192.0.2.1:7447".into(), hub.address.clone()],
        )
        .unwrap();
    let link = tokio::time::timeout(TIMEOUT, async {
        loop {
            let connected = sharing.machines().iter().any(|m| {
                m.connection == herder_client_core::ConnectionState::Connected
                    && m.person_id.is_some()
                    // Told after the hello: until then a link goes without the hub's pass.
                    && m.hub.is_some()
            });
            if connected && let Ok(link) = sharing.share().await {
                return link;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    let peer = link.machines[0]
        .pass
        .clone()
        .and_then(|pass| pass.wireguard)
        .expect("the hub's WireGuard pass");
    assert_eq!(link.machines[0].hosts, ["192.0.2.1:7447"]);
    drop(sharing);

    let away = dir.path().join("away");
    std::fs::create_dir_all(&away).unwrap();
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_herder"))
        .args(["login", &link.to_string()])
        .env("HOME", &away)
        .env("XDG_CONFIG_HOME", away.join("config"))
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut shown = Vec::new();
    let code = tokio::time::timeout(TIMEOUT, async {
        while let Some(line) = lines.next_line().await.unwrap() {
            shown.push(line.clone());
            if let Some((_, uri)) = line.split_once("open ") {
                return uri.parse::<LoginUri>().unwrap().code;
            }
        }
        panic!("herder login showed no link: {shown:?}");
    })
    .await
    .unwrap();
    hub.auth.approve_login(&hub.owner, &code, None).unwrap();
    while let Some(line) = lines.next_line().await.unwrap() {
        shown.push(line);
    }
    let status = tokio::time::timeout(TIMEOUT, child.wait()).await.unwrap();
    let shown = shown.join("\n");
    println!("$ herder login '<herder://fleet link>'\n{shown}");
    assert!(status.unwrap().success(), "{shown}");
    assert!(shown.contains("✓ Signed in to draugelis."), "{shown}");

    let profile = std::fs::read_to_string(away.join("config/herder/machines.json")).unwrap();
    assert!(
        !profile.contains(&peer.private_key),
        "the pass's key is saved"
    );
    let profile: serde_json::Value = serde_json::from_str(&profile).unwrap();
    let enrollment = &profile["machines"][0]["wireguard"];
    assert!(enrollment.is_object(), "no own WireGuard key: {profile}");
    assert_ne!(enrollment["address"], peer.enrollment.address.as_str());
    shutdown.cancel();
}
