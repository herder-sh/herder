//! The personal agent runs (`docs/specs/personal-agent.md`, Decided in P39.6): a hub and two
//! daemons, each with a scripted fake provider, a clone of one project, its own WebSocket
//! server driving its agents' commands, and a link to the hub. The hub starts alice's agent on
//! one of them; the test drives the agent's tools as its CLI would, over MCP. Big work runs in
//! a visible session whose question and finished turn reach the agent as notes; small work
//! runs in a hidden helper the agent promotes; and when the agent's machine goes away, the
//! hub starts it on the other, carrying on from its ledger, memory and recent conversation. A
//! member's agent never gets a terminal. Bots reach each sender's agent, and what the hub
//! keeps for them survives its restart (P39.8, P39.10).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use herder_adapters::{
    Adapter, AdapterCommand, AdapterEvent, AdapterSession, Capabilities, StartFuture, StartRequest,
};
use herder_client_core::Client as HubClient;
use herder_daemon::Fanout;
use herder_daemon::auth::{Auth, PAIRING_TTL, authenticator};
use herder_daemon::bots::Bots;
use herder_daemon::bots::bridge::{Activity, Inbound, Message, Place, Post, Stopped};
use herder_daemon::bots::fake::{FakeBridge, Sent};
use herder_daemon::bots::runner::{self, Runner};
use herder_daemon::config::{Config, HubConfig, HubWorkConfig, Retention};
use herder_daemon::hub::{
    AgentClock, HubStore, LIVENESS_TIMEOUT, Link, LinkSetup, Server, WakeOnEvent,
};
use herder_daemon::login::Logins;
use herder_daemon::mcp;
use herder_daemon::resources::{Admission, ReadHost, Reading, ResourcesConfig};
use herder_daemon::session::hub_work::{HubWork, Platform};
use herder_daemon::session::{
    AccountConfig, Accounts, Adapters, EventSink, SessionManager, Setup, ulid_turn_ids,
};
use herder_daemon::terminal::Terminals;
use herder_daemon::worktree::Worktrees;
use herder_daemon::ws::{Host, Tls};
use herder_protocol::{
    AccountId, ApprovalDecision, ApprovalId, Bot, BotDefaults, BotId, BotKind, BotUser,
    CommandBody, CommandResult, Event, EventBody, HostId, HubWorkSettings, Item, ItemBody, ItemId,
    NoteRequest, PermissionMode, PersonId, Project, ProjectId, Provider, QuestionId, Role,
    SessionHead, SessionId, SessionStatus, TurnId, UserId,
};
use herder_protocol::{ErrorClass, TurnError};
use herder_store::Store;
use herder_tasktools::CallToolResult;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};
use tokio::sync::{Notify, broadcast, mpsc};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

const TIMEOUT: Duration = Duration::from_secs(30);

/// The pull request the scripted agent opens once its question is answered.
const PR: &str = "https://github.com/org/app/pull/7";

/// Whether the scripted agent spent its first account's limit on a prompt of `Limit.`.
static LIMITED: AtomicBool = AtomicBool::new(false);

/// A provider whose agent asks "A or B?" on a prompt of `Ask.`, then answers with the pull
/// request it opened; asks for approval on `Approve.`; works on a prompt of `Hang.`, or one
/// that starts `Hang:`, until stopped,
/// and on `Chatter.` too, after 600 lines of output; runs a tool call that never returns on
/// `Long tool.`, and one that takes a second on `Short tool.` and [`CROSSES`] on `Crosses.`,
/// hearing nothing meanwhile; ignores being stopped on `Stubborn.`, and exits then on
/// `Fragile.`; exits by itself after a second on `Crash.`; hits its account's limit after half a second on `Spent.`, whichever account; and
/// answers any other prompt `Done: <prompt>`.
struct Scripted;

/// A turn that ends by itself just after herder set it aside: the two cross.
const CROSSES: Duration = Duration::from_millis(10_300);

fn tool_call(turn_id: &TurnId, name: &str, input: Value) -> Item {
    Item {
        agent_message: None,
        follow_up: None,
        parent_call_id: None,
        reply_to: None,
        id: ItemId::new(format!("call-{turn_id}")),
        turn_id: turn_id.clone(),
        body: ItemBody::ToolCall {
            name: name.into(),
            input,
        },
    }
}

fn reply(turn_id: TurnId, text: String) -> Vec<AdapterEvent> {
    let item = Item {
        agent_message: None,
        follow_up: None,
        parent_call_id: None,
        reply_to: None,
        id: ItemId::new(format!("item-{turn_id}")),
        turn_id: turn_id.clone(),
        body: ItemBody::AssistantMessage { text },
    };
    vec![
        AdapterEvent::ItemCompleted { item },
        AdapterEvent::TurnCompleted {
            turn_id,
            usage: None,
        },
    ]
}

impl Adapter for Scripted {
    fn start(&self, _request: StartRequest) -> StartFuture {
        Box::pin(async move {
            let (commands, mut received) = mpsc::unbounded_channel();
            let (events, rx) = mpsc::channel(64);
            tokio::spawn(async move {
                let mut blocked = None;
                let (mut stubborn, mut fragile) = (false, false);
                while let Some(command) = received.recv().await {
                    let mut out = Vec::new();
                    match command {
                        AdapterCommand::SendPrompt { turn_id, text, .. } => {
                            out.push(AdapterEvent::TurnStarted {
                                turn_id: turn_id.clone(),
                            });
                            if text == "Ask." {
                                out.push(AdapterEvent::QuestionAsked {
                                    question_id: QuestionId::new(format!("q-{turn_id}")),
                                    turn_id: turn_id.clone(),
                                    text: "A or B?".into(),
                                    choices: vec!["A".into(), "B".into()],
                                    multi_select: false,
                                });
                                blocked = Some(turn_id);
                            } else if text == "Approve." {
                                let command = json!({ "command": "gh pr checks 7" });
                                let item = tool_call(&turn_id, "Bash", command);
                                out.push(AdapterEvent::ApprovalRequested {
                                    approval_id: ApprovalId::new(format!("a-{turn_id}")),
                                    turn_id: turn_id.clone(),
                                    tool_call_id: item.id.clone(),
                                    summary: "gh pr checks 7".into(),
                                });
                                out.insert(1, AdapterEvent::ItemCompleted { item });
                                blocked = Some(turn_id);
                            } else if ["Long tool.", "Stubborn.", "Fragile."].contains(&&*text) {
                                let input = json!({ "query": "padding" });
                                let item = tool_call(&turn_id, "WebSearch", input);
                                out.push(AdapterEvent::ItemCompleted { item });
                                stubborn = text == "Stubborn.";
                                fragile = text == "Fragile.";
                                blocked = Some(turn_id);
                            } else if text == "Short tool." || text == "Crosses." {
                                for event in std::mem::take(&mut out) {
                                    let _ = events.send(event).await;
                                }
                                tokio::time::sleep(match text == "Crosses." {
                                    true => CROSSES,
                                    false => Duration::from_secs(1),
                                })
                                .await;
                                out.extend(reply(turn_id, format!("Done: {text}")));
                            } else if text == "Crash." {
                                for event in std::mem::take(&mut out) {
                                    let _ = events.send(event).await;
                                }
                                tokio::time::sleep(Duration::from_secs(1)).await;
                                let error = TurnError {
                                    class: ErrorClass::Transient,
                                    message: "the CLI exited".into(),
                                };
                                let failed = AdapterEvent::TurnFailed { turn_id, error };
                                let _ = events.send(failed).await;
                                tokio::time::sleep(Duration::from_millis(300)).await;
                                break;
                            } else if text == "Hang." || text.starts_with("Hang:") {
                                blocked = Some(turn_id);
                            } else if text == "Chatter." {
                                for n in 0..600 {
                                    let item = Item {
                                        agent_message: None,
                                        follow_up: None,
                                        parent_call_id: None,
                                        reply_to: None,
                                        id: ItemId::new(format!("line-{n}-{turn_id}")),
                                        turn_id: turn_id.clone(),
                                        body: ItemBody::AssistantMessage {
                                            text: format!("Line {n}."),
                                        },
                                    };
                                    out.push(AdapterEvent::ItemCompleted { item });
                                }
                                blocked = Some(turn_id);
                            } else if text == "Spent." {
                                for event in std::mem::take(&mut out) {
                                    let _ = events.send(event).await;
                                }
                                tokio::time::sleep(Duration::from_millis(500)).await;
                                out.push(AdapterEvent::UsageReported {
                                    windows: vec![herder_protocol::UsageWindow {
                                        window: "five_hour".into(),
                                        used_percent: 100.0,
                                        resets_at: Some(
                                            herder_protocol::Timestamp::now()
                                                + Duration::from_secs(3600),
                                        ),
                                    }],
                                });
                                out.push(AdapterEvent::TurnFailed {
                                    turn_id,
                                    error: TurnError {
                                        class: ErrorClass::LimitReached,
                                        message: "You've hit your limit".into(),
                                    },
                                });
                            } else if text == "Limit." {
                                // The first account's limit is spent; the next one works on.
                                if LIMITED.swap(true, Ordering::SeqCst) {
                                    blocked = Some(turn_id);
                                } else {
                                    out.push(AdapterEvent::TurnFailed {
                                        turn_id,
                                        error: TurnError {
                                            class: ErrorClass::LimitReached,
                                            message: "You've hit your limit".into(),
                                        },
                                    });
                                }
                            } else if ["No task came", "Pick this task", "the task", "The task"]
                                .iter()
                                .any(|marker| text.contains(marker))
                            {
                                // Notes about tasks and messages need nothing said.
                                out.extend(reply(turn_id, "(quiet)".into()));
                            } else {
                                let text: String = text.chars().take(200).collect();
                                out.extend(reply(turn_id, format!("Done: {text}")));
                            }
                        }
                        AdapterCommand::AnswerQuestion { answer, .. } => {
                            if let Some(turn_id) = blocked.take() {
                                let answer = serde_json::to_string(&answer).unwrap();
                                let text = format!("Answered {answer}. Opened {PR}");
                                out.extend(reply(turn_id, text));
                            }
                        }
                        AdapterCommand::AnswerApproval { .. } => {
                            if let Some(turn_id) = blocked.take() {
                                out.extend(reply(turn_id, "Approved.".into()));
                            }
                        }
                        AdapterCommand::Interrupt if stubborn => {}
                        AdapterCommand::Interrupt if fragile => {
                            // As the vendor adapters do for a CLI that exits in a turn.
                            if let Some(turn_id) = blocked.take() {
                                let error = TurnError {
                                    class: ErrorClass::Transient,
                                    message: "the CLI exited".into(),
                                };
                                let failed = AdapterEvent::TurnFailed { turn_id, error };
                                let _ = events.send(failed).await;
                            }
                            break;
                        }
                        AdapterCommand::Interrupt => {
                            if let Some(turn_id) = blocked.take() {
                                out.push(AdapterEvent::TurnInterrupted { turn_id });
                            }
                        }
                        AdapterCommand::Shutdown => break,
                        _ => {}
                    }
                    for event in out {
                        let _ = events.send(event).await;
                    }
                }
                let _ = events.send(AdapterEvent::Exited { error: None }).await;
            });
            Ok(AdapterSession {
                capabilities: Capabilities {
                    native_model_switch: true,
                    native_permission_mode_switch: true,
                    reports_usage: false,
                    native_resume: false,
                },
                commands,
                events: rx,
            })
        })
    }
}

fn scripted() -> Provider {
    Provider::Other("scripted".into())
}

fn project() -> ProjectId {
    ProjectId::new("github.com/org/app")
}

fn git(dir: &Path, args: &[&str]) {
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
}

/// A hub on its own runtime, so stopping it drops every task at once, as a killed process
/// would.
struct Runtime(Option<tokio::runtime::Runtime>);

impl Runtime {
    fn new() -> Self {
        Self(Some(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .unwrap(),
        ))
    }

    async fn run<T: Send + 'static>(&self, task: impl Future<Output = T> + Send + 'static) -> T {
        self.0.as_ref().unwrap().spawn(task).await.unwrap()
    }

    async fn kill(mut self) {
        let runtime = self.0.take().unwrap();
        tokio::task::spawn_blocking(move || runtime.shutdown_timeout(TIMEOUT))
            .await
            .unwrap();
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

struct Hub {
    runtime: Runtime,
    dir: PathBuf,
    addr: std::net::SocketAddr,
    fingerprint: String,
    auth: Arc<Auth>,
    client: HubClient,
    /// The clock of the hub's task loop.
    clock: AgentClock,
}

impl Hub {
    /// A hub on `dir`, with alice its owner and `members` its members, that moves an agent
    /// whose machine is gone for two seconds.
    async fn start(dir: &Path, members: &[&str]) -> Self {
        Self::start_on(dir, 0, members).await
    }

    /// [`Hub::start`], listening on `port` (0 for any).
    async fn start_on(dir: &Path, port: u16, members: &[&str]) -> Self {
        let runtime = Runtime::new();
        let data = dir.to_owned();
        let (addr, fingerprint, auth, clock) = runtime
            .run(async move {
                std::fs::create_dir_all(data.join("tls")).unwrap();
                let tls = Tls::load_or_create(&data.join("tls"), "hub").unwrap();
                let auth = Arc::new(Auth::open(&data).unwrap());
                let store = HubStore::open(data.join("hub.db")).unwrap();
                let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
                    .await
                    .unwrap();
                let addr = listener.local_addr().unwrap();
                let fingerprint = tls.fingerprint().to_owned();
                let host = Host {
                    id: HostId::new("hub"),
                    name: "hub".into(),
                };
                let server = Server::new(
                    tls,
                    Arc::clone(&auth),
                    store,
                    host,
                    LIVENESS_TIMEOUT,
                    Retention::default(),
                    None,
                );
                server.personal_agent_grace(Duration::from_secs(2));
                let clock = server.agent_clock();
                tokio::spawn(server.run(vec![listener], CancellationToken::new()));
                (addr, fingerprint, auth, clock)
            })
            .await;
        if auth.owner().is_none() {
            authenticator::enroll_known(&auth, "alice", Role::Owner, "fp-alice-phone");
            for member in members {
                authenticator::enroll_known(&auth, member, Role::Member, &format!("fp-{member}"));
            }
        }
        let client = HubClient::open(
            dir.join(format!("client-{}", ulid::Ulid::generate()))
                .display()
                .to_string(),
            "test".into(),
        )
        .unwrap();
        authenticator::sign_in(
            &auth,
            &client,
            vec![addr.to_string()],
            &fingerprint,
            "alice",
        )
        .await
        .unwrap();
        Self {
            runtime,
            dir: dir.to_owned(),
            addr,
            fingerprint,
            auth,
            client,
            clock,
        }
    }

    /// Stops this hub, as a killed process, and starts it again where it was.
    async fn restart(self) -> Self {
        let Self {
            runtime, dir, addr, ..
        } = self;
        runtime.kill().await;
        Self::start_on(&dir, addr.port(), &[]).await
    }

    /// Where a host replicates to, pairing as the host-only device `host`.
    fn host_config(&self, host: &str) -> HubConfig {
        HubConfig::new(
            self.addr.to_string(),
            self.fingerprint.clone(),
            Some(self.auth.mint_host(host, PAIRING_TTL).unwrap().code),
        )
    }

    /// The person `name` is on the hub.
    fn person(&self, name: &str) -> PersonId {
        self.auth
            .people()
            .into_iter()
            .find(|person| person.name == name)
            .map(|person| person.person_id)
            .unwrap_or_else(|| panic!("{name} is not on the hub"))
    }

    /// Turns the Personal agent integration on or off.
    async fn agents(&self, enabled: bool) {
        let command = CommandBody::SetPersonalAgentEnabled { enabled };
        let result = self.client.send(HostId::new("hub"), command).await.unwrap();
        assert!(
            matches!(&result, CommandResult::PersonalAgent { agent } if agent.enabled == enabled),
            "{result:?}"
        );
    }

    /// Turns the Scheduled jobs integration on.
    async fn jobs(&self) {
        let command = CommandBody::SetScheduledJobs { enabled: true };
        let result = self.client.send(HostId::new("hub"), command).await.unwrap();
        assert!(
            matches!(result, CommandResult::ScheduledJobs { .. }),
            "{result:?}"
        );
    }

    /// alice's agent once `done` holds of it.
    async fn agent_until(
        &self,
        done: impl Fn(&herder_protocol::PersonalAgent) -> bool,
    ) -> herder_protocol::PersonalAgent {
        let deadline = tokio::time::Instant::now() + TIMEOUT;
        loop {
            let agent = self.agent().await;
            if done(&agent) {
                return agent;
            }
            assert!(tokio::time::Instant::now() < deadline, "{agent:?}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// alice's agent as the hub tells her of it.
    async fn agent(&self) -> herder_protocol::PersonalAgent {
        let result = self
            .client
            .send(HostId::new("hub"), CommandBody::GetPersonalAgent)
            .await
            .unwrap();
        let CommandResult::PersonalAgent { agent } = result else {
            panic!("expected the personal agent, got {result:?}");
        };
        agent
    }

    /// The ids of alice's tasks the hub marked stalled.
    async fn stalled(&self) -> Vec<String> {
        self.ledger()
            .await
            .into_iter()
            .filter(|entry| entry.stalled)
            .map(|entry| entry.entry_id.as_str().to_owned())
            .collect()
    }

    /// Waits until the machine `host` is connected to this hub.
    async fn online(&self, host: &str) {
        let deadline = tokio::time::Instant::now() + TIMEOUT;
        loop {
            let online = self.client.machines().iter().any(|machine| {
                machine
                    .hosts
                    .iter()
                    .any(|fleet| fleet.host_id.as_str() == host && fleet.online)
            });
            if online {
                return;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "{host} never connected"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// The ledger of alice's agent.
    async fn ledger(&self) -> Vec<herder_protocol::LedgerEntry> {
        let result = self
            .client
            .send(HostId::new("hub"), CommandBody::ListLedger)
            .await
            .unwrap();
        let CommandResult::Ledger { entries } = result else {
            panic!("expected the ledger, got {result:?}");
        };
        entries
    }
}

/// A daemon whose owner is alice and whose members are `members`, as `herder daemon` puts
/// one together: the scripted provider, a clone of the project, the task tools over MCP, hub
/// work, its link to the hub, and its WebSocket server, which runs its agents' commands.
struct Daemon {
    sessions: SessionManager,
    data_dir: PathBuf,
    shutdown: CancellationToken,
}

impl Daemon {
    /// A daemon marked 24/7, with the project.
    async fn start(dir: &Path, host: &str, members: &[&str], hub: HubConfig) -> Self {
        Self::start_with(dir, host, members, hub, true, true).await
    }

    /// A daemon marked 24/7 or not, with the project or without.
    async fn start_with(
        dir: &Path,
        host: &str,
        members: &[&str],
        hub: HubConfig,
        always_on: bool,
        with_project: bool,
    ) -> Self {
        let repo = dir.join("app");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "--quiet", "--initial-branch=main"]);
        std::fs::write(repo.join("README.md"), "app\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "--quiet", "-m", "init"]);
        let auth = Arc::new(Auth::open(dir).unwrap());
        authenticator::enroll_known(&auth, "alice", Role::Owner, &format!("fp-alice-{host}"));
        for member in members {
            let fingerprint = format!("fp-{member}-{host}");
            authenticator::enroll_known(&auth, member, Role::Member, &fingerprint);
        }
        let mut adapters = Adapters::new();
        adapters.register(scripted(), Arc::new(Scripted));
        let mut accounts = Accounts::new();
        accounts.insert(
            AccountId::new("main"),
            AccountConfig {
                provider: scripted(),
                label: "Main".into(),
                config_dir: None,
                fallback: false,
                endpoint: None,
            },
        );
        // Where a spent limit fails over to.
        accounts.insert(
            AccountId::new("spare"),
            AccountConfig {
                provider: scripted(),
                label: "Spare".into(),
                config_dir: None,
                fallback: false,
                endpoint: None,
            },
        );
        let changed = Arc::new(Notify::new());
        let fanout = Arc::new(Fanout::default());
        let sink = Arc::new(WakeOnEvent {
            next: Arc::clone(&fanout) as Arc<dyn EventSink>,
            notify: Arc::clone(&changed),
        });
        let setup = Setup {
            store: Store::open(dir.join("herder.db")).unwrap(),
            adapters,
            accounts,
            sink,
            turn_ids: ulid_turn_ids(),
            worktrees: Worktrees::new(dir.join("worktrees")),
            attachments: dir.join("attachments"),
            chats: dir.join("chats"),
        };
        let shutdown = CancellationToken::new();
        let sessions = SessionManager::open(setup, shutdown.clone()).await.unwrap();
        let projects = [Project {
            project_id: project(),
            name: "app".into(),
            paths: vec![repo.to_str().unwrap().to_owned()],
            remote: None,
            default_permission_mode: None,
            default_account: None,
            setup_command: None,
            icon: None,
            icon_uploaded: false,
            icon_background: None,
            private_artifacts: false,
        }];
        let projects = if with_project { &projects[..] } else { &[] };
        sessions.set_projects(projects).await;
        let data_dir = dir.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        sessions
            .serve_mcp(mcp::Config {
                data_dir: data_dir.clone(),
                herder: PathBuf::from("/opt/herder"),
            })
            .unwrap();
        let platform = Platform {
            os: "linux".into(),
            arch: "x86_64".into(),
            xcode: false,
        };
        sessions
            .run_hub_work(Arc::new(HubWork::on(
                Arc::clone(&auth),
                dir.join("daemon.toml"),
                HubWorkConfig {
                    always_on,
                    ..HubWorkConfig::default()
                },
                platform,
            )))
            .unwrap();
        let me = Host {
            id: HostId::new(host),
            name: host.to_owned(),
        };
        let link = Link::start(
            LinkSetup {
                config_file: dir.join("daemon.toml"),
                host: me.clone(),
                sessions: sessions.clone(),
                changed,
                data_dir: dir.to_owned(),
                own_vpn: None,
                shutdown: shutdown.clone(),
                secrets: Arc::default(),
                local: None,
            },
            Some(hub),
        )
        .unwrap();
        std::fs::create_dir_all(dir.join("tls")).unwrap();
        let tls = Tls::load_or_create(&dir.join("tls"), host).unwrap();
        let terminals = Terminals::new(Arc::clone(&fanout), PathBuf::from("/bin/sh"));
        let server = herder_daemon::ws::Server::new(
            tls,
            auth,
            fanout,
            sessions.clone(),
            terminals,
            Logins::default(),
            me,
        );
        server.link_hub(Arc::new(link)).unwrap();
        sessions.serve_control(server.control()).unwrap();
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        tokio::spawn(server.run(vec![listener], shutdown.clone()));
        Self {
            sessions,
            data_dir,
            shutdown,
        }
    }

    /// Marks this machine 24/7 or not, as its owner `by` does on its page.
    async fn mark(&self, by: &PersonId, always_on: bool) {
        let settings = HubWorkSettings {
            always_on,
            ..HubWorkSettings::from(HubWorkConfig::default())
        };
        let command = CommandBody::SetHubWork { settings };
        self.sessions
            .handle(UserId::new(by.as_str()), command)
            .await
            .unwrap();
    }

    async fn heads(&self) -> Vec<SessionHead> {
        self.sessions.sessions().await.unwrap()
    }

    async fn head(&self, session_id: &SessionId) -> SessionHead {
        self.heads()
            .await
            .into_iter()
            .find(|head| head.session_id == *session_id)
            .expect("no such session")
    }

    async fn journal(&self, session_id: &SessionId) -> Vec<Event> {
        self.sessions.read_since(session_id, 0, 1000).await.unwrap()
    }

    /// The first event of `session_id`'s journal that `matching` takes, once there is one.
    async fn until<T>(&self, session_id: &SessionId, matching: impl Fn(&Event) -> Option<T>) -> T {
        let deadline = tokio::time::Instant::now() + TIMEOUT;
        loop {
            if let Some(found) = self.journal(session_id).await.iter().find_map(&matching) {
                return found;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting on a session's journal"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// `person`'s agent here, once it runs and its first turn ended, so its CLI holds an MCP
    /// token.
    async fn agent(&self, person: &PersonId) -> SessionId {
        let deadline = tokio::time::Instant::now() + TIMEOUT;
        let agent = loop {
            let found = self.heads().await.into_iter().find(|head| {
                head.personal_agent.as_ref() == Some(person)
                    && head.status != SessionStatus::Archived
            });
            if let Some(head) = found {
                break head.session_id;
            }
            assert!(tokio::time::Instant::now() < deadline, "no agent started");
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        self.until(&agent, |event| {
            matches!(event.body, EventBody::TurnCompleted { .. }).then_some(())
        })
        .await;
        agent
    }

    /// A session of the project that `by` created here, not prompted yet.
    async fn create(&self, by: &PersonId) -> SessionId {
        let create = CommandBody::CreateSession {
            repo: None,
            project_id: Some(project()),
            branch: None,
            account_id: None,
            provider: Some(scripted()),
            model: None,
            permission_mode: Some(PermissionMode::AutoEdit),
            failover_pin: None,
            chat: false,
        };
        let CommandResult::SessionCreated { session_id } = self
            .sessions
            .handle(UserId::new(by.as_str()), create)
            .await
            .unwrap()
        else {
            panic!("expected a created session");
        };
        session_id
    }

    /// Sends `text` to `session_id` as `by`.
    async fn prompt(&self, by: &PersonId, session_id: &SessionId, text: &str) {
        let prompt = CommandBody::SendPrompt {
            session_id: session_id.clone(),
            text: text.into(),
            images: Vec::new(),
            files: Vec::new(),
            reply_to: None,
        };
        self.sessions
            .handle(UserId::new(by.as_str()), prompt)
            .await
            .unwrap();
    }

    /// An MCP client for `session`'s CLI, through the shim.
    fn connect(&self, session: &SessionId) -> Client {
        let (input, shim_input) = tokio::io::duplex(1 << 16);
        let (shim_output, output) = tokio::io::duplex(1 << 16);
        let (dir, session) = (self.data_dir.clone(), session.clone());
        let shim =
            tokio::spawn(async move { mcp::shim(&dir, &session, shim_input, shim_output).await });
        Client {
            input,
            output: BufReader::new(output),
            _shim: shim,
            next_id: 0,
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

struct Client {
    input: DuplexStream,
    output: BufReader<DuplexStream>,
    _shim: JoinHandle<anyhow::Result<()>>,
    next_id: u64,
}

impl Client {
    async fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        let request = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let mut line = request.to_string();
        line.push('\n');
        self.input.write_all(line.as_bytes()).await.unwrap();
        let mut line = String::new();
        tokio::time::timeout(3 * TIMEOUT, self.output.read_line(&mut line))
            .await
            .expect("no answer in time")
            .unwrap();
        let response: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(response["id"], id, "{response}");
        response
    }

    async fn call(&mut self, name: &str, arguments: Value) -> CallToolResult {
        let params = json!({ "name": name, "arguments": arguments });
        let response = self.request("tools/call", params).await;
        serde_json::from_value(response["result"].clone())
            .unwrap_or_else(|err| panic!("{err}: {response}"))
    }

    /// A successful call's `structuredContent`.
    async fn ok(&mut self, name: &str, arguments: Value) -> Value {
        let result = self.call(name, arguments).await;
        assert!(!result.is_error, "{name}: {result:?}");
        result.structured_content.unwrap()
    }

    /// A failed call's error.
    async fn fails(&mut self, name: &str, arguments: Value) -> Value {
        let result = self.call(name, arguments).await;
        assert!(result.is_error, "{name}: {result:?}");
        serde_json::from_str(&result.content[0].text).unwrap()
    }
}

/// The text of a prompt `event` is, from a person or as an agent's message.
fn prompt(event: &Event) -> Option<String> {
    match &event.body {
        EventBody::ItemAdded { item } => match &item.body {
            ItemBody::UserMessage { text, .. } => Some(text.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// A note from herder about `session` in an agent's journal, containing `text`.
fn note(event: &Event, session: &SessionId, text: &str) -> Option<String> {
    let EventBody::ItemAdded { item } = &event.body else {
        return None;
    };
    let message = item.agent_message.as_ref()?;
    let ItemBody::UserMessage { text: note, .. } = &item.body else {
        return None;
    };
    (message.sender_session_id == *session && note.contains(text)).then(|| note.clone())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_agent_runs_big_and_small_work_and_moves_to_another_machine() {
    let tmp = tempfile::tempdir().unwrap();
    let hub = Hub::start(&tmp.path().join("hub"), &[]).await;
    let alice = hub.person("alice");
    let mut daemons = vec![
        (
            "linux",
            Daemon::start(
                &tmp.path().join("linux"),
                "linux",
                &[],
                hub.host_config("linux"),
            )
            .await,
        ),
        (
            "mac",
            Daemon::start(&tmp.path().join("mac"), "mac", &[], hub.host_config("mac")).await,
        ),
    ];
    hub.agents(true).await;
    hub.jobs().await;

    // The hub starts alice's agent on one machine, and says where.
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    let placed = loop {
        if let Some(session) = hub.agent().await.session {
            break session;
        }
        assert!(tokio::time::Instant::now() < deadline, "no agent placed");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let at = daemons
        .iter()
        .position(|(host, _)| *host == placed.host_id.as_str())
        .unwrap();
    let daemon = &daemons[at].1;
    let agent = daemon.agent(&alice).await;
    assert_eq!(agent, placed.session_id);
    let head = daemon.head(&agent).await;
    assert!(head.chat);
    let mode = daemon
        .until(&agent, |event| match &event.body {
            EventBody::SessionCreated {
                permission_mode, ..
            } => Some(*permission_mode),
            _ => None,
        })
        .await;
    assert_eq!(mode, PermissionMode::ReadOnly, "it never edits code");
    let first = daemon.until(&agent, prompt).await;
    assert!(first.contains("You are Collie"), "{first}");

    // Its CLI is told it is a personal agent, and gets the agent's tools.
    let mut tools = daemon.connect(&agent);
    let init = tools
        .request("initialize", json!({ "protocolVersion": "2025-06-18" }))
        .await;
    let instructions = init["result"]["instructions"].as_str().unwrap();
    assert!(instructions.contains("personal agent"), "{instructions}");
    assert!(
        instructions.contains("Your name is Collie."),
        "{instructions}"
    );
    let list = tools.request("tools/list", json!({})).await;
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    for tool in [
        "ledger",
        "memory",
        "search_history",
        "start_session",
        "promote",
    ] {
        assert!(names.contains(&tool), "{names:?}");
    }
    assert!(
        !names.contains(&"remember"),
        "a bot's tools are not the agent's"
    );

    // It learns something about alice.
    let memory = tools
        .ok(
            "memory",
            json!({ "action": "remember", "text": "Prefers small PRs" }),
        )
        .await;
    assert_eq!(memory["facts"][0]["text"], "Prefers small PRs");

    // A question it asked itself is kept as one of its own session's: every session numbers
    // its questions from `question-1`.
    let waiting = json!({
        "goal": "Pick a name",
        "status": "blocked",
        "blocked_on": { "kind": "question", "question_id": "question-1" },
    });
    let kept = tools
        .ok("ledger", json!({ "action": "put", "entry": waiting }))
        .await;
    assert_eq!(
        kept["entries"][0]["blocked_on"]["session_id"],
        agent.as_str()
    );
    tools
        .ok(
            "ledger",
            json!({ "action": "delete", "entry_id": kept["entry_id"] }),
        )
        .await;

    // Big work: a visible session of alice's, which the agent watches through its ledger.
    let started = tools
        .ok(
            "start_session",
            json!({ "project_id": project(), "goal": "Dark mode", "prompt": "Ask." }),
        )
        .await;
    let big = SessionId::new(started["session_id"].as_str().unwrap());
    assert_eq!(started["host_id"], placed.host_id.as_str());
    let head = daemon.head(&big).await;
    assert_eq!(head.parent, None, "it is visible, of its own");
    assert_eq!(head.personal_agent, None);
    let ledger = hub.ledger().await;
    assert_eq!(ledger[0].spec.goal, "Dark mode");
    assert_eq!(ledger[0].spec.sessions[0].session_id, big);

    // Its question reaches the agent, which answers it.
    let question = daemon
        .until(&big, |event| match &event.body {
            EventBody::QuestionAsked { question_id, .. } => Some(question_id.clone()),
            _ => None,
        })
        .await;
    let asked = daemon
        .until(&agent, |event| note(event, &big, "A or B?"))
        .await;
    assert!(asked.contains(question.as_str()), "{asked}");
    let answer = json!({
        "command": {
            "type": "answer_question",
            "session_id": big,
            "question_id": question,
            "answer": { "type": "choice", "index": 1 },
        }
    });
    tools.ok("command", answer).await;

    // Its finished turn reaches the agent with the pull request it opened.
    let finished = daemon
        .until(&agent, |event| note(event, &big, "finished a turn"))
        .await;
    assert!(finished.contains(PR), "{finished}");

    // alice writes to the session herself: the agent hears of it.
    let direct = CommandBody::SendPrompt {
        session_id: big.clone(),
        text: "Make it blue too.".into(),
        images: Vec::new(),
        files: Vec::new(),
        reply_to: None,
    };
    daemon
        .sessions
        .handle(UserId::new(alice.as_str()), direct)
        .await
        .unwrap();
    let wrote = daemon
        .until(&agent, |event| note(event, &big, "Your person wrote to"))
        .await;
    assert!(wrote.contains("Make it blue too."), "{wrote}");

    // Small work: a hidden helper of the agent's, on the project, which it promotes.
    let spawned = tools
        .ok(
            "spawn",
            json!({ "task": "Fix the typo", "prompt": "Fix the typo.", "project_id": project() }),
        )
        .await;
    let helper = SessionId::new(spawned["child"].as_str().unwrap());
    let head = daemon.head(&helper).await;
    assert_eq!(
        head.parent.as_ref(),
        Some(&agent),
        "a helper is the agent's child"
    );
    assert!(!head.chat, "a helper works on its project");
    daemon
        .until(&helper, |event| {
            matches!(event.body, EventBody::TurnCompleted { .. }).then_some(())
        })
        .await;
    daemon
        .until(&agent, |event| note(event, &helper, "Your helper"))
        .await;
    let promoted = tools.ok("promote", json!({ "child": helper })).await;
    assert_eq!(promoted["session_id"], helper.as_str());
    assert_eq!(daemon.head(&helper).await.parent, None, "promoted");
    daemon
        .until(&helper, |event| {
            matches!(event.body, EventBody::SessionPromoted { .. }).then_some(())
        })
        .await;
    let ledger = hub.ledger().await;
    assert!(
        ledger.iter().any(|entry| entry.spec.goal == "Fix the typo"
            && entry.spec.sessions[0].session_id == helper),
        "{ledger:?}"
    );

    // Its past conversation is searchable.
    let found = tools
        .ok("search_history", json!({ "query": "collie start" }))
        .await;
    let who: Vec<&str> = found["matches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|found| found["who"].as_str().unwrap())
        .collect();
    assert_eq!(who, ["you", "person"], "newest first: {found}");

    // A scheduled job it creates reports its runs to it.
    let created = tools
        .ok(
            "schedule",
            json!({
                "action": "create",
                "name": "Nightly",
                "prompt": "Tidy.",
                "cron": "0 3 * * *",
                "timezone": "UTC",
                "project_id": project(),
            }),
        )
        .await;
    let job = created["schedule"]["schedule_id"]
        .as_str()
        .unwrap()
        .to_owned();
    tools
        .ok("schedule", json!({ "action": "run", "schedule_id": job }))
        .await;
    let report = daemon
        .until(&agent, |event| {
            prompt(event).filter(|text| text.contains("scheduled job \"Nightly\""))
        })
        .await;
    assert!(report.contains("finished"), "{report}");

    // The agent's machine goes away: the hub starts it on the other, carrying on.
    drop(tools);
    let (gone, _) = daemons.remove(at);
    let other = &daemons[0].1;
    let moved = other.agent(&alice).await;
    let seed = other.until(&moved, prompt).await;
    assert!(seed.contains("carry on here"), "{seed}");
    assert!(seed.contains("[active] Dark mode"), "{seed}");
    assert!(seed.contains("Fix the typo"), "{seed}");
    assert!(seed.contains("Prefers small PRs"), "{seed}");
    assert!(seed.contains("Your recent conversation"), "{seed}");
    assert!(seed.contains("you: Done:"), "{seed}");
    let now = hub.agent().await;
    assert_eq!(
        now.session
            .map(|session| session.host_id.as_str().to_owned()),
        Some(daemons[0].0.to_owned()),
        "moved off {gone}"
    );
}

/// The sessions `overview` lists for the machine `host`, once it lists `session` there.
async fn listed_on(tools: &mut Client, host: &str, session: &SessionId) -> Vec<Value> {
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    loop {
        let overview = tools.ok("overview", json!({})).await;
        let sessions: Vec<Value> = overview["machines"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|machine| machine["host_id"] == host)
            .flat_map(|machine| machine["sessions"].as_array().unwrap().clone())
            .collect();
        if sessions
            .iter()
            .any(|listed| listed["session_id"] == session.as_str())
        {
            return sessions;
        }
        assert!(tokio::time::Instant::now() < deadline, "{overview}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_agent_acts_on_sessions_on_the_other_machine() {
    let tmp = tempfile::tempdir().unwrap();
    let hub = Hub::start(&tmp.path().join("hub"), &[]).await;
    let alice = hub.person("alice");
    let daemons = [
        (
            "linux",
            Daemon::start(
                &tmp.path().join("linux"),
                "linux",
                &[],
                hub.host_config("linux"),
            )
            .await,
        ),
        (
            "mac",
            Daemon::start(&tmp.path().join("mac"), "mac", &[], hub.host_config("mac")).await,
        ),
    ];
    hub.agents(true).await;
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    let placed = loop {
        if let Some(session) = hub.agent().await.session {
            break session;
        }
        assert!(tokio::time::Instant::now() < deadline, "no agent placed");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let (here, there) = if placed.host_id.as_str() == daemons[0].0 {
        (&daemons[0].1, &daemons[1])
    } else {
        (&daemons[1].1, &daemons[0])
    };
    let (there_host, there) = (there.0, &there.1);
    let agent = here.agent(&alice).await;
    let mut tools = here.connect(&agent);

    // A session of alice's on the other machine, which the agent watches through its ledger.
    let watched = there.create(&alice).await;
    let entry = json!({
        "goal": "Dark mode",
        "session": { "session_id": watched, "host_id": there_host },
        "status": "active",
    });
    tools
        .ok("ledger", json!({ "action": "put", "entry": entry }))
        .await;
    there.prompt(&alice, &watched, "Ask.").await;

    // Its question reaches the agent, which answers it there through the hub.
    let question = there
        .until(&watched, |event| match &event.body {
            EventBody::QuestionAsked { question_id, .. } => Some(question_id.clone()),
            _ => None,
        })
        .await;
    let asked = here
        .until(&agent, |event| note(event, &watched, "A or B?"))
        .await;
    assert!(asked.contains(question.as_str()), "{asked}");
    let answer = json!({
        "command": {
            "type": "answer_question",
            "session_id": watched,
            "question_id": question,
            "answer": { "type": "choice", "index": 1 },
        }
    });
    tools.ok("command", answer).await;
    let answered_by = there
        .until(&watched, |event| match &event.body {
            EventBody::QuestionAnswered { .. } => Some(event.by.clone()),
            _ => None,
        })
        .await;
    assert_eq!(
        answered_by,
        Some(UserId::new(alice.as_str())),
        "answered as alice"
    );
    let finished = there
        .until(&watched, |event| match &event.body {
            EventBody::ItemAdded { item } => match &item.body {
                ItemBody::AssistantMessage { text } if text.starts_with("Answered") => {
                    Some(text.clone())
                }
                _ => None,
            },
            _ => None,
        })
        .await;
    assert!(finished.contains(PR), "{finished}");

    // A child another session runs there gets orders from its parent only.
    let parent = there.create(&alice).await;
    there.prompt(&alice, &parent, "Plan.").await;
    there
        .until(&parent, |event| {
            matches!(event.body, EventBody::TurnCompleted { .. }).then_some(())
        })
        .await;
    let spawned = there
        .connect(&parent)
        .ok("spawn", json!({ "task": "Fix A", "prompt": "Do A." }))
        .await;
    let child = SessionId::new(spawned["child"].as_str().unwrap());
    let listed = listed_on(&mut tools, there_host, &child).await;
    let summary = listed
        .iter()
        .find(|listed| listed["session_id"] == child.as_str())
        .unwrap();
    assert_eq!(summary["parent"], parent.as_str(), "{summary}");
    let refused = tools
        .fails(
            "send_session",
            json!({ "session_id": child, "text": "Stop.", "message_id": "stop-1" }),
        )
        .await;
    assert_eq!(refused["code"], "not_allowed", "{refused}");
    assert!(
        refused["message"]
            .as_str()
            .unwrap()
            .contains(parent.as_str()),
        "names the parent: {refused}"
    );
    assert!(
        !there
            .journal(&child)
            .await
            .iter()
            .any(|event| { prompt(event).is_some_and(|text| text == "Stop.") }),
        "the child never got it"
    );
    tools
        .ok(
            "send_session",
            json!({ "session_id": parent, "text": "Stop A.", "message_id": "stop-2" }),
        )
        .await;
    there
        .until(&parent, |event| {
            prompt(event).filter(|text| text == "Stop A.")
        })
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_members_agent_never_gets_a_terminal() {
    let tmp = tempfile::tempdir().unwrap();
    let hub = Hub::start(&tmp.path().join("hub"), &["bob"]).await;
    let bob = hub.person("bob");
    let daemon = Daemon::start(
        &tmp.path().join("linux"),
        "linux",
        &["bob"],
        hub.host_config("linux"),
    )
    .await;
    hub.agents(true).await;
    let agent = daemon.agent(&bob).await;
    let mut tools = daemon.connect(&agent);
    let refused = tools
        .fails(
            "command",
            json!({
                "command": { "type": "open_terminal", "session_id": agent, "cols": 80, "rows": 24 }
            }),
        )
        .await;
    assert_eq!(refused["code"], "not_allowed", "{refused}");
    assert!(
        refused["message"].as_str().unwrap().contains("terminal"),
        "{refused}"
    );
}

/// A host that cannot be read, so only its turn limit holds turns back.
struct Unread;

impl ReadHost for Unread {
    fn read(&self) -> anyhow::Result<Reading> {
        anyhow::bail!("not read")
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_to_the_agent_waits_for_no_turn_slot() {
    let tmp = tempfile::tempdir().unwrap();
    let hub = Hub::start(&tmp.path().join("hub"), &[]).await;
    let alice = hub.person("alice");
    let config = hub.host_config("linux");
    let daemon = Daemon::start(&tmp.path().join("linux"), "linux", &[], config).await;
    let limits = ResourcesConfig {
        max_turns: Some(1),
        ..ResourcesConfig::default()
    };
    let admission = Arc::new(Admission::new(limits.budget(4), Box::new(Unread)));
    daemon.sessions.admit_turns(Arc::clone(&admission)).unwrap();
    hub.agents(true).await;
    let agent = daemon.agent(&alice).await;

    // Another session has the machine's only slot, a second one waits for it, and an update
    // holds every new turn back.
    let (busy, waits) = (daemon.create(&alice).await, daemon.create(&alice).await);
    daemon.prompt(&alice, &busy, "Hang.").await;
    daemon
        .until(&busy, |event| {
            matches!(event.body, EventBody::TurnStarted { .. }).then_some(())
        })
        .await;
    daemon.prompt(&alice, &waits, "Build it.").await;
    let _hold = admission.hold();

    daemon.prompt(&alice, &agent, "How is it going?").await;
    daemon
        .until(&agent, |event| match &event.body {
            EventBody::ItemAdded { item } => (item.body
                == ItemBody::AssistantMessage {
                    text: "Done: How is it going?".into(),
                })
            .then_some(()),
            _ => None,
        })
        .await;
    assert_eq!(
        daemon.head(&waits).await.status,
        SessionStatus::WaitingForCapacity,
        "any other session waits as before"
    );
}

/// A bot on a daemon, driven over the fake bridge: what it sends is on `bridge`.
struct ChatBot {
    bridge: Arc<FakeBridge>,
    inbound: mpsc::Sender<Inbound>,
    /// Kept so the runner runs: with a hub it reads no session events.
    _events: broadcast::Sender<Event>,
}

impl ChatBot {
    /// Runs `bot` on `daemon`, the host `host`, as `herder daemon` runs it once connected.
    fn start(daemon: &Daemon, host: &str, dir: &Path, bot: Bot) -> Self {
        let config = dir.join(format!("{}.toml", bot.bot_id));
        std::fs::write(&config, "").unwrap();
        let bots = Bots::new(&Config::load_file(&config).unwrap());
        let bridge = Arc::new(FakeBridge::new(HashMap::new()));
        let runner = Runner::new(
            bot.clone(),
            Arc::clone(&bridge) as _,
            runner::Host {
                host_id: HostId::new(host),
                sessions: daemon.sessions.clone(),
                names: Arc::new(|_| None),
            },
            bots.bindings(&bot.bot_id),
        );
        let (inbound, received) = mpsc::channel(16);
        let (events, _) = broadcast::channel(16);
        tokio::spawn(runner.run(received, events.subscribe(), daemon.shutdown.clone()));
        Self {
            bridge,
            inbound,
            _events: events,
        }
    }

    /// `user` writes `text` as the first message of the thread `thread` of `channel`: a
    /// mention, or a direct message when `direct`.
    async fn say(&self, channel: &str, thread: &str, user: &str, direct: bool, text: &str) {
        self.write(channel, thread, thread, user, direct, text)
            .await;
    }

    /// `user` writes `text` as the message `id` of the thread `thread` of `channel`.
    async fn write(
        &self,
        channel: &str,
        thread: &str,
        id: &str,
        user: &str,
        direct: bool,
        text: &str,
    ) {
        let message = Message {
            place: place(channel, thread),
            message_id: id.into(),
            user_id: user.into(),
            direct,
            mentioned: !direct,
            text: text.into(),
            files: Vec::new(),
        };
        self.inbound.send(Inbound::Message(message)).await.unwrap();
    }

    /// Waits until the bot posted `text` in `channel`'s `thread`.
    async fn posted(&self, channel: &str, thread: &str, text: &str) {
        let at = place(channel, thread);
        self.bridge
            .until(|sent| {
                sent.iter().any(|sent| {
                    matches!(sent, Sent::Post { place, post: Post::Text(posted), .. }
                        if *place == at && posted.contains(text))
                })
            })
            .await;
    }

    /// Waits until the bot shows `channel`'s `thread` working on a personal agent's turn, with
    /// a Stop; the message's id.
    async fn working(&self, channel: &str, thread: &str) -> String {
        let at = place(channel, thread);
        let find = |sent: &[Sent]| {
            sent.iter().find_map(|sent| match sent {
                Sent::Post {
                    place,
                    id,
                    post: Post::AgentWorking { .. },
                } if *place == at => Some(id.clone()),
                _ => None,
            })
        };
        find(&self.bridge.until(|sent| find(sent).is_some()).await).unwrap()
    }

    /// Waits until the bot deleted its message `id`.
    async fn deleted(&self, id: &str) {
        self.bridge
            .until(|sent| {
                sent.iter()
                    .any(|sent| matches!(sent, Sent::Delete { id: deleted, .. } if deleted == id))
            })
            .await;
    }

    /// Waits until the bot told `user` only, in `channel`'s `thread`, something with `text`.
    async fn noted(&self, channel: &str, thread: &str, user: &str, text: &str) {
        let at = place(channel, thread);
        self.bridge
            .until(|sent| {
                sent.iter().any(|sent| {
                    matches!(sent, Sent::Ephemeral { place, user_id, text: noted }
                        if *place == at && user_id == user && noted.contains(text))
                })
            })
            .await;
    }
}

fn place(channel: &str, thread: &str) -> Place {
    Place {
        channel_id: channel.into(),
        thread_id: thread.into(),
    }
}

/// Someone a bot takes messages from everywhere, linked to `person` on the hub.
fn sender(id: &str, name: &str, person: Option<&PersonId>) -> BotUser {
    BotUser {
        external_user_id: id.into(),
        display_name: name.into(),
        dm: true,
        channels: true,
        approve: true,
        notify: true,
        owner: false,
        user_id: person.map(|person| UserId::new(person.as_str())),
    }
}

fn bot(id: &str, kind: BotKind, allow: Vec<BotUser>) -> Bot {
    Bot {
        bot_id: BotId::new(id),
        kind,
        name: id.into(),
        token: "BOT_TOKEN".parse().unwrap(),
        app_token: None,
        allow,
        defaults: BotDefaults::default(),
        channel_bindings: Vec::new(),
        instructions: None,
    }
}

/// The prompt `text` in an agent's journal, as its person wrote it: by them, not as an agent's
/// message.
fn from_person(event: &Event, text: &str) -> Option<Option<UserId>> {
    let EventBody::ItemAdded { item } = &event.body else {
        return None;
    };
    match &item.body {
        ItemBody::UserMessage { text: prompt, .. }
            if prompt == text && item.agent_message.is_none() =>
        {
            Some(event.by.clone())
        }
        _ => None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn bots_talk_to_each_senders_personal_agent_on_another_machine() {
    let tmp = tempfile::tempdir().unwrap();
    let hub = Hub::start(&tmp.path().join("hub"), &["bob"]).await;
    let (alice, bob) = (hub.person("alice"), hub.person("bob"));
    let mac = Daemon::start(
        &tmp.path().join("mac"),
        "mac",
        &["bob"],
        hub.host_config("mac"),
    )
    .await;
    let linux = Daemon::start_with(
        &tmp.path().join("linux"),
        "linux",
        &["bob"],
        hub.host_config("linux"),
        false,
        true,
    )
    .await;
    // The agents run on the mac, the one marked 24/7; the bots on the linux machine.
    hub.agents(true).await;
    let alices = mac.agent(&alice).await;
    let bobs = mac.agent(&bob).await;
    let slack = ChatBot::start(
        &linux,
        "linux",
        tmp.path(),
        bot(
            "slack",
            BotKind::Slack,
            vec![
                sender("U1", "Ada", Some(&alice)),
                sender("U2", "Bo", Some(&bob)),
                sender("U3", "Cy", None),
            ],
        ),
    );
    let telegram = ChatBot::start(
        &linux,
        "linux",
        tmp.path(),
        bot(
            "telegram",
            BotKind::Telegram,
            vec![sender("7", "Ada", Some(&alice))],
        ),
    );

    // alice and bob each start a thread in one Slack channel: each reaches their own agent,
    // as a message from them, and each agent answers in its thread.
    slack.say("C1", "1.1", "U1", false, "Fix the padding").await;
    slack
        .say("C1", "1.2", "U2", false, "Ship the colours")
        .await;
    slack
        .posted("C1", "1.1", "For Ada: Done: Fix the padding")
        .await;
    slack
        .posted("C1", "1.2", "For Bo: Done: Ship the colours")
        .await;
    let by = mac
        .until(&alices, |event| from_person(event, "Fix the padding"))
        .await;
    assert_eq!(
        by,
        Some(UserId::new(alice.as_str())),
        "the same conversation as in the app"
    );
    let by = mac
        .until(&bobs, |event| from_person(event, "Ship the colours"))
        .await;
    assert_eq!(by, Some(UserId::new(bob.as_str())));
    let journal = mac.journal(&alices).await;
    assert!(
        !journal
            .iter()
            .any(|event| from_person(event, "Ship the colours").is_some()),
        "bob's message never reaches alice's agent"
    );
    // No session per thread: the bots' machine starts none.
    assert!(linux.heads().await.is_empty(), "{:?}", linux.heads().await);

    // A Telegram message reaches the same agent; a direct message's answer names nobody.
    telegram.say("42", "9", "7", true, "What runs now?").await;
    telegram.posted("42", "9", "Done: What runs now?").await;
    mac.until(&alices, |event| from_person(event, "What runs now?"))
        .await;

    // Someone linked to no person on the hub reaches no agent, and is told so.
    slack.say("C1", "1.3", "U3", false, "Hello?").await;
    slack
        .bridge
        .until(|sent| {
            sent.iter().any(|sent| {
                matches!(sent, Sent::Ephemeral { user_id, text, .. }
                    if user_id == "U3" && text.contains("You reach no personal agent"))
            })
        })
        .await;

    // Work alice starts from a thread reports there, even after she wrote in another.
    slack.say("C1", "2.1", "U1", false, "Ask.").await;
    let question = mac
        .until(&alices, |event| match &event.body {
            EventBody::QuestionAsked { question_id, .. } => Some(question_id.clone()),
            _ => None,
        })
        .await;
    slack.say("C1", "3.1", "U1", false, "Status?").await;
    slack.working("C1", "3.1").await;
    // Let the hub read the agent's running turn before the agent starts work in it.
    tokio::time::sleep(Duration::from_secs(1)).await;
    let mut tools = mac.connect(&alices);
    let started = tools
        .ok(
            "start_session",
            json!({ "project_id": project(), "goal": "Dark mode", "prompt": "Build it." }),
        )
        .await;
    let big = SessionId::new(started["session_id"].as_str().unwrap());
    mac.until(&big, |event| {
        matches!(event.body, EventBody::TurnCompleted { .. }).then_some(())
    })
    .await;
    let answer = CommandBody::AnswerQuestion {
        session_id: alices.clone(),
        question_id: question,
        answer: herder_protocol::Answer::Choice { index: 0 },
        images: Vec::new(),
        files: Vec::new(),
    };
    mac.sessions
        .handle(UserId::new(alice.as_str()), answer)
        .await
        .unwrap();
    slack.posted("C1", "2.1", "For Ada: Answered").await;
    slack.posted("C1", "3.1", "For Ada: Done: Status?").await;
    slack
        .posted("C1", "2.1", "For Ada: Done: [herder] Session")
        .await;
    let in_other = slack.bridge.sent().iter().any(|sent| {
        matches!(sent, Sent::Post { place, post: Post::Text(text), .. }
            if place.thread_id == "3.1" && text.contains("[herder]"))
    });
    assert!(!in_other, "the work's report goes to its own thread");

    // With the personal agent off, the bot says why no agent answers.
    hub.agents(false).await;
    slack.say("C1", "4.1", "U1", false, "Anyone there?").await;
    slack
        .posted("C1", "4.1", "the personal agent is off on this hub")
        .await;
}

/// The question `session` asks after `after` events of its journal.
async fn question_after(daemon: &Daemon, session: &SessionId, after: usize) -> QuestionId {
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    loop {
        let journal = daemon.journal(session).await;
        let asked = journal
            .iter()
            .skip(after)
            .find_map(|event| match &event.body {
                EventBody::QuestionAsked { question_id, .. } => Some(question_id.clone()),
                _ => None,
            });
        if let Some(question) = asked {
            return question;
        }
        assert!(tokio::time::Instant::now() < deadline, "no question asked");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// alice answers `question` of `session` on `daemon` with its choice `index`.
async fn choose(
    daemon: &Daemon,
    alice: &PersonId,
    session: &SessionId,
    question: QuestionId,
    index: u32,
) {
    let answer = CommandBody::AnswerQuestion {
        session_id: session.clone(),
        question_id: question,
        answer: herder_protocol::Answer::Choice { index },
        images: Vec::new(),
        files: Vec::new(),
    };
    daemon
        .sessions
        .handle(UserId::new(alice.as_str()), answer)
        .await
        .unwrap();
}

/// alice writes `text` to `session` on `daemon`, as in the app.
async fn write(daemon: &Daemon, alice: &PersonId, session: &SessionId, text: &str) {
    let prompt = CommandBody::SendPrompt {
        session_id: session.clone(),
        text: text.into(),
        images: Vec::new(),
        files: Vec::new(),
        reply_to: None,
    };
    daemon
        .sessions
        .handle(UserId::new(alice.as_str()), prompt)
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn notes_and_bot_threads_survive_restarts_and_prompts_match_by_id() {
    let tmp = tempfile::tempdir().unwrap();
    let hub = Hub::start(&tmp.path().join("hub"), &[]).await;
    let alice = hub.person("alice");
    let mac = Daemon::start(&tmp.path().join("mac"), "mac", &[], hub.host_config("mac")).await;
    let linux = Daemon::start_with(
        &tmp.path().join("linux"),
        "linux",
        &[],
        hub.host_config("linux"),
        false,
        true,
    )
    .await;
    // The agent runs on the mac, the one marked 24/7; the bot on the linux machine.
    hub.agents(true).await;
    let agent = mac.agent(&alice).await;
    let slack = ChatBot::start(
        &linux,
        "linux",
        tmp.path(),
        bot(
            "slack",
            BotKind::Slack,
            vec![sender("U1", "Ada", Some(&alice))],
        ),
    );

    // alice types in the app what she also writes in a thread, while the agent is busy: the
    // thread's prompt is answered there, matched by id, and the app's is not.
    let before = mac.journal(&agent).await.len();
    write(&mac, &alice, &agent, "Ask.").await;
    let busy = question_after(&mac, &agent, before).await;
    write(&mac, &alice, &agent, "Ask.").await;
    slack.say("C1", "1.1", "U1", false, "Ask.").await;
    slack.working("C1", "1.1").await;
    let before = mac.journal(&agent).await.len();
    choose(&mac, &alice, &agent, busy, 0).await;
    let from_app = question_after(&mac, &agent, before).await;
    let before = mac.journal(&agent).await.len();
    choose(&mac, &alice, &agent, from_app, 0).await;
    let from_thread = question_after(&mac, &agent, before).await;
    choose(&mac, &alice, &agent, from_thread, 1).await;
    slack
        .posted("C1", "1.1", r#"Answered {"type":"choice","index":1}"#)
        .await;
    let answered_app = slack.bridge.sent().iter().any(|sent| {
        matches!(sent, Sent::Post { post: Post::Text(text), .. } if text.contains(r#""index":0"#))
    });
    assert!(
        !answered_app,
        "the app's prompt is not answered in the thread"
    );

    // Work alice starts from a thread is put in the ledger; then she writes in another.
    let before = mac.journal(&agent).await.len();
    slack.say("C1", "2.1", "U1", false, "Ask.").await;
    let question = question_after(&mac, &agent, before).await;
    // Let the hub read the agent's running turn before the agent starts work in it.
    tokio::time::sleep(Duration::from_secs(1)).await;
    let mut tools = mac.connect(&agent);
    let started = tools
        .ok(
            "start_session",
            json!({ "project_id": project(), "goal": "Dark mode", "prompt": "Build it." }),
        )
        .await;
    drop(tools);
    let big = SessionId::new(started["session_id"].as_str().unwrap());
    mac.until(&big, |event| {
        matches!(event.body, EventBody::TurnCompleted { .. }).then_some(())
    })
    .await;
    choose(&mac, &alice, &agent, question, 0).await;
    slack.posted("C1", "2.1", "For Ada: Answered").await;
    slack.say("C1", "3.1", "U1", false, "Status?").await;
    slack.posted("C1", "3.1", "For Ada: Done: Status?").await;

    // The hub restarts; the work's report still goes to the thread it was started from.
    let hub = hub.restart().await;
    write(&mac, &alice, &big, "Make it blue too.").await;
    slack
        .posted("C1", "2.1", "For Ada: Done: [herder] Your person wrote to")
        .await;
    let in_other = slack.bridge.sent().iter().any(|sent| {
        matches!(sent, Sent::Post { place, post: Post::Text(text), .. }
            if place.thread_id == "3.1" && text.contains("[herder]"))
    });
    assert!(!in_other, "the work's report goes to its own thread");

    // Work on the linux machine, in alice's ledger.
    let created = linux
        .sessions
        .handle(
            UserId::new(alice.as_str()),
            CommandBody::CreateSession {
                repo: None,
                project_id: Some(project()),
                chat: false,
                branch: None,
                account_id: None,
                provider: None,
                model: None,
                permission_mode: None,
                failover_pin: None,
            },
        )
        .await
        .unwrap();
    let CommandResult::SessionCreated { session_id: work } = created else {
        panic!("no session: {created:?}");
    };
    write(&linux, &alice, &work, "Start.").await;
    linux
        .until(&work, |event| {
            matches!(event.body, EventBody::TurnCompleted { .. }).then_some(())
        })
        .await;
    let entry = CommandBody::PutLedgerEntry {
        entry_id: None,
        entry: herder_protocol::LedgerEntrySpec {
            goal: "Linux work".into(),
            sessions: vec![herder_protocol::LedgerSession {
                session_id: work.clone(),
                host_id: HostId::new("linux"),
            }],
            status: herder_protocol::LedgerStatus::Active,
            decisions: Vec::new(),
            prs: Vec::new(),
            open_questions: Vec::new(),
            from: Vec::new(),
            refs: Vec::new(),
            evidence: Vec::new(),
            blocked_on: None,
            kind: herder_protocol::LedgerKind::Work,
            answer: None,
            tasks: true,
            checks: true,
            criteria: Vec::new(),
            area: None,
        },
    };
    hub.client.send(HostId::new("hub"), entry).await.unwrap();

    // The agent's machine goes away and no other may run it: a note raised meanwhile waits,
    // and reaches the agent once it is placed again.
    drop(mac);
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    while hub.agent().await.waiting.is_none() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the agent never moved"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    write(&linux, &alice, &work, "Later.").await;
    linux
        .until(&work, |event| {
            prompt(event).filter(|text| text == "Later.").map(|_| ())
        })
        .await;
    // Let the hub read the finished turn while no agent runs.
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    loop {
        let done = linux
            .journal(&work)
            .await
            .iter()
            .filter(|event| matches!(event.body, EventBody::TurnCompleted { .. }))
            .count();
        if done == 2 {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the work never finished"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    linux.mark(&alice, true).await;
    let moved = linux.agent(&alice).await;
    // The first turn may have a note too, if the hub read its end only after the ledger entry.
    let finished = "finished a turn. Its final message: Done: Later.";
    linux
        .until(&moved, |event| note(event, &work, finished))
        .await;
}

/// The agent's answer to the question `question` in its journal, and who gave it.
fn answer_to(
    event: &Event,
    question: &QuestionId,
) -> Option<(herder_protocol::Answer, Option<UserId>)> {
    match &event.body {
        EventBody::QuestionAnswered {
            question_id,
            answer,
            ..
        } if question_id == question => Some((answer.clone(), event.by.clone())),
        _ => None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_answers_the_agents_question_and_stops_its_turn() {
    let tmp = tempfile::tempdir().unwrap();
    let hub = Hub::start(&tmp.path().join("hub"), &[]).await;
    let alice = hub.person("alice");
    let mac = Daemon::start(&tmp.path().join("mac"), "mac", &[], hub.host_config("mac")).await;
    let linux = Daemon::start_with(
        &tmp.path().join("linux"),
        "linux",
        &[],
        hub.host_config("linux"),
        false,
        true,
    )
    .await;
    // The agent runs on the mac, the one marked 24/7; the bots on the linux machine.
    hub.agents(true).await;
    let alices = mac.agent(&alice).await;
    let slack = ChatBot::start(
        &linux,
        "linux",
        tmp.path(),
        bot(
            "slack",
            BotKind::Slack,
            vec![sender("U1", "Ada", Some(&alice))],
        ),
    );
    let telegram = ChatBot::start(
        &linux,
        "linux",
        tmp.path(),
        bot(
            "telegram",
            BotKind::Telegram,
            vec![sender("7", "Ada", Some(&alice))],
        ),
    );

    // The agent's question shows in the thread its turn answers in, with its choices; the
    // thread stops showing the agent working while it waits for alice.
    slack.say("C1", "1.1", "U1", false, "Ask.").await;
    let working = slack.working("C1", "1.1").await;
    slack
        .posted("C1", "1.1", "For Ada: A or B?\n\n• A\n• B")
        .await;
    slack.posted("C1", "1.1", "Reply here to answer.").await;
    slack.deleted(&working).await;
    let question = mac
        .until(&alices, |event| match &event.body {
            EventBody::QuestionAsked { question_id, .. } => Some(question_id.clone()),
            _ => None,
        })
        .await;

    // A message in another thread meanwhile is no answer: it waits as a prompt.
    slack.say("C1", "2.1", "U1", false, "Status?").await;
    slack.working("C1", "2.1").await;

    // alice's reply in the question's thread answers it, as her; the turn goes on and answers
    // there, then the other thread's prompt runs.
    slack
        .write("C1", "1.1", "1.2", "U1", false, "B, the blue one")
        .await;
    let (answer, by) = mac
        .until(&alices, |event| answer_to(event, &question))
        .await;
    assert_eq!(
        answer,
        herder_protocol::Answer::Text {
            text: "B, the blue one".into()
        }
    );
    assert_eq!(by, Some(UserId::new(alice.as_str())));
    slack
        .posted(
            "C1",
            "1.1",
            "For Ada: Answered {\"type\":\"text\",\"text\":\"B, the blue one\"}",
        )
        .await;
    slack.posted("C1", "2.1", "For Ada: Done: Status?").await;
    let journal = mac.journal(&alices).await;
    assert!(
        !journal
            .iter()
            .any(|event| from_person(event, "B, the blue one").is_some()),
        "an answer is not a prompt"
    );

    // Telegram's Stop button, on the message that shows the agent working, stops its turn.
    telegram.say("42", "9", "7", true, "Hang.").await;
    let working = telegram.working("42", "9").await;
    mac.until(&alices, |event| from_person(event, "Hang."))
        .await;
    let stop = herder_daemon::bots::bridge::Press {
        place: place("42", "9"),
        user_id: "7".into(),
        direct: true,
        action: herder_daemon::bots::bridge::Action::StopAgent,
    };
    telegram
        .inbound
        .send(Inbound::Press(stop.clone()))
        .await
        .unwrap();
    telegram.posted("42", "9", "Stopped.").await;
    telegram.deleted(&working).await;
    mac.until(&alices, |event| {
        matches!(event.body, EventBody::TurnInterrupted { .. }).then_some(())
    })
    .await;

    // With nothing running, Stop says so to the presser only.
    telegram.inbound.send(Inbound::Press(stop)).await.unwrap();
    telegram
        .noted("42", "9", "7", "not working on anything")
        .await;

    // Slack's own Stop, on a chat that shows the agent working itself, does the same.
    slack.bridge.agent();
    slack.say("C2", "5.1", "U1", false, "Hang.").await;
    slack
        .bridge
        .until(|sent| {
            sent.iter().any(|sent| {
                matches!(sent, Sent::Activity { place: at, activity: Activity::Working, .. }
                    if *at == place("C2", "5.1"))
            })
        })
        .await;
    let stopped = Stopped {
        place: place("C2", "5.1"),
        user_id: "U1".into(),
        direct: false,
    };
    slack.inbound.send(Inbound::Stopped(stopped)).await.unwrap();
    slack.posted("C2", "5.1", "For Ada: Stopped.").await;
    slack
        .bridge
        .until(|sent| {
            sent.iter().any(|sent| {
                matches!(sent, Sent::Activity { place: at, activity: Activity::Ready, .. }
                    if *at == place("C2", "5.1"))
            })
        })
        .await;
}

/// The personal agent is an integration of its own: off, no agent runs; on, it runs only on a
/// machine marked 24/7, while Best machine and the agent's `start_session` place sessions on
/// any machine the person is on, all with Scheduled jobs off.
#[tokio::test(flavor = "multi_thread")]
async fn the_agent_runs_on_a_24_7_machine_and_its_sessions_prefer_one() {
    let tmp = tempfile::tempdir().unwrap();
    let hub = Hub::start(&tmp.path().join("hub"), &[]).await;
    let alice = hub.person("alice");
    // Neither is marked 24/7 yet; only the linux machine has the project.
    let mac = Daemon::start_with(
        &tmp.path().join("mac"),
        "mac",
        &[],
        hub.host_config("mac"),
        false,
        false,
    )
    .await;
    let linux = Daemon::start_with(
        &tmp.path().join("linux"),
        "linux",
        &[],
        hub.host_config("linux"),
        false,
        true,
    )
    .await;

    // Off by default: no agent runs, and alice is told why.
    let off = hub
        .agent_until(|agent| agent.waiting.as_deref().is_some_and(|w| w.contains("off")))
        .await;
    assert!(!off.enabled);
    assert_eq!(
        off.waiting.as_deref(),
        Some(
            "the personal agent is off on this hub: an owner turns it on in the herder app, \
             under Integrations"
        )
    );
    // Best machine takes no integration: with every one off, and none of alice's machines
    // marked 24/7, it falls back to any of hers, the linux machine with the project.
    let spec = herder_protocol::PlacementSpec {
        project_id: project(),
        provider: scripted(),
        model: None,
        permission_mode: None,
        needs: Vec::new(),
        prompt: Some("Ask.".into()),
        images: Vec::new(),
        files: Vec::new(),
    };
    let placed = hub
        .client
        .send(HostId::new("hub"), CommandBody::PlaceSession { spec })
        .await
        .unwrap();
    let CommandResult::Placement { placement } = placed else {
        panic!("no placement: {placed:?}");
    };
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    let host = loop {
        let listed = hub
            .client
            .send(HostId::new("hub"), CommandBody::ListPlacements)
            .await
            .unwrap();
        let CommandResult::Placements { placements } = listed else {
            panic!("no placements: {listed:?}");
        };
        let state = placements
            .into_iter()
            .find(|listed| listed.placement_id == placement.placement_id)
            .map(|listed| listed.state);
        match state {
            Some(herder_protocol::PlacementState::Placed { host_id, .. }) => break host_id,
            state => assert!(tokio::time::Instant::now() < deadline, "{state:?}"),
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(
        host,
        HostId::new("linux"),
        "a machine not marked 24/7 takes a Best-machine session"
    );
    tokio::time::sleep(Duration::from_secs(2)).await;
    for daemon in [&mac, &linux] {
        assert!(
            daemon
                .heads()
                .await
                .iter()
                .all(|head| head.personal_agent.is_none()),
            "no agent runs while the integration is off"
        );
    }

    // On, with no machine marked 24/7: the agent waits, saying to mark one.
    hub.agents(true).await;
    let waiting = hub
        .agent_until(|agent| agent.waiting.as_deref().is_some_and(|w| w.contains("24/7")))
        .await;
    assert!(waiting.enabled);
    assert!(waiting.session.is_none());
    assert!(
        waiting
            .waiting
            .as_deref()
            .unwrap()
            .contains("an owner marks one 24/7 on its page"),
        "{waiting:?}"
    );

    // Marked, the mac runs it, though it has no project.
    mac.mark(&alice, true).await;
    let agent = mac.agent(&alice).await;
    let placed = hub.agent_until(|agent| agent.session.is_some()).await;
    assert_eq!(placed.session.unwrap().host_id, HostId::new("mac"));
    assert!(
        linux
            .heads()
            .await
            .iter()
            .all(|head| head.personal_agent.is_none())
    );

    // With one of alice's machines marked, Best machine takes only those: the mac has no
    // project, so the request waits rather than going to the unmarked linux machine.
    let spec = herder_protocol::PlacementSpec {
        project_id: project(),
        provider: scripted(),
        model: None,
        permission_mode: None,
        needs: Vec::new(),
        prompt: None,
        images: Vec::new(),
        files: Vec::new(),
    };
    let asked = hub
        .client
        .send(HostId::new("hub"), CommandBody::PlaceSession { spec })
        .await
        .unwrap();
    let CommandResult::Placement { placement } = asked else {
        panic!("no placement: {asked:?}");
    };
    assert!(
        matches!(
            &placement.state,
            herder_protocol::PlacementState::Waiting {
                reason: herder_protocol::WaitReason::NotCloned,
                ..
            }
        ),
        "{placement:?}"
    );
    let cancel = CommandBody::CancelPlacement {
        placement_id: placement.placement_id,
    };
    hub.client.send(HostId::new("hub"), cancel).await.unwrap();

    // Marked too, the linux machine takes the agent's `start_session`.
    linux.mark(&alice, true).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let mut tools = mac.connect(&agent);
    let started = tools
        .ok(
            "start_session",
            json!({
                "project_id": project(),
                "goal": "Dark mode",
                "prompt": "Build it.",
                "provider": scripted(),
            }),
        )
        .await;
    assert_eq!(started["host_id"], "linux", "{started}");
    let big = SessionId::new(started["session_id"].as_str().unwrap());
    assert_eq!(linux.head(&big).await.personal_agent, None);
}

/// The requests the notes in `agent`'s queue on `daemon` are about, and what each note says
/// in a line.
async fn asked(daemon: &Daemon, agent: &SessionId) -> Vec<(NoteRequest, String)> {
    let queue = daemon.head(agent).await.queue;
    queue
        .into_iter()
        .filter_map(|prompt| {
            let note = prompt.agent_message?.note?;
            Some((note.request?, note.line))
        })
        .collect()
}

/// Waits until `count` notes about requests are in `agent`'s queue on `daemon`.
async fn asked_until(
    daemon: &Daemon,
    agent: &SessionId,
    count: usize,
) -> Vec<(NoteRequest, String)> {
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    loop {
        let notes = asked(daemon, agent).await;
        if notes.len() == count {
            return notes;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "expected {count} notes about requests in the queue: {notes:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// While the agent's turn runs, a helper asks for approval and a session on another machine
/// asks a question. Once each is answered, by the agent or by its person, its note leaves the
/// agent's queue; and one answered with the hub away is dropped as its turn comes. What the
/// person wrote meanwhile stays.
#[tokio::test(flavor = "multi_thread")]
async fn a_note_about_a_resolved_request_never_reaches_the_agent() {
    let tmp = tempfile::tempdir().unwrap();
    let hub = Hub::start(&tmp.path().join("hub"), &[]).await;
    let alice = hub.person("alice");
    let mac = Daemon::start(&tmp.path().join("mac"), "mac", &[], hub.host_config("mac")).await;
    let linux = Daemon::start_with(
        &tmp.path().join("linux"),
        "linux",
        &[],
        hub.host_config("linux"),
        false,
        true,
    )
    .await;
    hub.agents(true).await;
    let agent = mac.agent(&alice).await;
    let mut tools = mac.connect(&agent);
    let watched = linux.create(&alice).await;
    let entry = json!({
        "goal": "Dark mode",
        "session": { "session_id": watched, "host_id": "linux" },
        "status": "active",
    });
    tools
        .ok("ledger", json!({ "action": "put", "entry": entry }))
        .await;

    // The agent is busy, and its person writes to it.
    let before = mac.journal(&agent).await.len();
    write(&mac, &alice, &agent, "Ask.").await;
    let busy = question_after(&mac, &agent, before).await;
    write(&mac, &alice, &agent, "Mine.").await;

    // Its helper's question: the agent answers it from its running turn.
    let spawn = json!({ "project_id": project(), "task": "Checks", "prompt": "Ask." });
    let helper = tools.ok("spawn", spawn.clone()).await;
    let helper = helper["child"].as_str().unwrap().to_owned();
    let notes = asked_until(&mac, &agent, 1).await;
    let NoteRequest::Question { question_id } = &notes[0].0 else {
        panic!("not about a question: {notes:?}");
    };
    assert_eq!(notes[0].1, "Checks (helper) asked a question");
    let answer = json!({ "child": helper, "question_id": question_id, "choice": 0 });
    tools.ok("answer", answer).await;
    asked_until(&mac, &agent, 0).await;

    // The other machine's approval: alice decides it there herself.
    linux.prompt(&alice, &watched, "Approve.").await;
    let notes = asked_until(&mac, &agent, 1).await;
    let NoteRequest::Approval { approval_id } = &notes[0].0 else {
        panic!("not about an approval: {notes:?}");
    };
    let decide = CommandBody::AnswerApproval {
        session_id: watched.clone(),
        approval_id: approval_id.clone(),
        decision: ApprovalDecision::Allow,
    };
    linux
        .sessions
        .handle(UserId::new(alice.as_str()), decide)
        .await
        .unwrap();
    asked_until(&mac, &agent, 0).await;

    // Stopped, its turn takes its question along, and what it asks next still gets through.
    let stopped = linux.create(&alice).await;
    let entry = json!({
        "goal": "Light mode",
        "session": { "session_id": stopped, "host_id": "linux" },
        "status": "active",
    });
    tools
        .ok("ledger", json!({ "action": "put", "entry": entry }))
        .await;
    linux.prompt(&alice, &stopped, "Ask.").await;
    let first = asked_until(&mac, &agent, 1).await;
    linux.prompt(&alice, &stopped, "Ask.").await;
    let stop = || CommandBody::Interrupt {
        session_id: stopped.clone(),
    };
    let by = UserId::new(alice.as_str());
    linux.sessions.handle(by.clone(), stop()).await.unwrap();
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    let second = loop {
        let notes = asked(&mac, &agent).await;
        if notes.len() == 1 && notes != first {
            break notes;
        }
        assert!(tokio::time::Instant::now() < deadline, "{notes:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(asked(&mac, &agent).await, second, "an open request's note");
    linux.sessions.handle(by, stop()).await.unwrap();
    asked_until(&mac, &agent, 0).await;

    // One answered while the hub is away stays queued, and goes as its turn comes.
    let second = tools.ok("spawn", spawn).await;
    let second = second["child"].as_str().unwrap().to_owned();
    let notes = asked_until(&mac, &agent, 1).await;
    let NoteRequest::Question { question_id } = &notes[0].0 else {
        panic!("not about a question: {notes:?}");
    };
    drop(hub);
    let answer = json!({ "child": second, "question_id": question_id, "choice": 0 });
    tools.ok("answer", answer).await;
    choose(&mac, &alice, &agent, busy, 0).await;
    mac.until(&agent, |event| match &event.body {
        EventBody::ItemAdded { item } => match &item.body {
            ItemBody::AssistantMessage { text } => (text == "Done: Mine.").then_some(()),
            _ => None,
        },
        _ => None,
    })
    .await;
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    loop {
        let head = mac.head(&agent).await;
        if head.queue.is_empty() && head.status == SessionStatus::Idle {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the agent never went idle: {head:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let delivered: Vec<_> = mac
        .journal(&agent)
        .await
        .into_iter()
        .filter_map(|event| match event.body {
            EventBody::ItemAdded { item } => item.agent_message?.note,
            _ => None,
        })
        .collect();
    assert!(
        delivered.iter().all(|note| note.request.is_none()),
        "{delivered:?}"
    );
    // The notes that are not about a request still reach it.
    assert!(
        delivered
            .iter()
            .any(|note| note.line == "Checks (helper) finished"),
        "{delivered:?}"
    );
}

/// Waits until `session` is titled `title` on `daemon`.
async fn titled(daemon: &Daemon, session: &SessionId, title: &str) {
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    loop {
        let now = daemon.head(session).await.title;
        if now.as_deref() == Some(title) {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "titled {now:?}, not {title}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_agents_session_is_titled_by_its_name_only() {
    let tmp = tempfile::tempdir().unwrap();
    let hub = Hub::start(&tmp.path().join("hub"), &[]).await;
    let alice = hub.person("alice");
    let mac = Daemon::start(&tmp.path().join("mac"), "mac", &[], hub.host_config("mac")).await;
    hub.agents(true).await;
    let agent = mac.agent(&alice).await;
    titled(&mac, &agent, herder_protocol::DEFAULT_AGENT_NAME).await;

    // Its person renames it, and the session follows.
    let name = CommandBody::SetPersonalAgentName {
        name: Some("Juniper".into()),
    };
    hub.client.send(HostId::new("hub"), name).await.unwrap();
    titled(&mac, &agent, "Juniper").await;

    // Nobody titles the session itself.
    let by = UserId::new(alice.as_str());
    let rename = CommandBody::RenameSession {
        session_id: agent.clone(),
        title: "Merge two PRs".into(),
    };
    let refused = mac.sessions.handle(by.clone(), rename).await.unwrap_err();
    assert!(refused.message.contains("Personal agent"), "{refused:?}");
    let retitle = CommandBody::RetitleSession {
        session_id: agent.clone(),
    };
    let refused = mac.sessions.handle(by, retitle).await.unwrap_err();
    assert!(refused.message.contains("Personal agent"), "{refused:?}");
    titled(&mac, &agent, "Juniper").await;
}

/// The notes from herder in `session`'s journal that contain `text`.
async fn notes(daemon: &Daemon, session: &SessionId, text: &str) -> Vec<String> {
    daemon
        .journal(session)
        .await
        .iter()
        .filter_map(|event| {
            let EventBody::ItemAdded { item } = &event.body else {
                return None;
            };
            item.agent_message.as_ref()?;
            match &item.body {
                ItemBody::UserMessage { text: note, .. } if note.contains(text) => {
                    Some(note.clone())
                }
                _ => None,
            }
        })
        .collect()
}

/// The first note from herder in `session`'s journal containing every one of `texts`, once
/// there is one.
async fn noted(daemon: &Daemon, session: &SessionId, texts: &[&str]) -> String {
    daemon
        .until(session, |event| {
            let EventBody::ItemAdded { item } = &event.body else {
                return None;
            };
            item.agent_message.as_ref()?;
            match &item.body {
                ItemBody::UserMessage { text, .. }
                    if texts.iter().all(|wanted| text.contains(wanted)) =>
                {
                    Some(text.clone())
                }
                _ => None,
            }
        })
        .await
}

/// The id of the last message `text` the agent `session` got from its person.
async fn message_id(daemon: &Daemon, session: &SessionId, text: &str) -> String {
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    loop {
        let found = daemon
            .journal(session)
            .await
            .iter()
            .rev()
            .find_map(|event| match &event.body {
                EventBody::ItemAdded { item }
                    if item.agent_message.is_none()
                        && matches!(&item.body,
                            ItemBody::UserMessage { text: said, .. } if said == text) =>
                {
                    Some(item.id.as_str().to_owned())
                }
                _ => None,
            });
        if let Some(found) = found {
            return found;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the agent never got {text:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Puts `entry` in the ledger through the agent's `tools`: its id.
async fn put(tools: &mut Client, entry: Value) -> String {
    let put = tools
        .ok("ledger", json!({ "action": "put", "entry": entry }))
        .await;
    put["entry_id"].as_str().unwrap().to_owned()
}

/// Waits until `session` on `daemon` has finished `turns` turns.
async fn finished(daemon: &Daemon, session: &SessionId, turns: usize) {
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    loop {
        let done = daemon
            .journal(session)
            .await
            .iter()
            .filter(|event| {
                matches!(
                    event.body,
                    EventBody::TurnCompleted { .. } | EventBody::TurnInterrupted { .. }
                )
            })
            .count();
        if done >= turns {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the turn never ended"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn every_message_ends_up_on_a_to_do_or_in_one_note() {
    let tmp = tempfile::tempdir().unwrap();
    let hub = Hub::start(&tmp.path().join("hub"), &[]).await;
    let alice = hub.person("alice");
    let mac = Daemon::start(&tmp.path().join("mac"), "mac", &[], hub.host_config("mac")).await;
    let linux = Daemon::start_with(
        &tmp.path().join("linux"),
        "linux",
        &[],
        hub.host_config("linux"),
        false,
        true,
    )
    .await;
    hub.agents(true).await;
    let agent = mac.agent(&alice).await;
    let slack = ChatBot::start(
        &linux,
        "linux",
        tmp.path(),
        bot(
            "slack",
            BotKind::Slack,
            vec![sender("U1", "Ada", Some(&alice))],
        ),
    );
    let capture = "No task came from";
    hub.online("linux").await;

    // A message the agent answers without a task comes back in a note.
    slack.say("C1", "1.1", "U1", false, "Fix the login.").await;
    slack.posted("C1", "1.1", "Done: Fix the login.").await;
    let login = message_id(&mac, &agent, "Fix the login.").await;
    let note = noted(&mac, &agent, &[capture, &login]).await;
    assert!(note.contains("\"Fix the login.\""), "{note}");

    // A task the agent adds while it answers a message comes from that message.
    let before = mac.journal(&agent).await.len();
    slack.say("C1", "2.1", "U1", false, "Ask.").await;
    let question = question_after(&mac, &agent, before).await;
    let asked = message_id(&mac, &agent, "Ask.").await;
    let mut tools = mac.connect(&agent);
    let put = tools
        .ok(
            "ledger",
            json!({ "action": "put", "entry": { "goal": "Pick A or B", "status": "open" } }),
        )
        .await;
    let entry = put["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["entry_id"] == put["entry_id"])
        .unwrap()
        .clone();
    assert_eq!(entry["from"], json!([asked]), "{entry}");
    // An answer the agent records is its running turn's, and is new to the person.
    let turn = mac
        .journal(&agent)
        .await
        .iter()
        .rev()
        .find_map(|event| match &event.body {
            EventBody::TurnStarted { turn_id } => Some(turn_id.clone()),
            _ => None,
        })
        .unwrap();
    let put = tools
        .ok(
            "ledger",
            json!({ "action": "put", "entry": {
                "goal": "Which Postgres?", "status": "done", "kind": "question",
                "answer": { "text": "Postgres 16" },
                "evidence": [{ "kind": "answer", "text": "Postgres 16" }],
            } }),
        )
        .await;
    let answered = put["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["entry_id"] == put["entry_id"])
        .unwrap()
        .clone();
    assert_eq!(
        answered["answer"]["turn"],
        json!({ "session_id": agent, "turn_id": turn }),
        "{answered}"
    );
    assert!(answered["answered_at"].is_string(), "{answered}");
    choose(&mac, &alice, &agent, question, 0).await;

    // A burst: three messages queue behind a turn that waits; once all have run, one note
    // lists those with no task.
    let before = mac.journal(&agent).await.len();
    slack.say("C1", "3.1", "U1", false, "Ask.").await;
    let question = question_after(&mac, &agent, before).await;
    for (thread, text) in [("4.1", "One."), ("5.1", "Two."), ("6.1", "Three.")] {
        slack.say("C1", thread, "U1", false, text).await;
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    choose(&mac, &alice, &agent, question, 0).await;
    slack.posted("C1", "6.1", "Done: Three.").await;
    let burst = noted(
        &mac,
        &agent,
        &[capture, "\"One.\"", "\"Two.\"", "\"Three.\""],
    )
    .await;
    assert!(burst.contains("\"Ask.\""), "{burst}");
    assert!(
        !burst.contains(&asked),
        "a message with a task is not noted: {burst}"
    );

    // A message whose turn ends while the hub is down is noted once it is back.
    let before = mac.journal(&agent).await.len();
    slack.say("C1", "7.1", "U1", false, "Ask.").await;
    let question = question_after(&mac, &agent, before).await;
    let across = message_id(&mac, &agent, "Ask.").await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let hub = hub.restart().await;
    choose(&mac, &alice, &agent, question, 0).await;
    noted(&mac, &agent, &[capture, &across]).await;

    // A message the person types in the app is checked the same way.
    write(&mac, &alice, &agent, "Rename the app.").await;
    let typed = message_id(&mac, &agent, "Rename the app.").await;
    noted(&mac, &agent, &[capture, &typed, "\"Rename the app.\""]).await;

    // A message whose turn its person stops is let go: no note brings the agent back to it.
    write(&mac, &alice, &agent, "Hang.").await;
    let stopped = message_id(&mac, &agent, "Hang.").await;
    let stop = CommandBody::Interrupt {
        session_id: agent.clone(),
    };
    mac.sessions
        .handle(UserId::new(alice.as_str()), stop)
        .await
        .unwrap();
    mac.until(&agent, |event| {
        matches!(event.body, EventBody::TurnInterrupted { .. }).then_some(())
    })
    .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let all = notes(&mac, &agent, capture).await;
    assert!(!all.iter().any(|note| note.contains(&stopped)), "{all:#?}");

    // Each message was noted once, the hub's own prompt that started the agent never, and
    // the agent's quiet answers reached no thread.
    let seed = mac
        .journal(&agent)
        .await
        .iter()
        .find_map(|event| match &event.body {
            EventBody::ItemAdded { item } if matches!(item.body, ItemBody::UserMessage { .. }) => {
                Some(item.id.as_str().to_owned())
            }
            _ => None,
        })
        .unwrap();
    let all = notes(&mac, &agent, capture).await;
    for id in [&login, &across, &typed] {
        let times = all.iter().filter(|note| note.contains(id.as_str())).count();
        assert_eq!(times, 1, "{id} in {all:#?}");
    }
    assert!(!all.iter().any(|note| note.contains(&seed)), "{all:#?}");
    assert_eq!(all.len(), 4, "{all:#?}");
    let quiet = slack.bridge.sent().iter().any(|sent| {
        matches!(sent, Sent::Post { post: Post::Text(text), .. } if text.contains("(quiet)"))
    });
    assert!(!quiet);
    drop(hub);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_idle_to_do_brings_the_agent_back_then_stalls() {
    let tmp = tempfile::tempdir().unwrap();
    let hub = Hub::start(&tmp.path().join("hub"), &[]).await;
    let alice = hub.person("alice");
    let mac = Daemon::start(&tmp.path().join("mac"), "mac", &[], hub.host_config("mac")).await;
    hub.agents(true).await;
    let agent = mac.agent(&alice).await;
    let mut tools = mac.connect(&agent);

    // Two sessions on one task: one done, one still working.
    let done = mac.create(&alice).await;
    write(&mac, &alice, &done, "Start.").await;
    finished(&mac, &done, 1).await;
    let working = mac.create(&alice).await;
    write(&mac, &alice, &working, "Hang.").await;
    mac.until(&working, |event| {
        matches!(event.body, EventBody::TurnStarted { .. }).then_some(())
    })
    .await;
    let session = |id: &SessionId| json!({ "session_id": id, "host_id": "mac" });
    let both = tools
        .ok(
            "ledger",
            json!({ "action": "put", "entry": {
                "goal": "Ship dark mode", "status": "active",
                "sessions": [session(&done), session(&working)],
            } }),
        )
        .await["entry_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let alone = tools
        .ok(
            "ledger",
            json!({ "action": "put", "entry": { "goal": "Write the notes", "status": "open" } }),
        )
        .await["entry_id"]
        .as_str()
        .unwrap()
        .to_owned();
    // Let the hub see the working session run.
    tokio::time::sleep(Duration::from_secs(2)).await;

    // 15 minutes on, the task nobody works on brings the agent back; the one with a session
    // running does not.
    hub.clock.advance(Duration::from_secs(16 * 60));
    let first = noted(&mac, &agent, &["Pick this task back up", &alone]).await;
    assert!(!first.contains("stalled"), "{first}");
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(notes(&mac, &agent, &both).await.is_empty());

    // Its last session stops: now it is idle too.
    let stop = CommandBody::Interrupt {
        session_id: working.clone(),
    };
    mac.sessions
        .handle(UserId::new(alice.as_str()), stop)
        .await
        .unwrap();
    finished(&mac, &working, 1).await;
    hub.clock.advance(Duration::from_secs(16 * 60));
    noted(&mac, &agent, &["Pick this task back up", &both]).await;

    // The gap grows to 60, then 240 minutes; the third note marks it stalled, and no more
    // come.
    hub.clock.advance(Duration::from_secs(45 * 60));
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    while notes(&mac, &agent, &alone).await.len() < 2 {
        assert!(tokio::time::Instant::now() < deadline, "no second note");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    hub.clock.advance(Duration::from_secs(200 * 60));
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(
        notes(&mac, &agent, &alone).await.len(),
        2,
        "not before 240 minutes"
    );
    hub.clock.advance(Duration::from_secs(41 * 60));
    let last = noted(&mac, &agent, &["stalled", &alone]).await;
    assert!(last.contains("last reminder"), "{last}");
    assert_eq!(
        hub.stalled().await,
        vec![alone.clone()],
        "the stalled task shows as stalled"
    );
    // The same task put again is no change: it stays stalled, and no more notes come.
    tools
        .ok(
            "ledger",
            json!({ "action": "put", "entry_id": alone, "entry": {
                "goal": "Write the notes", "status": "open",
            } }),
        )
        .await;
    assert_eq!(hub.stalled().await, vec![alone.clone()]);
    hub.clock.advance(Duration::from_secs(24 * 60 * 60));
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(notes(&mac, &agent, &alone).await.len(), 3);

    // Any change starts it afresh.
    tools
        .ok(
            "ledger",
            json!({ "action": "put", "entry_id": alone, "entry": {
                "goal": "Write the release notes", "status": "open",
            } }),
        )
        .await;
    assert!(!hub.stalled().await.contains(&alone));
    hub.clock.advance(Duration::from_secs(16 * 60));
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    while notes(&mac, &agent, &alone).await.len() < 4 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "no note after the change"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blocked_to_do_wakes_once_when_what_it_waits_for_moves() {
    let tmp = tempfile::tempdir().unwrap();
    let hub = Hub::start(&tmp.path().join("hub"), &[]).await;
    let alice = hub.person("alice");
    let mac = Daemon::start(&tmp.path().join("mac"), "mac", &[], hub.host_config("mac")).await;
    hub.agents(true).await;
    let agent = mac.agent(&alice).await;
    let mut tools = mac.connect(&agent);

    // Blocked on a session, a question to alice, and two outside waits.
    let review = mac.create(&alice).await;
    write(&mac, &alice, &review, "Hang.").await;
    mac.until(&review, |event| {
        matches!(event.body, EventBody::TurnStarted { .. }).then_some(())
    })
    .await;
    let on_session = put(
        &mut tools,
        json!({
            "goal": "Merge after the review", "status": "blocked",
            "blocked_on": { "kind": "session", "session_id": review, "host_id": "mac" },
        }),
    )
    .await;
    let before = mac.journal(&agent).await.len();
    write(&mac, &alice, &agent, "Ask.").await;
    let question = question_after(&mac, &agent, before).await;
    let on_question = put(
        &mut tools,
        json!({
            "goal": "Pick the colour", "status": "blocked",
            "blocked_on": { "kind": "question", "question_id": question },
        }),
    )
    .await;
    let on_text = put(
        &mut tools,
        json!({
            "goal": "Renew the domain", "status": "blocked",
            "blocked_on": { "kind": "text", "text": "the registrar's answer" },
        }),
    )
    .await;
    let on_pr = put(
        &mut tools,
        json!({
            "goal": "Land the fix upstream", "status": "blocked",
            "blocked_on": { "kind": "pr", "url": "https://github.com/other/lib/pull/3" },
        }),
    )
    .await;
    // A blocked task needs to say what it waits for.
    let refused = tools
        .fails(
            "ledger",
            json!({ "action": "put", "entry": { "goal": "Wait", "status": "blocked" } }),
        )
        .await;
    assert!(refused.to_string().contains("blocked_on"), "{refused}");

    // Blocked tasks are never nudged.
    hub.clock.advance(Duration::from_secs(5 * 60 * 60));
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(
        notes(&mac, &agent, "Pick this task back up")
            .await
            .is_empty()
    );

    // The question is answered: its task wakes.
    choose(&mac, &alice, &agent, question, 1).await;
    noted(&mac, &agent, &["answered the question", &on_question]).await;

    // The session stops: its task wakes.
    let stop = CommandBody::Interrupt {
        session_id: review.clone(),
    };
    mac.sessions
        .handle(UserId::new(alice.as_str()), stop)
        .await
        .unwrap();
    noted(&mac, &agent, &["no longer running", &on_session]).await;

    // A day on, every task still blocked is looked at again: the text, the PR no session
    // tracks, and those that woke but did not move.
    assert!(notes(&mac, &agent, &on_text).await.is_empty());
    hub.clock.advance(Duration::from_secs(20 * 60 * 60));
    noted(&mac, &agent, &["the registrar's answer", &on_text]).await;
    noted(
        &mac,
        &agent,
        &["the pull request", "Look at it again", &on_pr],
    )
    .await;

    // Each woke once, and each comes back every day, stalling after the third.
    let mut all = vec![
        on_session.clone(),
        on_question.clone(),
        on_text.clone(),
        on_pr.clone(),
    ];
    all.sort();
    for (day, woken, outside) in [(2, 2, 2), (3, 3, 3), (4, 4, 3)] {
        hub.clock.advance(Duration::from_secs(24 * 60 * 60));
        let deadline = tokio::time::Instant::now() + TIMEOUT;
        for (entry, count) in [
            (&on_session, woken),
            (&on_question, woken),
            (&on_text, outside),
            (&on_pr, outside),
        ] {
            while notes(&mac, &agent, entry).await.len() < count {
                assert!(
                    tokio::time::Instant::now() < deadline,
                    "no note on day {day} for {entry}"
                );
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    loop {
        let mut stalled = hub.stalled().await;
        stalled.sort();
        if stalled == all {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "{stalled:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    hub.clock.advance(Duration::from_secs(24 * 60 * 60));
    tokio::time::sleep(Duration::from_secs(1)).await;
    for (entry, count) in [
        (&on_session, 4),
        (&on_question, 4),
        (&on_text, 3),
        (&on_pr, 3),
    ] {
        assert_eq!(notes(&mac, &agent, entry).await.len(), count, "{entry}");
    }

    // Done needs evidence.
    let refused = tools
        .fails(
            "ledger",
            json!({ "action": "put", "entry_id": on_text, "entry": {
                "goal": "Renew the domain", "status": "done",
            } }),
        )
        .await;
    assert!(refused.to_string().contains("evidence"), "{refused}");
    tools
        .ok(
            "ledger",
            json!({ "action": "put", "entry_id": on_text, "entry": {
                "goal": "Renew the domain", "status": "done",
                "evidence": [{ "kind": "other", "text": "The registrar renewed it until 2028" }],
            } }),
        )
        .await;
}

/// alice's `reply_to_task` to her task `entry_id`, through the hub: the task as kept after.
async fn reply_to(hub: &Hub, entry_id: &str, text: &str) -> herder_protocol::LedgerEntry {
    let command = CommandBody::ReplyToTask {
        entry_id: herder_protocol::LedgerEntryId::new(entry_id),
        text: text.into(),
        send_back: false,
    };
    match hub.client.send(HostId::new("hub"), command).await.unwrap() {
        CommandResult::LedgerEntry { entry } => entry,
        other => panic!("not a task: {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_to_a_task_answers_its_question_or_goes_as_a_prompt() {
    let tmp = tempfile::tempdir().unwrap();
    let hub = Hub::start(&tmp.path().join("hub"), &[]).await;
    let alice = hub.person("alice");
    let mac = Daemon::start(&tmp.path().join("mac"), "mac", &[], hub.host_config("mac")).await;
    hub.agents(true).await;
    let agent = mac.agent(&alice).await;
    let mut tools = mac.connect(&agent);
    // A reply goes to the agent the hub knows of, once it does.
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    while hub.agent().await.session.map(|s| s.session_id) != Some(agent.clone()) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the hub never knew the agent"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // A task blocked on the agent's question: the reply answers it, as alice.
    let before = mac.journal(&agent).await.len();
    write(&mac, &alice, &agent, "Ask.").await;
    let question = question_after(&mac, &agent, before).await;
    let asked = put(
        &mut tools,
        json!({
            "goal": "Pick the colour", "status": "blocked",
            "blocked_on": { "kind": "question", "question_id": question },
        }),
    )
    .await;
    let answered = reply_to(&hub, &asked, "Blue, please.").await;
    let (answer, by) = mac.until(&agent, |event| answer_to(event, &question)).await;
    assert_eq!(
        answer,
        herder_protocol::Answer::Text {
            text: "Blue, please.".into()
        }
    );
    assert_eq!(by.as_ref().map(UserId::as_str), Some(alice.as_str()));
    assert_eq!(answered.spec.from.len(), 2, "{answered:#?}");
    finished(&mac, &agent, 2).await;

    // A task waiting on nothing of the person's: the reply is alice's prompt, whose id joins
    // the task's `from`.
    let open = put(
        &mut tools,
        json!({ "goal": "Write the release notes", "status": "active" }),
    )
    .await;
    let prompted = reply_to(&hub, &open, "Mention the dark theme.").await;
    let id = prompted.spec.from.last().unwrap().as_str().to_owned();
    let said = mac
        .until(&agent, |event| match &event.body {
            EventBody::ItemAdded { item } if item.id.as_str() == id => {
                Some((item.body.clone(), event.by.clone()))
            }
            _ => None,
        })
        .await;
    assert!(
        matches!(&said.0, ItemBody::UserMessage { text, .. }
            if *text == format!("(About my task {open}) Mention the dark theme.")),
        "{said:?}"
    );
    assert_eq!(said.1.as_ref().map(UserId::as_str), Some(alice.as_str()));
    let refused = hub
        .client
        .send(
            HostId::new("hub"),
            CommandBody::ReplyToTask {
                entry_id: herder_protocol::LedgerEntryId::new(&open),
                text: "the key is ghp_abcdefghijklmnopqrstuvwxyz0123".into(),
                send_back: false,
            },
        )
        .await;
    assert!(refused.is_err(), "{refused:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_fails_over_still_answers_its_message() {
    let tmp = tempfile::tempdir().unwrap();
    let hub = Hub::start(&tmp.path().join("hub"), &[]).await;
    let alice = hub.person("alice");
    let mac = Daemon::start(&tmp.path().join("mac"), "mac", &[], hub.host_config("mac")).await;
    hub.agents(true).await;
    let agent = mac.agent(&alice).await;
    let capture = "No task came from";

    // The turn alice's message starts hits a limit and runs again on the spare account.
    write(&mac, &alice, &agent, "Limit.").await;
    let limited = message_id(&mac, &agent, "Limit.").await;
    mac.until(&agent, |event| {
        matches!(event.body, EventBody::TurnFailed { .. }).then_some(())
    })
    .await;
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    loop {
        let started = mac
            .journal(&agent)
            .await
            .iter()
            .skip_while(|event| !matches!(event.body, EventBody::TurnFailed { .. }))
            .any(|event| matches!(event.body, EventBody::TurnStarted { .. }));
        if started {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "never retried");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // A task the retried turn adds comes from that message. The move to the spare account
    // restarted the session, so its tools connect again.
    let mut tools = mac.connect(&agent);
    let entry = put(
        &mut tools,
        json!({ "goal": "Handle the limit", "status": "active" }),
    )
    .await;
    let ledger = tools.ok("ledger", json!({ "action": "list" })).await;
    let kept = ledger["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["entry_id"] == entry.as_str())
        .unwrap()
        .clone();
    assert_eq!(kept["from"], json!([limited]), "{kept}");

    // Once the turn ends, the message has its task: a later message's note leaves it out.
    let stop = CommandBody::Interrupt {
        session_id: agent.clone(),
    };
    mac.sessions
        .handle(UserId::new(alice.as_str()), stop)
        .await
        .unwrap();
    finished(&mac, &agent, 1).await;
    write(&mac, &alice, &agent, "Rename the app.").await;
    let later = message_id(&mac, &agent, "Rename the app.").await;
    noted(&mac, &agent, &[capture, &later]).await;
    let all = notes(&mac, &agent, capture).await;
    assert!(!all.iter().any(|note| note.contains(&limited)), "{all:#?}");
}

/// A `send_session` of `text` to `agent`.
fn sends(agent: &SessionId, text: &str) -> Value {
    let id = ulid::Ulid::generate().to_string();
    json!({ "session_id": agent, "text": text, "message_id": id })
}

/// What happened in the agent's chat, one line per prompt, reply and end of a turn; without
/// the hub's note about messages no task came from, which comes when it does.
async fn chat(daemon: &Daemon, agent: &SessionId) -> Vec<String> {
    let journal = daemon.journal(agent).await;
    let lines = journal.iter().filter_map(|event| match &event.body {
        EventBody::ItemAdded { item } => match &item.body {
            ItemBody::UserMessage { text, .. } if text.contains("No task came from") => None,
            ItemBody::AssistantMessage { text } if text == "(quiet)" => None,
            ItemBody::UserMessage { text, .. } => {
                let who = match &item.agent_message {
                    None => "person",
                    Some(message) if message.message_id.starts_with("herder-resume:") => "resume",
                    Some(_) => "note",
                };
                let last = text.lines().last().unwrap_or_default();
                Some(format!("{who}: {last}"))
            }
            ItemBody::AssistantMessage { text } => Some(format!(
                "agent: {}",
                text.lines().next().unwrap_or_default()
            )),
            ItemBody::ToolCall { name, .. } => Some(format!("tool: {name}")),
            _ => None,
        },
        EventBody::TurnInterrupted { .. } => Some("interrupted".into()),
        EventBody::TurnFailed { .. } => Some("failed".into()),
        _ => None,
    });
    lines.collect()
}

/// Waits until the agent's chat, past its first `skip` lines, is `wanted`; how long it took
/// until it said `answer`.
async fn chat_until(
    daemon: &Daemon,
    agent: &SessionId,
    skip: usize,
    answer: &str,
    wanted: &[&str],
) -> Duration {
    let asked = tokio::time::Instant::now();
    let mut answered = None;
    loop {
        let lines = chat(daemon, agent).await.split_off(skip);
        if answered.is_none() && lines.iter().any(|line| line == answer) {
            answered = Some(asked.elapsed());
        }
        if lines == wanted {
            // Nothing comes twice later either.
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert_eq!(chat(daemon, agent).await.split_off(skip), wanted);
            return answered.expect("an answer among what was wanted");
        }
        assert!(asked.elapsed() < Duration::from_secs(60), "{lines:#?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

const BACK: &str = "agent: Done: [herder] Your person wrote while you were on something else, \
                    so herder set that aside and let you answer them first. Go on with it now \
                    from where you left off. A tool call that was cut off may have go";

/// A hub, a machine and alice's agent on it.
async fn with_agent(dir: &Path) -> (Hub, PersonId, Daemon, SessionId) {
    let hub = Hub::start(&dir.join("hub"), &[]).await;
    let alice = hub.person("alice");
    let mac = Daemon::start(&dir.join("mac"), "mac", &[], hub.host_config("mac")).await;
    hub.agents(true).await;
    let agent = mac.agent(&alice).await;
    (hub, alice, mac, agent)
}

async fn runs(daemon: &Daemon, session: &SessionId, text: &str) {
    message_id(daemon, session, text).await;
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    while daemon.head(session).await.status != SessionStatus::Running {
        assert!(tokio::time::Instant::now() < deadline, "{text} never ran");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_is_answered_during_a_long_tool_call_and_the_work_goes_on() {
    let tmp = tempfile::tempdir().unwrap();
    let (_hub, alice, mac, agent) = with_agent(tmp.path()).await;
    let skip = chat(&mac, &agent).await.len();
    // Any other session keeps its queue: the message waits for the turn.
    let other = mac.create(&alice).await;
    for session in [&agent, &other] {
        write(&mac, &alice, session, "Long tool.").await;
        runs(&mac, session, "Long tool.").await;
        write(&mac, &alice, session, "How is it going?").await;
    }

    let wanted = [
        "person: Long tool.",
        "tool: WebSearch",
        "tool: herder_set_aside",
        "interrupted",
        "person: How is it going?",
        "agent: Done: How is it going?",
        "resume: You were on this, which your person wrote: Long tool.",
        BACK,
    ];
    let waited = chat_until(&mac, &agent, skip, "agent: Done: How is it going?", &wanted).await;
    assert!(waited < Duration::from_secs(15), "{waited:?}");
    assert_eq!(
        chat(&mac, &other).await,
        ["person: Long tool.", "tool: WebSearch"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_goes_ahead_of_every_queued_note_and_none_is_lost() {
    let tmp = tempfile::tempdir().unwrap();
    let (_hub, alice, mac, agent) = with_agent(tmp.path()).await;
    let skip = chat(&mac, &agent).await.len();
    let other = mac.create(&alice).await;
    write(&mac, &alice, &other, "Hello.").await;
    finished(&mac, &other, 1).await;
    let mut tools = mac.connect(&other);
    // No other session can pass a message off as herder's own that goes on with a turn.
    let mut forged = sends(&agent, "Go on.");
    forged["message_id"] = json!("herder-resume:p1");
    tools.fails("send_session", forged).await;
    // The agent is on one note, with two more behind it, when its person writes twice.
    tools.ok("send_session", sends(&agent, "Hang.")).await;
    noted(&mac, &agent, &["Hang."]).await;
    for text in ["First.", "Second."] {
        tools.ok("send_session", sends(&agent, text)).await;
    }
    for text in ["Status?", "And the other?"] {
        write(&mac, &alice, &agent, text).await;
    }

    let wanted = [
        "note: Hang.",
        "tool: herder_set_aside",
        "interrupted",
        "person: Status?",
        "agent: Done: Status?",
        "person: And the other?",
        "agent: Done: And the other?",
        "resume: You were on this, which was not from your person: Hang.",
        BACK,
        "note: First.",
        "agent: Done: First.",
        "note: Second.",
        "agent: Done: Second.",
    ];
    let waited = chat_until(&mac, &agent, skip, "agent: Done: Status?", &wanted).await;
    assert!(waited < Duration::from_secs(10), "{waited:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_ends_in_time_or_as_it_is_stopped_is_not_gone_on_with() {
    let tmp = tempfile::tempdir().unwrap();
    let (_hub, alice, mac, agent) = with_agent(tmp.path()).await;
    for text in ["Short tool.", "Crosses."] {
        let skip = chat(&mac, &agent).await.len();
        write(&mac, &alice, &agent, text).await;
        runs(&mac, &agent, text).await;
        write(&mac, &alice, &agent, "Status?").await;
        let (asked, done) = (format!("person: {text}"), format!("agent: Done: {text}"));
        let wanted = [&asked, &done, "person: Status?", "agent: Done: Status?"];
        chat_until(&mac, &agent, skip, "agent: Done: Status?", &wanted).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cli_that_does_not_stop_is_stopped_and_what_its_person_stops_stays_stopped() {
    let tmp = tempfile::tempdir().unwrap();
    let (_hub, alice, mac, agent) = with_agent(tmp.path()).await;
    let skip = chat(&mac, &agent).await.len();
    write(&mac, &alice, &agent, "Hang.").await;
    runs(&mac, &agent, "Hang.").await;
    let stop = CommandBody::Interrupt {
        session_id: agent.clone(),
    };
    let by = UserId::new(alice.as_str());
    mac.sessions.handle(by, stop).await.unwrap();
    write(&mac, &alice, &agent, "Stubborn.").await;
    runs(&mac, &agent, "Stubborn.").await;
    write(&mac, &alice, &agent, "Status?").await;
    let wanted = [
        "person: Hang.",
        "interrupted",
        "person: Stubborn.",
        "tool: WebSearch",
        "tool: herder_set_aside",
        "interrupted",
        "person: Status?",
        "agent: Done: Status?",
        "resume: You were on this, which your person wrote: Stubborn.",
        BACK,
    ];
    let waited = chat_until(&mac, &agent, skip, "agent: Done: Status?", &wanted).await;
    assert!(waited < Duration::from_secs(25), "{waited:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn work_goes_on_after_its_cli_exits_or_hits_a_limit_and_messages_keep_their_order() {
    let tmp = tempfile::tempdir().unwrap();
    let (_hub, alice, mac, agent) = with_agent(tmp.path()).await;
    let skip = chat(&mac, &agent).await.len();
    write(&mac, &alice, &agent, "Fragile.").await;
    runs(&mac, &agent, "Fragile.").await;
    write(&mac, &alice, &agent, "Status?").await;
    let wanted = [
        "person: Fragile.",
        "tool: WebSearch",
        "tool: herder_set_aside",
        "failed",
        "person: Status?",
        "agent: Done: Status?",
        "resume: You were on this, which your person wrote: Fragile.",
        BACK,
    ];
    chat_until(&mac, &agent, skip, "agent: Done: Status?", &wanted).await;

    // One that exits before it is interrupted does not take the message that waits along.
    let skip = chat(&mac, &agent).await.len();
    write(&mac, &alice, &agent, "Crash.").await;
    runs(&mac, &agent, "Crash.").await;
    write(&mac, &alice, &agent, "Still there?").await;
    let wanted = [
        "person: Crash.",
        "failed",
        "person: Still there?",
        "agent: Done: Still there?",
    ];
    chat_until(&mac, &agent, skip, "agent: Done: Still there?", &wanted).await;

    // A note hits the limit of both accounts and waits for a reset. The person's messages go
    // first, in their order, and what the note asked for is not lost.
    let skip = chat(&mac, &agent).await.len();
    let other = mac.create(&alice).await;
    write(&mac, &alice, &other, "Hello.").await;
    finished(&mac, &other, 1).await;
    let mut tools = mac.connect(&other);
    tools.ok("send_session", sends(&agent, "Spent.")).await;
    waits_for_reset(&mac, &agent).await;
    write(&mac, &alice, &agent, "Short tool.").await;
    runs(&mac, &agent, "Short tool.").await;
    write(&mac, &alice, &agent, "And the other?").await;
    let wanted = [
        "note: Spent.",
        "failed",
        "failed",
        "tool: herder_set_aside",
        "person: Short tool.",
        "agent: Done: Short tool.",
        "person: And the other?",
        "agent: Done: And the other?",
        "resume: You were on this, which was not from your person: Spent.",
        BACK,
    ];
    chat_until(&mac, &agent, skip, "agent: Done: And the other?", &wanted).await;

    // A message that waits already as the limit is hit does not wait for the reset.
    let skip = chat(&mac, &agent).await.len();
    tools.ok("send_session", sends(&agent, "Spent.")).await;
    runs_note(&mac, &agent, skip).await;
    write(&mac, &alice, &agent, "Still there?").await;
    let wanted = [
        "note: Spent.",
        "failed",
        "tool: herder_set_aside",
        "person: Still there?",
        "agent: Done: Still there?",
        "resume: You were on this, which was not from your person: Spent.",
        BACK,
    ];
    chat_until(&mac, &agent, skip, "agent: Done: Still there?", &wanted).await;

    // The person sends a queued note now: it does not wait behind the one tried again.
    let skip = chat(&mac, &agent).await.len();
    tools.ok("send_session", sends(&agent, "Spent.")).await;
    waits_for_reset(&mac, &agent).await;
    tools.ok("send_session", sends(&agent, "First.")).await;
    let queue = mac.head(&agent).await.queue;
    let first = queue.iter().find(|queued| queued.text == "First.");
    let now = CommandBody::SendQueuedNow {
        session_id: agent.clone(),
        prompt_id: first.unwrap().prompt_id.clone(),
    };
    let by = UserId::new(alice.as_str());
    mac.sessions.handle(by, now).await.unwrap();
    let wanted = [
        "note: Spent.",
        "failed",
        "tool: herder_set_aside",
        "note: First.",
        "agent: Done: First.",
        "resume: You were on this, which was not from your person: Spent.",
        BACK,
    ];
    chat_until(&mac, &agent, skip, "agent: Done: First.", &wanted).await;
}

/// Waits until `session` waits for its account's limit to reset.
async fn waits_for_reset(daemon: &Daemon, session: &SessionId) {
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    while daemon.head(session).await.status != SessionStatus::WaitingForCapacity {
        assert!(tokio::time::Instant::now() < deadline, "it never waited");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Waits until the agent's chat has more than `skip` lines.
async fn runs_note(daemon: &Daemon, agent: &SessionId, skip: usize) {
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    while chat(daemon, agent).await.len() <= skip {
        assert!(tokio::time::Instant::now() < deadline, "no note came");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_thread_whose_turn_was_set_aside_gets_its_answer_later() {
    let tmp = tempfile::tempdir().unwrap();
    let (_hub, alice, mac, agent) = with_agent(tmp.path()).await;
    let allowed = vec![sender("U1", "Ada", Some(&alice))];
    let slack = bot("slack", BotKind::Slack, allowed);
    let slack = ChatBot::start(&mac, "mac", tmp.path(), slack);
    slack.say("C1", "1.1", "U1", false, "Hang.").await;
    runs(&mac, &agent, "Hang.").await;
    let first = message_id(&mac, &agent, "Hang.").await;
    slack.say("C1", "2.1", "U1", false, "Status?").await;
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    let answer = "agent: Done: Status?";
    while !chat(&mac, &agent).await.iter().any(|line| line == answer) {
        assert!(tokio::time::Instant::now() < deadline, "no answer");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    slack.posted("C1", "2.1", "For Ada: Done: Status?").await;
    // The first thread hears from the turn that goes on, and never that its own was stopped.
    let at = place("C1", "1.1");
    let sent = slack
        .bridge
        .until(|sent| {
            sent.iter().any(|sent| {
                matches!(sent, Sent::Post { place, post: Post::Text(_), .. } if *place == at)
            })
        })
        .await;
    let posts: Vec<&String> = sent
        .iter()
        .filter_map(|sent| match sent {
            Sent::Post {
                place,
                post: Post::Text(text),
                ..
            } if *place == at => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(posts.len(), 1, "{posts:?}");
    assert!(
        posts[0].contains("Done: [herder] Your person wrote"),
        "{posts:?}"
    );
    // Both messages are looked at once their turns ended, the first with the later turn.
    let note = noted(&mac, &agent, &["No task came from", &first]).await;
    let second = message_id(&mac, &agent, "Status?").await;
    assert!(note.contains(&second), "{note}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_agent_never_waits_for_its_helpers() {
    let tmp = tempfile::tempdir().unwrap();
    let hub = Hub::start(&tmp.path().join("hub"), &[]).await;
    let alice = hub.person("alice");
    let mac = Daemon::start(&tmp.path().join("mac"), "mac", &[], hub.host_config("mac")).await;
    hub.agents(true).await;
    let agent = mac.agent(&alice).await;
    let wait = json!({ "timeout_secs": 600 });

    // A working helper holds up the agent's turn, and so its chat, not at all.
    let mut tools = mac.connect(&agent);
    let spawn =
        |prompt: &str| json!({ "project_id": project(), "task": "Checks", "prompt": prompt });
    tools.ok("spawn", spawn("Hang.")).await;
    let told = tokio::time::timeout(TIMEOUT, tools.ok("wait_for", wait.clone()))
        .await
        .expect("the agent waits for its helper");
    assert_eq!(told["kind"], "note", "{told}");
    assert!(
        told["message"]
            .as_str()
            .unwrap()
            .contains("sends you a note"),
        "{told}"
    );

    // What waits already comes at once.
    let asking = tools.ok("spawn", spawn("Ask.")).await;
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    let event = loop {
        let event = tools.ok("wait_for", wait.clone()).await;
        if event["kind"] != "note" {
            break event;
        }
        assert!(tokio::time::Instant::now() < deadline, "{event}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(event["kind"], "request", "{event}");
    assert_eq!(event["child"], asking["child"], "{event}");

    // Any other session waits as long as it asked to.
    let parent = mac.create(&alice).await;
    write(&mac, &alice, &parent, "Plan.").await;
    finished(&mac, &parent, 1).await;
    let mut tools = mac.connect(&parent);
    let hang = json!({ "task": "Checks", "prompt": "Hang." });
    tools.ok("spawn", hang).await;
    let asked = tokio::time::Instant::now();
    let event = tools.ok("wait_for", json!({ "timeout_secs": 1 })).await;
    assert_eq!(event["kind"], "timeout", "{event}");
    assert!(asked.elapsed() >= Duration::from_secs(1));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_removed_from_the_hub_gets_no_more_reminders() {
    let tmp = tempfile::tempdir().unwrap();
    let hub = Hub::start(&tmp.path().join("hub"), &["bob"]).await;
    let bob = hub.person("bob");
    let mac = Daemon::start(
        &tmp.path().join("mac"),
        "mac",
        &["bob"],
        hub.host_config("mac"),
    )
    .await;
    hub.agents(true).await;
    let agent = mac.agent(&bob).await;
    let mut tools = mac.connect(&agent);
    let idle = put(
        &mut tools,
        json!({ "goal": "Write the notes", "status": "open" }),
    )
    .await;

    // bob leaves; his idle task brings his agent back no more.
    hub.auth.revoke_person(&bob).unwrap();
    hub.clock.advance(Duration::from_secs(16 * 60));
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(notes(&mac, &agent, &idle).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_note_the_agents_full_queue_turns_away_comes_again_later() {
    let tmp = tempfile::tempdir().unwrap();
    let hub = Hub::start(&tmp.path().join("hub"), &[]).await;
    let alice = hub.person("alice");
    let mac = Daemon::start(&tmp.path().join("mac"), "mac", &[], hub.host_config("mac")).await;
    hub.agents(true).await;
    let agent = mac.agent(&alice).await;
    let mut tools = mac.connect(&agent);
    let idle = put(
        &mut tools,
        json!({ "goal": "Write the notes", "status": "open" }),
    )
    .await;

    // The agent hangs on a turn, with a full queue behind it.
    write(&mac, &alice, &agent, "Hang.").await;
    mac.until(&agent, |event| {
        matches!(event.body, EventBody::TurnStarted { .. }).then_some(())
    })
    .await;
    for n in 0..256 {
        write(&mac, &alice, &agent, &format!("Wait {n}.")).await;
    }

    // The reminder finds no room: it is kept, not lost.
    hub.clock.advance(Duration::from_secs(16 * 60));
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(notes(&mac, &agent, &idle).await.is_empty());

    // Once the queue has room, it comes.
    for queued in mac.head(&agent).await.queue {
        let remove = CommandBody::RemoveQueued {
            session_id: agent.clone(),
            prompt_id: queued.prompt_id,
        };
        mac.sessions
            .handle(UserId::new(alice.as_str()), remove)
            .await
            .unwrap();
    }
    let stop = CommandBody::Interrupt {
        session_id: agent.clone(),
    };
    mac.sessions
        .handle(UserId::new(alice.as_str()), stop)
        .await
        .unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    while notes(&mac, &agent, &idle).await.is_empty() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the kept note never came"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_wait_is_the_question_of_one_session() {
    let tmp = tempfile::tempdir().unwrap();
    let hub = Hub::start(&tmp.path().join("hub"), &[]).await;
    let alice = hub.person("alice");
    let mac = Daemon::start(&tmp.path().join("mac"), "mac", &[], hub.host_config("mac")).await;
    hub.agents(true).await;
    let agent = mac.agent(&alice).await;
    let mut tools = mac.connect(&agent);
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    while hub.agent().await.session.map(|s| s.session_id) != Some(agent.clone()) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the hub never knew the agent"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // The agent's question, and another session's with the same id.
    let before = mac.journal(&agent).await.len();
    write(&mac, &alice, &agent, "Ask.").await;
    let question = question_after(&mac, &agent, before).await;
    let other = mac.create(&alice).await;
    let mine = put(
        &mut tools,
        json!({
            "goal": "Pick the colour", "status": "blocked",
            "blocked_on": { "kind": "question", "question_id": question },
        }),
    )
    .await;
    let theirs = put(
        &mut tools,
        json!({
            "goal": "Pick the font", "status": "blocked",
            "blocked_on": { "kind": "question", "session_id": other, "question_id": question },
        }),
    )
    .await;

    // A reply to the other session's question goes to the agent as a prompt, after the turn
    // that waits on its own question.
    reply_to(&hub, &theirs, "Use serif.").await;

    // alice answers the agent's question: only its own task wakes.
    choose(&mac, &alice, &agent, question.clone(), 1).await;
    noted(&mac, &agent, &["answered the question", &mine]).await;
    let prompted = format!("(About my task {theirs}) Use serif.");
    mac.until(&agent, |event| (prompt(event)? == prompted).then_some(()))
        .await;

    // A task put on a question answered before wakes as the hub first sees it.
    let late = put(
        &mut tools,
        json!({
            "goal": "Paint the door", "status": "blocked",
            "blocked_on": { "kind": "question", "question_id": question },
        }),
    )
    .await;
    noted(&mac, &agent, &["answered the question", &late]).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(
        notes(&mac, &agent, "answered the question")
            .await
            .iter()
            .all(|note| !note.contains(&theirs))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_put_late_in_a_long_turn_comes_from_its_message() {
    let tmp = tempfile::tempdir().unwrap();
    let hub = Hub::start(&tmp.path().join("hub"), &[]).await;
    let alice = hub.person("alice");
    let mac = Daemon::start(&tmp.path().join("mac"), "mac", &[], hub.host_config("mac")).await;
    hub.agents(true).await;
    let agent = mac.agent(&alice).await;
    let mut tools = mac.connect(&agent);

    // The turn says 600 things before the agent puts its task.
    write(&mac, &alice, &agent, "Chatter.").await;
    mac.until(&agent, |event| match &event.body {
        EventBody::ItemAdded { item } => item.id.as_str().starts_with("line-599-").then_some(()),
        _ => None,
    })
    .await;
    let message = message_id(&mac, &agent, "Chatter.").await;
    let put = tools
        .ok(
            "ledger",
            json!({ "action": "put", "entry": { "goal": "Say less", "status": "open" } }),
        )
        .await;
    let entry = put["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["entry_id"] == put["entry_id"])
        .unwrap()
        .clone();
    assert_eq!(entry["from"], json!([message]), "{entry}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_separate_session_checks_a_task_and_its_person_sends_one_back() {
    let tmp = tempfile::tempdir().unwrap();
    let hub = Hub::start(&tmp.path().join("hub"), &[]).await;
    let alice = hub.person("alice");
    let mac = Daemon::start(&tmp.path().join("mac"), "mac", &[], hub.host_config("mac")).await;
    hub.agents(true).await;
    let agent = mac.agent(&alice).await;
    let mut tools = mac.connect(&agent);
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    while hub.agent().await.session.map(|s| s.session_id) != Some(agent.clone()) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the hub never knew the agent"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let task = |status: &str| {
        json!({
            "goal": "Streamed replies keep their spaces", "status": status,
            "evidence": [{ "kind": "other", "text": "Fixed in the stream parser" }],
            "criteria": [
                { "text": "Words keep their spaces" },
                { "text": "Line breaks are kept" },
            ],
        })
    };
    let id = put(&mut tools, task("checking")).await;
    // The agent never checks its own work: it has no `check` tool.
    let own = tools
        .request(
            "tools/call",
            json!({ "name": "check", "arguments": { "action": "read", "entry_id": id } }),
        )
        .await;
    assert!(
        own["error"]["message"]
            .as_str()
            .unwrap()
            .contains("unknown tool"),
        "{own}"
    );

    // A session alice prompted checks it.
    let checker = mac.create(&alice).await;
    mac.prompt(&alice, &checker, "Plan.").await;
    mac.until(&checker, |event| {
        matches!(event.body, EventBody::TurnCompleted { .. }).then_some(())
    })
    .await;
    let mut check = mac.connect(&checker);
    let read = check
        .ok("check", json!({ "action": "read", "entry_id": id }))
        .await;
    assert_eq!(read["task"]["status"], "checking", "{read}");
    assert_eq!(read["task"]["criteria"][1]["text"], "Line breaks are kept");
    let failed = check
        .ok(
            "check",
            json!({ "action": "record", "entry_id": id, "finished": true, "results": [
                { "index": 0, "state": "passed", "evidence": "Test streaming_keeps_spaces passed" },
                { "index": 1, "state": "failed", "evidence": "A 3-paragraph reply came out as one" },
            ] }),
        )
        .await;
    assert_eq!(failed["task"]["status"], "active", "{failed}");
    let kept = hub
        .ledger()
        .await
        .into_iter()
        .find(|entry| entry.entry_id.as_str() == id)
        .unwrap();
    assert_eq!(kept.checked_by.as_ref(), Some(&checker));
    assert_eq!(kept.check_failures, 1);

    // Fixed and checked again, all passed: done.
    tools
        .ok(
            "ledger",
            json!({ "action": "put", "entry_id": id, "entry": task("checking") }),
        )
        .await;
    let passed = check
        .ok(
            "check",
            json!({ "action": "record", "entry_id": id, "finished": true, "results": [
                { "index": 0, "state": "passed" },
                { "index": 1, "state": "passed" },
            ] }),
        )
        .await;
    assert_eq!(passed["task"]["status"], "done", "{passed}");

    // alice sends a checking task back with why; it is active once the agent took it.
    let other = put(&mut tools, task("checking")).await;
    let command = CommandBody::ReplyToTask {
        entry_id: herder_protocol::LedgerEntryId::new(&other),
        text: "The padding is still 12 pt.".into(),
        send_back: true,
    };
    let CommandResult::LedgerEntry { entry } =
        hub.client.send(HostId::new("hub"), command).await.unwrap()
    else {
        panic!("not a task");
    };
    assert_eq!(entry.spec.status, herder_protocol::LedgerStatus::Active);
    let id = entry.spec.from.last().unwrap().as_str().to_owned();
    let said = mac
        .until(&agent, |event| match &event.body {
            EventBody::ItemAdded { item } if item.id.as_str() == id => Some(item.body.clone()),
            _ => None,
        })
        .await;
    assert!(
        matches!(&said, ItemBody::UserMessage { text, .. }
            if text.ends_with("Sent back from checking: The padding is still 12 pt.")),
        "{said:?}"
    );
    // Only a checking task is sent back.
    let again = hub
        .client
        .send(
            HostId::new("hub"),
            CommandBody::ReplyToTask {
                entry_id: herder_protocol::LedgerEntryId::new(&other),
                text: "Again".into(),
                send_back: true,
            },
        )
        .await;
    assert!(again.is_err(), "{again:?}");
}

/// The permission mode `session` was created in.
async fn mode_of(daemon: &Daemon, session: &SessionId) -> PermissionMode {
    daemon
        .until(session, |event| match &event.body {
            EventBody::SessionCreated {
                permission_mode, ..
            } => Some(*permission_mode),
            _ => None,
        })
        .await
}

/// `session`'s tools, its CLI initialized.
async fn tools_of(daemon: &Daemon, session: &SessionId) -> Client {
    let mut tools = daemon.connect(session);
    tools
        .request("initialize", json!({ "protocolVersion": "2025-06-18" }))
        .await;
    tools
}

/// The work an owner's agent runs starts in its authority, full access, though the project's
/// default is ask, and so do the children of that work; a member's agent's work starts in the
/// project's default (`docs/specs/asks.md`, P45.2).
#[tokio::test(flavor = "multi_thread")]
async fn an_owners_agent_runs_its_work_in_full_access_and_a_members_in_the_projects_default() {
    let tmp = tempfile::tempdir().unwrap();
    let hub = Hub::start(&tmp.path().join("hub"), &["bob"]).await;
    let (alice, bob) = (hub.person("alice"), hub.person("bob"));
    let daemon = Daemon::start(
        &tmp.path().join("linux"),
        "linux",
        &["bob"],
        hub.host_config("linux"),
    )
    .await;
    let mut projects = daemon.sessions.project_list();
    projects[0].default_permission_mode = Some(PermissionMode::Ask);
    daemon.sessions.set_projects(&projects).await;
    hub.agents(true).await;

    // alice owns the machine: her agent's session and helper start in full access.
    let agent = daemon.agent(&alice).await;
    let mut tools = tools_of(&daemon, &agent).await;
    let started = tools
        .ok(
            "start_session",
            json!({ "project_id": project(), "goal": "Encode", "prompt": "Encode it." }),
        )
        .await;
    let big = SessionId::new(started["session_id"].as_str().unwrap());
    assert_eq!(mode_of(&daemon, &big).await, PermissionMode::FullAccess);
    let helper = tools
        .ok(
            "spawn",
            json!({ "task": "Fix", "prompt": "Fix it.", "project_id": project() }),
        )
        .await;
    let helper = SessionId::new(helper["child"].as_str().unwrap());
    assert_eq!(mode_of(&daemon, &helper).await, PermissionMode::FullAccess);

    // A child of that session defaults to its primary's mode.
    daemon
        .until(&big, |event| {
            matches!(event.body, EventBody::TurnCompleted { .. }).then_some(())
        })
        .await;
    let mut big_tools = tools_of(&daemon, &big).await;
    let child = big_tools
        .ok("spawn", json!({ "task": "Part", "prompt": "Do a part." }))
        .await;
    let child = SessionId::new(child["child"].as_str().unwrap());
    assert_eq!(mode_of(&daemon, &child).await, PermissionMode::FullAccess);

    // bob is a member: his agent's work keeps the project's default.
    let agent = daemon.agent(&bob).await;
    let mut tools = tools_of(&daemon, &agent).await;
    let started = tools
        .ok(
            "start_session",
            json!({ "project_id": project(), "goal": "Encode", "prompt": "Encode it." }),
        )
        .await;
    let session = SessionId::new(started["session_id"].as_str().unwrap());
    assert_eq!(mode_of(&daemon, &session).await, PermissionMode::Ask);
    let helper = tools
        .ok(
            "spawn",
            json!({ "task": "Fix", "prompt": "Fix it.", "project_id": project() }),
        )
        .await;
    let helper = SessionId::new(helper["child"].as_str().unwrap());
    assert_eq!(mode_of(&daemon, &helper).await, PermissionMode::Ask);
}

/// The item of `session`'s journal whose id is `id`, once there is one.
async fn item_of(daemon: &Daemon, session: &SessionId, id: &str) -> (Item, Option<UserId>) {
    daemon
        .until(session, |event| match &event.body {
            EventBody::ItemAdded { item } if item.id.as_str() == id => {
                Some((item.clone(), event.by.clone()))
            }
            _ => None,
        })
        .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_agent_replies_quoting_what_it_answers_and_a_reply_to_it_joins_its_task() {
    let tmp = tempfile::tempdir().unwrap();
    let (hub, alice, mac, agent) = with_agent(tmp.path()).await;
    let mut tools = mac.connect(&agent);
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    while hub.agent().await.session.map(|s| s.session_id) != Some(agent.clone()) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the hub never knew the agent"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // A message with two requests; its turn runs while the agent makes a task of each.
    let asked = "Hang: check why invites land in spam\nand upgrade Stripe to v15";
    write(&mac, &alice, &agent, asked).await;
    runs(&mac, &agent, asked).await;
    let message = message_id(&mac, &agent, asked).await;
    let stripe = put(
        &mut tools,
        json!({ "goal": "Upgrade Stripe", "status": "active" }),
    )
    .await;
    let invites = put(
        &mut tools,
        json!({ "goal": "Invites in spam", "status": "active" }),
    )
    .await;

    // A reply to a task answers the message it came from, quoting the words asked for.
    let answered = tools
        .ok(
            "reply",
            json!({ "text": "On it.", "task": stripe, "quote": " upgrade Stripe  to v15" }),
        )
        .await;
    assert_eq!(answered["message"], json!(message), "{answered}");
    assert_eq!(answered["quote"], "upgrade Stripe to v15", "{answered}");
    let on_it = answered["item_id"].as_str().unwrap().to_owned();
    let (item, by) = item_of(&mac, &agent, &on_it).await;
    assert_eq!(by, None);
    assert_eq!(
        item.body,
        ItemBody::AssistantMessage {
            text: "On it.".into()
        }
    );
    assert_eq!(
        item.reply_to,
        Some(Box::new(herder_protocol::ReplyTo {
            item_id: ItemId::new(&message),
            quote: Some("upgrade Stripe to v15".into()),
            task: Some(herder_protocol::LedgerEntryId::new(&stripe)),
        }))
    );
    let running = mac
        .journal(&agent)
        .await
        .iter()
        .rev()
        .find_map(|event| match &event.body {
            EventBody::TurnStarted { turn_id } => Some(turn_id.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(item.turn_id, running, "it is the running turn's");

    // Words the message does not hold fall back to its start; a message with two tasks names
    // neither.
    let checking = tools
        .ok(
            "reply",
            json!({ "text": "Checking.", "message": message, "quote": "downgrade Stripe" }),
        )
        .await;
    assert_eq!(checking["quote"], "Hang: check why invites land in spam");
    let (item, _) = item_of(&mac, &agent, checking["item_id"].as_str().unwrap()).await;
    let reply_to = item.reply_to.unwrap();
    assert_eq!(
        (reply_to.quote.as_deref(), reply_to.task),
        (Some("Hang: check why invites land in spam"), None)
    );

    // Unknown targets, both at once, and secrets are refused.
    let unknown = tools
        .fails("reply", json!({ "text": "Hm.", "task": "01J9NOSUCHTASK" }))
        .await;
    assert_eq!(unknown["code"], "not_found", "{unknown}");
    let unknown = tools
        .fails(
            "reply",
            json!({ "text": "Hm.", "message": "01J9NOSUCHMESSAGE" }),
        )
        .await;
    assert_eq!(unknown["code"], "not_found", "{unknown}");
    let on_the_agent = tools
        .fails("reply", json!({ "text": "Hm.", "message": on_it }))
        .await;
    assert_eq!(on_the_agent["code"], "not_found", "{on_the_agent}");
    let both = tools
        .fails(
            "reply",
            json!({ "text": "Hm.", "message": message, "task": invites }),
        )
        .await;
    assert_eq!(both["code"], "invalid_arguments", "{both}");
    let refused = tools
        .fails(
            "reply",
            json!({ "text": "ghp_abcdefghijklmnopqrstuvwxyz0123", "task": invites }),
        )
        .await;
    assert_eq!(refused["code"], "not_allowed", "{refused}");
    let stop = CommandBody::Interrupt {
        session_id: agent.clone(),
    };
    mac.sessions
        .handle(UserId::new(alice.as_str()), stop)
        .await
        .unwrap();
    finished(&mac, &agent, 2).await;
    // With no turn running, there is nothing to reply in.
    let idle = tools
        .fails("reply", json!({ "text": "Late.", "task": invites }))
        .await;
    assert_ne!(idle["code"], "not_found", "{idle}");

    // The person replies to the agent's reply about Stripe: the prompt quotes it, the agent
    // learns what was quoted, and the prompt joins that task.
    let reply = |item_id: &str, quote: Option<&str>| CommandBody::SendPrompt {
        session_id: agent.clone(),
        text: "Ship it.".into(),
        images: Vec::new(),
        files: Vec::new(),
        reply_to: Some(herder_protocol::ReplyTo {
            item_id: ItemId::new(item_id),
            quote: quote.map(str::to_owned),
            task: Some(herder_protocol::LedgerEntryId::new(&invites)),
        }),
    };
    let by = UserId::new(alice.as_str());
    mac.sessions
        .handle(by.clone(), reply(&on_it, Some("not said")))
        .await
        .unwrap();
    let shipped = message_id(&mac, &agent, "Ship it.").await;
    let (item, _) = item_of(&mac, &agent, &shipped).await;
    assert_eq!(
        item.reply_to,
        Some(Box::new(herder_protocol::ReplyTo {
            item_id: ItemId::new(&on_it),
            quote: Some("On it.".into()),
            task: Some(herder_protocol::LedgerEntryId::new(&stripe)),
        })),
        "the quote and the task are the daemon's"
    );
    mac.until(&agent, |event| match &event.body {
        EventBody::ItemAdded { item } => match &item.body {
            ItemBody::AssistantMessage { text }
                if text == "Done: (Replying to your message: \"On it.\")\n\nShip it." =>
            {
                Some(())
            }
            _ => None,
        },
        _ => None,
    })
    .await;
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    loop {
        let listed = tools.ok("ledger", json!({ "action": "list" })).await;
        let from = |id: &str| {
            listed["entries"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["entry_id"] == id)
                .unwrap()["from"]
                .clone()
        };
        assert_eq!(from(&invites), json!([message]), "{listed}");
        if from(&stripe) == json!([message, shipped]) {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the reply never joined its task: {listed}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    // A reply to a message the session does not hold is refused.
    let refused = mac
        .sessions
        .handle(by, reply("01J9NOSUCHMESSAGE", None))
        .await
        .unwrap_err();
    assert_eq!(
        refused.code,
        herder_protocol::ErrorCode::NotFound,
        "{refused:?}"
    );
    drop(hub);
}
