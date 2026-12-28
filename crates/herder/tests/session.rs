//! `herder session` as a script drives it: the real binary against a daemon in this process
//! whose sessions run the fake adapter on a script in `fixtures`, signed in through
//! `herder login` as its owner's app approves it, every answer read as JSON.

use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use herder_adapters::fake::FakeAdapter;
use herder_client_core::LoginUri;
use herder_daemon::auth::Auth;
use herder_daemon::auth::authenticator;
use herder_daemon::login::Logins;
use herder_daemon::session::{AccountConfig, Accounts, Adapters, SessionManager, Setup};
use herder_daemon::terminal::Terminals;
use herder_daemon::worktree::Worktrees;
use herder_daemon::ws::{Host, Identity, Server, Tls};
use herder_daemon::{Fanout, session};
use herder_protocol::{AccountId, HostId, Provider, Role, TurnId};
use herder_store::Store;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

const TIMEOUT: Duration = Duration::from_secs(30);

/// A daemon running in this process, owned by the person `tomas`.
struct Daemon {
    auth: Arc<Auth>,
    /// The owner's app, which approves logins.
    owner: Identity,
    address: String,
    fingerprint: String,
}

/// Starts a daemon on `dir` with one fake account, `work`.
async fn daemon(dir: &Path, shutdown: CancellationToken) -> Daemon {
    daemon_with_switches(dir, shutdown, false).await
}

async fn daemon_with_switches(dir: &Path, shutdown: CancellationToken, switching: bool) -> Daemon {
    daemon_playing(dir, shutdown, switching, "session.jsonl").await
}

/// Starts a daemon whose sessions play `script`; with `switching`, also a second fake account
/// and a Codex one.
async fn daemon_playing(
    dir: &Path,
    shutdown: CancellationToken,
    switching: bool,
    script: &str,
) -> Daemon {
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(script);
    std::fs::create_dir_all(dir.join("tls")).unwrap();
    let tls = Tls::load_or_create(&dir.join("tls"), "test-host").unwrap();
    let auth = Arc::new(Auth::open(dir).unwrap());
    let (_, owner) = authenticator::enroll(&auth, "tomas", Role::Owner, "fp-owner-app");
    let fanout = Arc::new(Fanout::default());
    let fake = Provider::Other("fake".into());
    let mut adapters = Adapters::new();
    adapters.register(fake.clone(), Arc::new(FakeAdapter::new(script.clone())));
    let mut accounts = Accounts::from([(
        AccountId::new("work"),
        AccountConfig {
            provider: fake.clone(),
            label: "Work".into(),
            config_dir: Some(dir.join("account")),
            fallback: false,
            endpoint: None,
        },
    )]);
    if switching {
        adapters.register(Provider::Codex, Arc::new(FakeAdapter::new(script)));
        for (id, provider) in [("backup", fake.clone()), ("codex", Provider::Codex)] {
            accounts.insert(
                AccountId::new(id),
                AccountConfig {
                    provider,
                    label: id.into(),
                    config_dir: Some(dir.join(id)),
                    fallback: false,
                    endpoint: None,
                },
            );
        }
    }
    let turns = AtomicU64::new(0);
    let setup = Setup {
        store: Store::open(dir.join("herder.db")).unwrap(),
        adapters,
        accounts,
        sink: Arc::clone(&fanout) as Arc<dyn session::EventSink>,
        turn_ids: Box::new(move || {
            TurnId::new(format!("turn-{}", turns.fetch_add(1, Ordering::SeqCst) + 1))
        }),
        worktrees: Worktrees::new(dir.join("worktrees")),
        attachments: dir.join("attachments"),
        chats: dir.join("chats"),
    };
    let sessions = SessionManager::open(setup, shutdown.clone()).await.unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let daemon = Daemon {
        auth: Arc::clone(&auth),
        owner,
        address: listener.local_addr().unwrap().to_string(),
        fingerprint: tls.fingerprint().to_owned(),
    };
    let host = Host {
        id: HostId::new("host-1"),
        name: "test-host".into(),
    };
    let terminals = Terminals::new(Arc::clone(&fanout), PathBuf::from("/bin/sh"));
    let server = Server::new(
        tls,
        auth,
        fanout,
        sessions,
        terminals,
        Logins::default(),
        host,
    );
    tokio::spawn(server.run(vec![listener], shutdown));
    daemon
}

/// Signs the terminal of the profile in `home` in to `daemon`: `herder login`, approved by the
/// owner's app with the code it shows.
async fn log_in(home: &Path, daemon: &Daemon) {
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_herder"))
        .args([
            "login",
            &daemon.address,
            "--fingerprint",
            &daemon.fingerprint,
        ])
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
    daemon
        .auth
        .approve_login(&daemon.owner, &code, None)
        .unwrap();
    while lines.next_line().await.unwrap().is_some() {}
    let status = tokio::time::timeout(TIMEOUT, child.wait()).await.unwrap();
    assert!(status.unwrap().success());
}

/// A git repository with one commit.
fn repo(dir: &Path) -> String {
    std::fs::create_dir(dir).unwrap();
    for args in [
        &["init", "--quiet", "--initial-branch=main"][..],
        &["commit", "--quiet", "--allow-empty", "-m", "init"],
    ] {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
            .args(args)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .status()
            .unwrap();
        assert!(status.success());
    }
    dir.to_str().unwrap().to_owned()
}

/// Runs the herder binary on the profile in `home` with `stdin` piped in.
async fn herder(home: &Path, args: &[&str], stdin: &str) -> Output {
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_herder"))
        .args(args)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(stdin.as_bytes()).await.unwrap();
    drop(input);
    tokio::time::timeout(TIMEOUT, child.wait_with_output())
        .await
        .unwrap_or_else(|_| panic!("herder {args:?} did not finish"))
        .unwrap()
}

/// Runs `herder session <args> --json`, expects exit `code` and parses what it printed.
async fn session(home: &Path, args: &[&str], stdin: &str, code: i32) -> Value {
    let args = [&["session"], args, &["--json"]].concat();
    let output = herder(home, &args, stdin).await;
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        output.status.code(),
        Some(code),
        "herder {args:?}: {stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_str(&stdout).unwrap_or_else(|err| panic!("{err}: {stdout:?}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_script_runs_a_session_from_new_to_archive() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let shutdown = CancellationToken::new();
    let daemon = daemon(&tmp.path().join("daemon"), shutdown.clone()).await;
    let repo = repo(&tmp.path().join("repo"));

    log_in(&home, &daemon).await;

    // New, with the prompt on stdin; the only machine and the only account are the defaults.
    let created = session(&home, &["new", "--repo", &repo], "Say hello.\n", 0).await;
    let id = created["session_id"].as_str().unwrap().to_owned();
    let done = session(&home, &["wait", &id], "", 0).await;
    assert_eq!(done["status"], "idle");
    assert_eq!(done["last_message"], "Hello, world.");
    assert_eq!(done["account_id"], "work");

    // Send; the turn is slow to start, so a short wait times out while it runs.
    let sent = session(&home, &["send", &id], "Run the tests.", 0).await;
    assert_eq!(sent["session_id"], id.as_str());
    let running = session(&home, &["wait", &id, "--timeout", "1"], "", 4).await;
    assert_eq!(running["status"], "running");
    assert_eq!(
        running["last_message"], "Hello, world.",
        "the new turn has not started"
    );

    // It stops on an approval, which a scripted answer allows.
    let asks = session(&home, &["wait", &id], "", 2).await;
    assert_eq!(asks["status"], "needs_you");
    assert_eq!(
        asks["approvals"],
        json!([{"approval_id": "approval-1", "summary": "Run cargo test", "routed_to": "user"}])
    );
    session(&home, &["send", &id, "--approve", "approval-1"], "", 0).await;
    let done = session(&home, &["wait", &id], "", 0).await;
    assert_eq!(done["last_message"], "All tests pass.");
    assert_eq!(done["approvals"], json!([]));

    // Status and list agree, with the session's branch and linked pull requests.
    let status = session(&home, &["status", &id, "--machine", "test-host"], "", 0).await;
    assert_eq!(status["repo"], repo.as_str());
    assert_eq!(status["model"], "fake-model-1");
    assert_eq!(status["prs"], json!([]));
    let list = session(&home, &["list"], "", 0).await;
    assert_eq!(list, json!([status]));

    session(&home, &["archive", &id], "", 0).await;
    let archived = session(&home, &["status", &id], "", 0).await;
    assert_eq!(archived["status"], "archived");
    session(&home, &["unarchive", &id], "", 0).await;
    let back = session(&home, &["status", &id], "", 0).await;
    assert_eq!(back["status"], "idle");
    session(&home, &["archive", &id], "", 0).await;

    // By provider, without a prompt, on its account with the most room: the only one here.
    let created = session(
        &home,
        &["new", "--repo", &repo, "--provider", "fake"],
        "",
        0,
    )
    .await;
    let by_provider = created["session_id"].as_str().unwrap().to_owned();
    let status = session(&home, &["status", &by_provider], "", 0).await;
    assert_eq!(status["account_id"], "work");
    session(&home, &["archive", &by_provider], "", 0).await;

    // A chat, about no project, in a folder of its own on the only account.
    let created = session(&home, &["new", "--chat"], "", 0).await;
    let chat = created["session_id"].as_str().unwrap().to_owned();
    let status = session(&home, &["status", &chat], "", 0).await;
    assert_eq!(status["account_id"], "work");
    let folder = status["repo"].as_str().unwrap();
    assert!(
        Path::new(folder).starts_with(tmp.path().join("daemon/chats")),
        "{folder}"
    );
    session(&home, &["archive", &chat], "", 0).await;

    // Failures exit 1 with a reason; a wait on an archived session is one.
    let unknown = herder(&home, &["session", "status", "nope"], "").await;
    assert_eq!(unknown.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("no session nope"));
    let wait = herder(&home, &["session", "wait", &id], "").await;
    assert_eq!(wait.status.code(), Some(1), "{wait:?}");
    let usage = herder(&home, &["session", "wait"], "").await;
    assert_eq!(usage.status.code(), Some(64));

    shutdown.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn wait_returns_needs_you_when_the_sessions_account_needs_logging_in() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let shutdown = CancellationToken::new();
    let dir = tmp.path().join("daemon");
    let daemon = daemon_playing(&dir, shutdown.clone(), false, "signed_out.jsonl").await;
    let repo = repo(&tmp.path().join("repo"));
    log_in(&home, &daemon).await;

    let created = session(&home, &["new", "--repo", &repo], "Say hello.\n", 0).await;
    let id = created["session_id"].as_str().unwrap().to_owned();
    let held = session(&home, &["wait", &id], "", 2).await;
    assert_eq!(held["status"], "needs_login");
    shutdown.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn session_switch_uses_account_provider_model_and_mode_commands() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let shutdown = CancellationToken::new();
    let daemon = daemon_with_switches(&tmp.path().join("daemon"), shutdown.clone(), true).await;
    let repo = repo(&tmp.path().join("repo"));
    log_in(&home, &daemon).await;
    let created = session(&home, &["new", "--repo", &repo, "--account", "Work"], "", 0).await;
    let id = created["session_id"].as_str().unwrap();
    session(
        &home,
        &["switch", id, "--account", "backup", "--model", "opus"],
        "",
        0,
    )
    .await;
    let view = session(&home, &["status", id], "", 0).await;
    assert_eq!(view["account_id"], "backup");
    assert_eq!(view["model"], "opus");
    session(
        &home,
        &["switch", id, "--provider", "codex", "--model", "gpt-test"],
        "",
        0,
    )
    .await;
    let view = session(&home, &["status", id], "", 0).await;
    assert_eq!(view["account_id"], "codex");
    assert_eq!(view["provider"], "codex");
    assert_eq!(view["model"], "gpt-test");
    session(&home, &["switch", id, "--model", "next-model"], "", 0).await;
    assert_eq!(
        session(&home, &["status", id], "", 0).await["model"],
        "next-model"
    );
    session(&home, &["switch", id, "--mode", "auto-edit"], "", 0).await;
    let view = session(&home, &["status", id], "", 0).await;
    assert_eq!(view["permission_mode"], "auto_edit");
    assert_eq!(view["model"], "next-model");
    let missing = herder(&home, &["session", "switch", id], "").await;
    assert_eq!(missing.status.code(), Some(64));
    let mismatch = herder(
        &home,
        &[
            "session",
            "switch",
            id,
            "--account",
            "backup",
            "--provider",
            "codex",
        ],
        "",
    )
    .await;
    assert_eq!(mismatch.status.code(), Some(1));
    assert_eq!(
        session(&home, &["status", id], "", 0).await["account_id"],
        "codex"
    );
    shutdown.cancel();
}
