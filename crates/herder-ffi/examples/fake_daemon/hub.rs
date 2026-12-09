//! `fake_daemon --hub`: a hub that keeps secrets, for the apps' secrets screen and its UI
//! test. Two hosts, `devbox` and `laptop`, have replicated to it and are offline; it holds no
//! sessions, sets or secrets until a client adds them. Its owner is the fake daemons' owner.

use std::sync::Arc;

use anyhow::Result;
use herder_client_core::{FleetLink, FleetMachine};
use herder_daemon::auth::Auth;
use herder_daemon::config::Retention;
use herder_daemon::hub::{HubStore, LIVENESS_TIMEOUT, SecretsKey, Server};
use herder_daemon::ws::{Host, Tls};
use herder_protocol::{DeviceId, HostId, Role};
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

/// The hosts that replicated to the hub, as ids and names.
pub const HOSTS: [(&str, &str); 2] = [("devbox", "devbox"), ("laptop", "laptop")];

/// A running hub; [`Hub::stop`] stops it and removes everything it created.
pub struct Hub {
    /// The `herder://fleet` link of the hub.
    pub link: String,
    /// Its owner's passkey, as `Authenticator::export` gives it.
    pub passkey: String,
    shutdown: CancellationToken,
    server: JoinHandle<()>,
    _tmp: TempDir,
}

impl Hub {
    /// Starts the hub on the current tokio runtime.
    pub async fn start() -> Result<Self> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        std::fs::create_dir_all(dir.join("tls"))?;
        let tls = Tls::load_or_create(&dir.join("tls"), "fake-hub")?;
        let auth = Arc::new(Auth::open(dir)?);
        let mut store = HubStore::open(dir.join("hub.db"))?;
        for (id, name) in HOSTS {
            store.bind(&DeviceId::new(id), &HostId::new(id), name, None, &[])?;
        }
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let link = FleetLink {
            person: super::support::person(super::support::OWNER),
            machines: vec![FleetMachine {
                hosts: vec![listener.local_addr()?.to_string()],
                fingerprint: tls.fingerprint().to_owned(),
                name: Some("fake-hub".into()),
                host_id: None,
                pass: None,
            }],
        }
        .to_string();
        let passkey = super::support::enroll(&auth, super::support::OWNER, Role::Owner);
        let host = Host {
            id: HostId::new("fake-hub"),
            name: "fake-hub".into(),
        };
        let server = Server::new(
            tls,
            auth,
            store,
            host,
            LIVENESS_TIMEOUT,
            Retention::default(),
            Some(SecretsKey::new(&[7; 32])),
        );
        let shutdown = CancellationToken::new();
        let server = tokio::spawn(server.run(vec![listener], shutdown.clone()));
        Ok(Self {
            link,
            passkey,
            shutdown,
            server,
            _tmp: tmp,
        })
    }

    /// Stops the hub and waits until it has.
    pub async fn stop(self) -> Result<()> {
        self.shutdown.cancel();
        Ok(self.server.await?)
    }
}
