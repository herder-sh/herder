//! Disaster drill: host A loses its disk, and its session goes on on host B from the hub.
//!
//! Everything runs on this machine in scratch dirs, as separate processes: a hub (`herder
//! daemon` in hub mode), hosts A and B, a bare git `origin` both hosts clone. A runs a few
//! turns that change code, each checkpointed to `origin`, and is SIGKILLed in the middle of the
//! next one. The owner's terminal on B, signed in to the hub and to B with `herder login`,
//! forks the session there with `herder fork`: it reads the session from the hub and relays
//! it to B, which never reads the hub itself. The fork's worktree must be A's last checkpoint
//! exactly, and the session's history goes on there. A, started again on its old data dir,
//! keeps its session as it was.
//!
//! The hub and `herder fork` / `herder login` / `herder pair` are the herder binary. A host is this test
//! binary run again as a child ([`drill_host`]): `herder_daemon::serve`, the function `herder
//! daemon` runs, with a scripted agent ([`Agent`]) in place of a vendor CLI, so no provider is
//! ever called. Run the drill on its own with `cargo test -p herder --test disaster_drill`.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use herder_adapters::{
    Adapter, AdapterCommand, AdapterEvent, AdapterSession, Capabilities, StartFuture, StartRequest,
};
use herder_client_core::auth::{DeviceKey, client_config};
use herder_client_core::{LoginUri, OwnUri};
use herder_daemon::auth::authenticator::{Authenticator, Join};
use herder_daemon::hub::HubStore;
use herder_daemon::session::{AccountConfig, Accounts, Adapters};
use herder_protocol::{
    AccountId, ClientHello, ClientMessage, Command, CommandBody, CommandId, CommandResult, Cursor,
    ErrorInfo, Event, EventBody, HostId, Item, ItemBody, ItemId, PROTOCOL_VERSION, PermissionMode,
    ProjectId, Provider, ServerMessage, SessionId, SessionStatus,
};
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use rustls::pki_types::ServerName;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_util::sync::CancellationToken;

const TIMEOUT: Duration = Duration::from_secs(30);

/// Set in a child of this binary to the config of the host it runs as.
const HOST_ENV: &str = "HERDER_DRILL_HOST";

const PROJECT: &str = "github.com/org/app";

fn fake() -> Provider {
    Provider::Other("fake".into())
}

/// The scripted agent a drill host runs instead of a vendor CLI. Each line of a prompt is an
/// edit to the worktree, `path=content` or `-path` to delete; a last line `hang` leaves the
/// turn open until it is interrupted, as a CLI working when its host dies. Every start's seed
/// is appended to `seeds` as one JSON line of its message texts.
struct Agent {
    seeds: PathBuf,
}

impl Adapter for Agent {
    fn start(&self, request: StartRequest) -> StartFuture {
        let texts: Vec<_> = request
            .seed
            .iter()
            .filter_map(|item| match &item.body {
                ItemBody::UserMessage { text, .. } | ItemBody::AssistantMessage { text } => {
                    Some(text.clone())
                }
                _ => None,
            })
            .collect();
        let mut seeds = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.seeds)
            .unwrap();
        writeln!(seeds, "{}", serde_json::to_string(&texts).unwrap()).unwrap();
        let cwd = request.cwd;
        Box::pin(async move {
            let (commands, mut command_rx) = mpsc::unbounded_channel();
            let (events, event_rx) = mpsc::channel(64);
            tokio::spawn(async move {
                let mut hanging = None;
                while let Some(command) = command_rx.recv().await {
                    let AdapterCommand::SendPrompt { turn_id, text, .. } = command else {
                        if command == AdapterCommand::Shutdown {
                            break;
                        }
                        if command == AdapterCommand::Interrupt
                            && let Some(turn_id) = hanging.take()
                            && events
                                .send(AdapterEvent::TurnInterrupted { turn_id })
                                .await
                                .is_err()
                        {
                            return;
                        }
                        continue;
                    };
                    let mut hang = false;
                    for line in text.lines() {
                        if line == "hang" {
                            hang = true;
                        } else if let Some(path) = line.strip_prefix('-') {
                            std::fs::remove_file(cwd.join(path)).unwrap();
                        } else {
                            let (path, content) = line.split_once('=').unwrap();
                            let path = cwd.join(path);
                            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                            std::fs::write(path, format!("{content}\n")).unwrap();
                        }
                    }
                    let reply = Item {
                        agent_message: None,
                        follow_up: None,
                        parent_call_id: None,
                        reply_to: None,
                        id: ItemId::new(format!("reply-{turn_id}")),
                        turn_id: turn_id.clone(),
                        body: ItemBody::AssistantMessage {
                            text: format!("Edited: {}", text.replace('\n', "; ")),
                        },
                    };
                    let mut out = vec![
                        AdapterEvent::TurnStarted {
                            turn_id: turn_id.clone(),
                        },
                        AdapterEvent::ItemCompleted { item: reply },
                    ];
                    if hang {
                        hanging = Some(turn_id);
                    } else {
                        out.push(AdapterEvent::TurnCompleted {
                            turn_id,
                            usage: None,
                        });
                    }
                    for event in out {
                        if events.send(event).await.is_err() {
                            return;
                        }
                    }
                }
                let _ = events.send(AdapterEvent::Exited { error: None }).await;
            });
            Ok(AdapterSession {
                capabilities: Capabilities::default(),
                commands,
                events: event_rx,
            })
        })
    }
}

/// A drill host, when run as a child with [`HOST_ENV`] set; a no-op in a normal test run.
/// Its one account, `<host>-account`, is on the scripted agent; it runs until killed.
#[test]
fn drill_host() {
    let Ok(config_path) = std::env::var(HOST_ENV) else {
        return;
    };
    let config_path = PathBuf::from(config_path);
    let config = herder_daemon::Config::load(Some(&config_path)).unwrap();
    herder_daemon::logging::init(&config.log).unwrap();
    let dir = config_path.parent().unwrap();
    let host = dir.file_name().unwrap().to_str().unwrap();
    let mut adapters = Adapters::new();
    adapters.register(
        fake(),
        Arc::new(Agent {
            seeds: dir.join("seeds.jsonl"),
        }),
    );
    let accounts = Accounts::from([(
        AccountId::new(format!("{host}-account")),
        AccountConfig {
            provider: fake(),
            label: host.to_owned(),
            config_dir: Some(dir.join("account")),
            fallback: false,
            endpoint: None,
        },
    )]);
    tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(herder_daemon::serve(
            &config,
            adapters,
            Default::default(),
            accounts,
            None,
            CancellationToken::new(),
        ))
        .unwrap();
}

/// A process of the drill, SIGKILLed when dropped. Its stderr goes to `log`, printed when the
/// drill fails.
struct Process {
    child: Option<Child>,
    log: PathBuf,
}

impl Process {
    fn spawn(mut command: std::process::Command, log: PathBuf) -> Self {
        let stderr = std::fs::File::create(&log).unwrap();
        let child = command
            .env_remove("HERDER_CONFIG")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr)
            .spawn()
            .unwrap();
        Self {
            child: Some(child),
            log,
        }
    }

    /// The hub: `herder daemon` on `config`, whose `mode` is `hub`.
    fn hub(config: &Path) -> Self {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_herder"));
        command.args(["daemon", "--config"]).arg(config);
        Self::spawn(command, config.with_file_name("daemon.log"))
    }

    /// A host on `config` ([`drill_host`]).
    fn host(config: &Path) -> Self {
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args(["drill_host", "--exact", "--nocapture", "--test-threads=1"])
            .env(HOST_ENV, config);
        Self::spawn(command, config.with_file_name("daemon.log"))
    }

    /// Kills the process as a lost disk or power would: no shutdown, nothing flushed.
    fn sigkill(&mut self) {
        if let Some(mut child) = self.child.take() {
            let pid = Pid::from_raw(i32::try_from(child.id()).unwrap());
            kill(pid, Signal::SIGKILL).unwrap();
            child.wait().unwrap();
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.sigkill();
        if std::thread::panicking() {
            let log = std::fs::read_to_string(&self.log).unwrap_or_default();
            eprintln!("--- {} ---\n{log}", self.log.display());
        }
    }
}

/// A free port on localhost, so a host comes back on the same address after a restart. It is
/// below those a system gives to outgoing connections and to port 0 (from 32768 on Linux, 49152
/// on macOS), where another process could take it before the host listens.
fn free_port() -> u16 {
    static TAKEN: AtomicU64 = AtomicU64::new(0);
    // Processes that run the drill at once start apart.
    let first = u64::from(std::process::id()) * 16;
    (0..10_000)
        .map(|_| {
            let next = first + TAKEN.fetch_add(1, Ordering::Relaxed);
            u16::try_from(20_000 + next % 10_000).unwrap()
        })
        .find(|port| TcpListener::bind(("127.0.0.1", *port)).is_ok())
        .expect("a free port")
}

/// Admission by the turn limit only, whatever the CI host's cores and load.
const RESOURCES: &str = "[resources]\nmax_turns = 8\nmin_memory_available_mib = 0\nmax_memory_pressure = 100\nmax_load_percent = 10000\n";

/// Writes `<dir>/daemon.toml` for a daemon on `port` with its data dir in `dir`, plus `extra`.
fn write_config(dir: &Path, port: u16, extra: &str) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join("daemon.toml");
    std::fs::write(
        &path,
        format!(
            "listen = \"127.0.0.1:{port}\"\ndata_dir = {:?}\nprofile_dir = {:?}\n\n{extra}\n[projects]\ndir = {:?}\n",
            dir.join("data").to_str().unwrap(),
            dir.join("profile").to_str().unwrap(),
            dir.join("Projects").to_str().unwrap()
        ),
    )
    .unwrap();
    path
}

/// Waits until `path` exists.
async fn wait_for(path: &Path) {
    let deadline = Instant::now() + TIMEOUT;
    while !path.exists() {
        assert!(
            Instant::now() < deadline,
            "{} never appeared",
            path.display()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The herder binary run with `args` from the terminal whose profile is in `home`.
fn herder_command(home: &Path, args: &[&str]) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_herder"));
    command
        .args(args)
        .env_remove("HERDER_CONFIG")
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("config"));
    command
}

/// Runs the herder binary with `args` from the terminal whose profile is in `home`; returns
/// whether it succeeded and its stdout and stderr.
async fn herder(home: &Path, args: &[&str]) -> (bool, String) {
    let output = herder_command(home, args).output().await.unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.success(), text)
}

/// Opens the owner window of the daemon of `config` with `herder claim`.
async fn own(config: &Path) -> OwnUri {
    let home = config.parent().unwrap();
    let (ok, output) = herder(home, &["claim", "--config", config.to_str().unwrap()]).await;
    assert!(ok, "herder claim: {output}");
    output
        .lines()
        .find(|line| line.starts_with("herder://own?"))
        .unwrap_or_else(|| panic!("no owner link in {output}"))
        .parse()
        .unwrap()
}

/// Pairs the host named `host` to replicate to the hub of `config` with `herder pair
/// --host`: the `[hub]` table of its daemon.toml, as printed.
async fn pair_host(config: &Path, host: &str) -> String {
    let home = config.parent().unwrap();
    let args = ["pair", "--config", config.to_str().unwrap(), "--host", host];
    let (ok, output) = herder(home, &args).await;
    assert!(ok, "herder pair: {output}");
    let table: Vec<_> = output
        .lines()
        .map(str::trim)
        .filter(|line| *line == "[hub]" || line.contains(" = \""))
        .collect();
    assert_eq!(table.len(), 4, "{output}");
    table.join("\n")
}

/// Signs the terminal whose profile is in `home` in to a daemon with `herder login` and
/// `args`, approved by the owner's `app` with the code it shows.
async fn log_in(home: &Path, args: &[&str], app: &mut Client) {
    let mut child = herder_command(home, &[&["login"], args].concat())
        .stdout(Stdio::piped())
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
    app.approve_login(link.parse::<LoginUri>().unwrap().code)
        .await;
    while lines.next_line().await.unwrap().is_some() {}
    let status = tokio::time::timeout(TIMEOUT, child.wait()).await.unwrap();
    assert!(status.unwrap().success());
}

/// Runs git in `dir`, panicking on failure; returns trimmed stdout.
fn git(dir: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// A bare `origin.git` with one commit on `main`, cloned as `<host>/app` for each host.
fn clones(root: &Path, hosts: &[&Path]) {
    let origin = root.join("origin.git");
    let seed = root.join("seed");
    std::fs::create_dir_all(&seed).unwrap();
    git(root, &["init", "-q", "--bare", "-b", "main", "origin.git"]);
    git(&seed, &["init", "-q", "-b", "main"]);
    std::fs::write(seed.join("README"), "app\n").unwrap();
    git(&seed, &["add", "README"]);
    git(&seed, &["commit", "-q", "-m", "init"]);
    git(&seed, &["push", "-q", origin.to_str().unwrap(), "main"]);
    for host in hosts {
        std::fs::create_dir_all(host).unwrap();
        git(host, &["clone", "-q", origin.to_str().unwrap(), "app"]);
    }
}

/// The session's checkpoint refs on `origin`, oldest first.
fn checkpoints(origin: &Path, session_id: &SessionId) -> Vec<String> {
    let refs = git(
        origin,
        &[
            "for-each-ref",
            "--sort=refname",
            "--format=%(refname)",
            &format!("refs/herder/{session_id}/"),
        ],
    );
    refs.lines().map(str::to_owned).collect()
}

/// Every file of `tree` on `origin`, path to content.
fn tree_files(origin: &Path, tree: &str) -> BTreeMap<String, String> {
    git(origin, &["ls-tree", "-r", "--name-only", tree])
        .lines()
        .map(|path| {
            let content = git(origin, &["cat-file", "blob", &format!("{tree}:{path}")]);
            (path.to_owned(), content)
        })
        .collect()
}

/// Every file of a worktree a checkpoint would take, path to content.
fn worktree_files(worktree: &Path) -> BTreeMap<String, String> {
    git(
        worktree,
        &["ls-files", "--cached", "--others", "--exclude-standard"],
    )
    .lines()
    .filter(|path| worktree.join(path).exists())
    .map(|path| {
        let content = std::fs::read_to_string(worktree.join(path)).unwrap();
        (path.to_owned(), content.trim_end().to_owned())
    })
    .collect()
}

/// A paired device's connection to a daemon, holding the events of the session it follows.
struct Client {
    ws: WebSocketStream<TlsStream<TcpStream>>,
    events: Vec<Event>,
    /// The passkey of the person who claimed the daemon on this connection.
    passkey: Option<Authenticator>,
    /// The daemon certificate fingerprint pinned and the device's, which a passkey challenge
    /// is bound to before it is signed.
    binding: (String, String),
}

impl Client {
    /// Connects to `addr` as `device`, pinning `fingerprint`, and says hello; on the first
    /// connection, claims the daemon with the code `claim` as the new person `alice`.
    async fn connect(
        addr: &str,
        fingerprint: &str,
        device: &DeviceKey,
        claim: Option<String>,
    ) -> Self {
        let config = client_config(fingerprint, device).unwrap();
        let addr: SocketAddr = addr.parse().unwrap();
        let tcp = TcpStream::connect(addr).await.unwrap();
        let tls = TlsConnector::from(Arc::new(config))
            .connect(ServerName::try_from("localhost").unwrap(), tcp)
            .await
            .unwrap();
        let request = format!("wss://localhost:{}/", addr.port())
            .into_client_request()
            .unwrap();
        let (ws, _) = tokio_tungstenite::client_async(request, tls).await.unwrap();
        let mut client = Self {
            ws,
            events: Vec::new(),
            passkey: None,
            binding: (fingerprint.to_owned(), device.fingerprint()),
        };
        client
            .send(&ClientMessage::Hello(ClientHello {
                protocol_version: PROTOCOL_VERSION,
                client: "herder-drill".into(),
                resume: Vec::new(),
                pairing_code: None,
                sign_in: claim.is_some(),
                passkey: false,
                deflate: false,
            }))
            .await;
        if let Some(code) = claim {
            let ServerMessage::SignInChallenge { registration, .. } = client.recv().await else {
                panic!("expected a sign-in challenge");
            };
            let (passkey, sign_in) = Join::claim(code).sign_in("alice", &registration.unwrap());
            client.passkey = Some(passkey);
            client.send(&ClientMessage::SignIn(sign_in)).await;
        }
        let hello = client.recv().await;
        assert!(
            matches!(hello, ServerMessage::Hello(_)),
            "expected a hello, got {hello:?}"
        );
        client
    }

    async fn send(&mut self, message: &ClientMessage) {
        let text = serde_json::to_string(message).unwrap();
        self.ws.send(Message::text(text)).await.unwrap();
    }

    async fn recv(&mut self) -> ServerMessage {
        loop {
            let frame = tokio::time::timeout(TIMEOUT, self.ws.next())
                .await
                .expect("no message from the daemon")
                .expect("the daemon closed the connection")
                .unwrap();
            if let Message::Text(text) = frame {
                let message: ServerMessage = serde_json::from_str(&text).unwrap();
                if let ServerMessage::Event(event) = &message {
                    self.events.push(event.clone());
                }
                return message;
            }
        }
    }

    /// Sends `body` as a command and returns its result or why it was rejected. Command ids
    /// are unique across connections: a daemon answers a user's resent id with its first
    /// result.
    async fn command(&mut self, body: CommandBody) -> Result<CommandResult, ErrorInfo> {
        static COMMANDS: AtomicU64 = AtomicU64::new(0);
        let id = CommandId::new(format!("c{}", COMMANDS.fetch_add(1, Ordering::Relaxed)));
        self.send(&ClientMessage::Command(Command {
            id: id.clone(),
            body,
            trace: None,
        }))
        .await;
        loop {
            match self.recv().await {
                ServerMessage::CommandAccepted { command_id, result } if command_id == id => {
                    return Ok(result);
                }
                ServerMessage::CommandRejected { command_id, error } if command_id == id => {
                    return Err(error);
                }
                _ => {}
            }
        }
    }

    /// Approves the login of the terminal showing `code`, with a fresh assertion of the
    /// passkey this connection claimed the daemon with.
    async fn approve_login(&mut self, code: String) {
        let CommandResult::PasskeyChallenge { challenge, .. } =
            self.command(CommandBody::PasskeyChallenge).await.unwrap()
        else {
            panic!("expected a passkey challenge");
        };
        let (daemon, device) = &self.binding;
        let bound = herder_protocol::PasskeyChallenge {
            challenge: herder_protocol::bind_passkey_challenge(
                &challenge.challenge,
                daemon,
                device,
            ),
            ..challenge
        };
        let assertion = self.passkey.as_ref().unwrap().assert(&bound);
        let approve = CommandBody::ApproveLogin {
            code,
            assertion: Box::new(assertion),
            device: None,
        };
        let approved = self.command(approve).await.unwrap();
        assert!(
            matches!(approved, CommandResult::LoginApproved { .. }),
            "{approved:?}"
        );
    }

    async fn subscribe(&mut self, session_id: &SessionId) {
        self.send(&ClientMessage::Subscribe(Cursor {
            session_id: session_id.clone(),
            after_seq: 0,
        }))
        .await;
    }

    async fn prompt(&mut self, session_id: &SessionId, text: &str) -> Result<(), ErrorInfo> {
        self.command(CommandBody::SendPrompt {
            session_id: session_id.clone(),
            text: text.into(),
            images: Vec::new(),
            files: Vec::new(),
            reply_to: None,
        })
        .await
        .map(drop)
    }

    /// Reads until an event `done` accepts has arrived.
    async fn until(&mut self, done: impl Fn(&EventBody) -> bool) {
        while !self.events.iter().any(|event| done(&event.body)) {
            self.recv().await;
        }
    }

    /// Reads until the session is idle with `turns` turns completed.
    async fn until_idle_after(&mut self, turns: usize) {
        while !(self.status() == Some(SessionStatus::Idle) && self.completed() == turns) {
            self.recv().await;
        }
    }

    fn completed(&self) -> usize {
        self.events
            .iter()
            .filter(|event| matches!(event.body, EventBody::TurnCompleted { .. }))
            .count()
    }

    fn status(&self) -> Option<SessionStatus> {
        self.events.iter().rev().find_map(|event| match event.body {
            EventBody::SessionStatusChanged { status, .. } => Some(status),
            _ => None,
        })
    }
}

/// The turns A completes, each checkpointed, then the one it dies in.
const A_TURNS: [&str; 3] = [
    "src/main.rs=fn main() {}\nnotes.txt=first draft",
    "src/main.rs=fn main() { app::run() }\n-README",
    "src/lib.rs=pub fn run() {}\nnotes.txt=second draft",
];
const A_LAST: &str = "src/lib.rs=pub fn run() { half written\nhang";
const B_TURN: &str = "src/lib.rs=pub fn run() { println!(\"recovered\") }";

#[test]
fn the_drills_ports_are_its_own() {
    let ports = [free_port(), free_port(), free_port()];
    assert!(ports.iter().all(|port| *port < 32_768), "{ports:?}");
    assert!(ports[0] != ports[1] && ports[1] != ports[2], "{ports:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dead_hosts_session_is_forked_on_another_host_from_the_hub() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let (a_dir, b_dir) = (root.join("a"), root.join("b"));
    clones(root, &[&a_dir, &b_dir]);
    let origin = root.join("origin.git");

    // The hub, claimed by its owner's app, and a host pairing code on it for each host.
    let hub_config = write_config(&root.join("hub"), free_port(), "mode = \"hub\"\n");
    let _hub = Process::hub(&hub_config);
    wait_for(&root.join("hub/data/control.sock")).await;
    let device = DeviceKey::generate().unwrap();
    let hub_link = own(&hub_config).await;
    let mut hub_app = Client::connect(
        &hub_link.hosts[0],
        &hub_link.fingerprint,
        &device,
        Some(hub_link.code.clone()),
    )
    .await;
    let host_config = async |dir: &Path, port: u16| {
        let hub = pair_host(&hub_config, dir.file_name().unwrap().to_str().unwrap()).await;
        let app = dir.join("app");
        write_config(
            dir,
            port,
            &format!(
                "{RESOURCES}\n[[project]]\nremotes = [\"https://{PROJECT}\"]\npaths = [{:?}]\n\n{hub}\n",
                app.to_str().unwrap(),
            ),
        )
    };
    let a_config = host_config(&a_dir, free_port()).await;
    let b_config = host_config(&b_dir, free_port()).await;

    // Host A runs a session whose turns change code; each is checkpointed to origin.
    let mut a = Process::host(&a_config);
    wait_for(&a_dir.join("data/control.sock")).await;
    let a_link = own(&a_config).await;
    let mut client = Client::connect(
        &a_link.hosts[0],
        &a_link.fingerprint,
        &device,
        Some(a_link.code.clone()),
    )
    .await;
    let created = client
        .command(CommandBody::CreateSession {
            repo: None,
            project_id: Some(ProjectId::new(PROJECT)),
            branch: None,
            account_id: Some(AccountId::new("a-account")),
            provider: None,
            model: None,
            permission_mode: Some(PermissionMode::Ask),
            failover_pin: None,
            chat: false,
        })
        .await
        .unwrap();
    let CommandResult::SessionCreated { session_id } = created else {
        panic!("expected a session, got {created:?}");
    };
    client.subscribe(&session_id).await;
    for (turn, prompt) in A_TURNS.iter().enumerate() {
        client.prompt(&session_id, prompt).await.unwrap();
        client.until_idle_after(turn + 1).await;
        let deadline = Instant::now() + TIMEOUT;
        while checkpoints(&origin, &session_id).len() < turn + 1 {
            assert!(
                Instant::now() < deadline,
                "turn {} was never checkpointed to origin",
                turn + 1
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    let last_checkpoint = checkpoints(&origin, &session_id).pop().unwrap();
    let expected = tree_files(&origin, &last_checkpoint);
    assert_eq!(
        expected,
        BTreeMap::from(
            [
                ("notes.txt", "second draft"),
                ("src/lib.rs", "pub fn run() {}"),
                ("src/main.rs", "fn main() { app::run() }"),
            ]
            .map(|(path, content)| (path.to_owned(), content.to_owned()))
        )
    );

    // The next turn edits a file and is still running when A dies, before checkpointing.
    client.prompt(&session_id, A_LAST).await.unwrap();
    client
        .until(|body| {
            matches!(body, EventBody::ItemAdded { item }
                if matches!(&item.body, ItemBody::AssistantMessage { text } if text.contains("half written")))
        })
        .await;
    let a_events = client.events.len();
    drop(client);
    // What the hub holds is all B will know: wait until it has A's whole journal.
    let a_host = HostId::new(
        std::fs::read_to_string(a_dir.join("data/host-id"))
            .unwrap()
            .trim(),
    );
    let hub_db = root.join("hub/data/db/hub.db");
    let deadline = Instant::now() + TIMEOUT;
    while HubStore::open(&hub_db)
        .unwrap()
        .records(&a_host, &session_id, 0, usize::MAX)
        .unwrap()
        .len()
        < a_events
    {
        assert!(Instant::now() < deadline, "the hub never held A's journal");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // A's disk is gone with it: B must work from the hub and origin alone.
    let mut b = Process::host(&b_config);
    wait_for(&b_dir.join("data/control.sock")).await;
    a.sigkill();
    let a_disk = a_dir.join("data/worktrees");
    let lost = a_dir.join("lost-worktrees");
    std::fs::rename(&a_disk, &lost).unwrap();

    // The owner claims B, signs B's terminal in to the hub and to B, and forks the session
    // there from the hub.
    let b_link = own(&b_config).await;
    let mut client = Client::connect(
        &b_link.hosts[0],
        &b_link.fingerprint,
        &device,
        Some(b_link.code.clone()),
    )
    .await;
    let terminal = root.join("terminal");
    let hub_login = [
        hub_link.hosts[0].as_str(),
        "--fingerprint",
        &hub_link.fingerprint,
    ];
    log_in(&terminal, &hub_login, &mut hub_app).await;
    log_in(
        &terminal,
        &["--config", b_config.to_str().unwrap()],
        &mut client,
    )
    .await;
    let fork = [
        "fork",
        "--config",
        b_config.to_str().unwrap(),
        session_id.as_str(),
    ];
    let (ok, output) = herder(&terminal, &fork).await;
    assert!(ok, "herder fork: {output}");
    let forked = output
        .lines()
        .find_map(|line| line.strip_prefix("forked "))
        .and_then(|line| line.split(' ').next())
        .map(SessionId::new)
        .unwrap_or_else(|| panic!("no fork in {output}"));
    assert_ne!(forked, session_id);
    assert!(
        output.contains(&format!("from {session_id} of {a_host}")),
        "{output}"
    );
    assert!(output.contains("on account b-account"), "{output}");
    let b_worktree = output
        .lines()
        .find_map(|line| line.strip_prefix("worktree "))
        .and_then(|line| line.split(" on ").next())
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("no worktree in {output}"));
    assert!(b_worktree.starts_with(&b_dir), "{}", b_worktree.display());

    // The session's history goes on on B, the fork's agent seeded with the transcript from A:
    // the turn A died in runs again there, unprompted, and B's worktree is A's last checkpoint
    // with only that turn's edit made again.
    client.subscribe(&forked).await;
    client
        .until(|body| matches!(body, EventBody::AccountSwitched { .. }))
        .await;
    assert!(client.events.len() > a_events);
    let rerun_turn = loop {
        let rerun = client.events[a_events..].iter().find_map(|event| match &event.body {
            EventBody::ItemAdded { item }
                if matches!(&item.body, ItemBody::UserMessage { text, .. } if text == A_LAST) =>
            {
                Some(item.turn_id.clone())
            }
            _ => None,
        });
        if let Some(turn_id) = rerun {
            break turn_id;
        }
        client.recv().await;
    };
    client
        .until(|body| {
            matches!(body, EventBody::ItemAdded { item }
                if item.turn_id == rerun_turn && matches!(item.body, ItemBody::AssistantMessage { .. }))
        })
        .await;
    let mut rerun_files = expected.clone();
    rerun_files.insert("src/lib.rs".into(), "pub fn run() { half written".into());
    assert_eq!(worktree_files(&b_worktree), rerun_files);
    client
        .command(CommandBody::Interrupt {
            session_id: forked.clone(),
        })
        .await
        .unwrap();
    client
        .until(
            |body| matches!(body, EventBody::TurnInterrupted { turn_id } if *turn_id == rerun_turn),
        )
        .await;
    client.prompt(&forked, B_TURN).await.unwrap();
    client.until_idle_after(A_TURNS.len() + 1).await;
    assert_eq!(
        std::fs::read_to_string(b_worktree.join("src/lib.rs")).unwrap(),
        "pub fn run() { println!(\"recovered\") }\n"
    );
    let seeds = std::fs::read_to_string(b_dir.join("seeds.jsonl")).unwrap();
    let seeds: Vec<Vec<String>> = seeds
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(seeds.len(), 1, "{seeds:?}");
    let prompts: Vec<_> = seeds[0].iter().step_by(2).map(String::as_str).collect();
    assert_eq!(prompts, [A_TURNS[0], A_TURNS[1], A_TURNS[2], A_LAST]);
    // ... and B checkpoints the fork's turns to origin as A did.
    let b_turn = client
        .events
        .iter()
        .find_map(|event| match &event.body {
            EventBody::ItemAdded { item }
                if matches!(&item.body, ItemBody::UserMessage { text, .. } if text == B_TURN) =>
            {
                Some(item.turn_id.clone())
            }
            _ => None,
        })
        .unwrap();
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let checkpoint = checkpoints(&origin, &forked)
            .into_iter()
            .find(|checkpoint| checkpoint.ends_with(&format!("/{b_turn}")));
        if let Some(checkpoint) = checkpoint {
            assert_eq!(
                worktree_files(&b_worktree),
                tree_files(&origin, &checkpoint)
            );
            break;
        }
        assert!(Instant::now() < deadline, "B never checkpointed its turn");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    drop(client);

    // A comes back on its old data dir: its session is still its own and takes prompts.
    std::fs::rename(&lost, &a_disk).unwrap();
    let _a = Process::host(&a_config);
    let deadline = Instant::now() + TIMEOUT;
    let mut client = loop {
        if TcpStream::connect(&a_link.hosts[0]).await.is_ok() {
            break Client::connect(&a_link.hosts[0], &a_link.fingerprint, &device, None).await;
        }
        assert!(Instant::now() < deadline, "A never came back");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    client.subscribe(&session_id).await;
    client
        .prompt(&session_id, "src/lib.rs=fn from_a() {}")
        .await
        .unwrap();
    drop(client);
    b.sigkill();
}
