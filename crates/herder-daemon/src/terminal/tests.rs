//! Real shells on real pseudo-terminals, run as `/bin/sh` for a predictable prompt.

use std::time::Duration;

use herder_protocol::Role;

use super::*;

const TIMEOUT: Duration = Duration::from_secs(20);

struct Fixture {
    fanout: Arc<Fanout>,
    terminals: Terminals,
    /// An owner's connection, receiving terminal lists.
    lists: Arc<Outbox>,
    dir: tempfile::TempDir,
}

fn fixture() -> Fixture {
    let fanout = Arc::new(Fanout::default());
    let lists = Arc::new(Outbox::default());
    fanout.connect(&lists, Role::Owner);
    Fixture {
        terminals: Terminals::new(Arc::clone(&fanout), PathBuf::from("/bin/sh")),
        fanout,
        lists,
        dir: tempfile::tempdir().unwrap(),
    }
}

impl Fixture {
    fn open(&self, outbox: &Arc<Outbox>) -> TerminalId {
        self.terminals
            .open(SessionId::new("s1"), self.dir.path(), 80, 24, outbox)
            .unwrap()
    }

    async fn type_line(&self, terminal_id: &TerminalId, outbox: &Arc<Outbox>, line: &str) {
        let data = format!("{line}\n").into_bytes();
        self.terminals
            .input(terminal_id, outbox, data)
            .await
            .unwrap();
    }

    /// Waits for a terminal to close; returns its id and exit code.
    async fn next_closed(&self) -> (TerminalId, Option<i32>) {
        match next(&self.lists).await {
            ServerMessage::TerminalClosed {
                terminal_id,
                exit_code,
            } => (terminal_id, exit_code),
            other => panic!("expected a closed terminal, got {other:?}"),
        }
    }

    /// Waits for the next terminal list.
    async fn next_list(&self) -> Vec<Terminal> {
        match next(&self.lists).await {
            ServerMessage::Terminals { terminals } => terminals,
            other => panic!("expected a terminal list, got {other:?}"),
        }
    }
}

async fn next(outbox: &Outbox) -> ServerMessage {
    tokio::time::timeout(TIMEOUT, async {
        loop {
            if let Some(message) = outbox.pop() {
                return message;
            }
            outbox.ready().await;
        }
    })
    .await
    .expect("no message")
}

/// Collects terminal output on `outbox` until it contains `needle`; returns all of it.
async fn read_until(outbox: &Outbox, needle: &str) -> String {
    let mut seen = Vec::new();
    while !String::from_utf8_lossy(&seen).contains(needle) {
        match next(outbox).await {
            ServerMessage::TerminalOutput { data, .. } => seen.extend(data.0),
            other => panic!("expected terminal output, got {other:?}"),
        }
    }
    String::from_utf8_lossy(&seen).into_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reattached_client_gets_the_scrollback() {
    let f = fixture();
    let first = Arc::new(Outbox::default());
    let terminal_id = f.open(&first);
    // The command echoes as typed; only its output reads "hello".
    f.type_line(&terminal_id, &first, "printf 'he%s\\n' llo")
        .await;
    read_until(&first, "hello").await;
    f.terminals.detach(&terminal_id, &first).unwrap();
    // Whatever was queued before the detach, such as the next prompt, is not the point.
    while first.pop().is_some() {}

    let second = Arc::new(Outbox::default());
    f.terminals.attach(&terminal_id, &second).unwrap();
    let ServerMessage::TerminalOutput { data, .. } = next(&second).await else {
        panic!("expected the scrollback");
    };
    assert!(String::from_utf8_lossy(&data.0).contains("hello"));
    // The shell kept running while nobody was attached, and streams live again.
    f.type_line(&terminal_id, &second, "printf 'wor%s\\n' ld")
        .await;
    read_until(&second, "world").await;
    assert!(first.pop().is_none(), "a detached client got output");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shell_runs_in_the_worktree_with_xterm() {
    let f = fixture();
    let outbox = Arc::new(Outbox::default());
    let terminal_id = f.open(&outbox);
    f.type_line(&terminal_id, &outbox, "echo \"[$TERM:$(pwd)]\"")
        .await;
    let dir = f.dir.path().canonicalize().unwrap();
    read_until(&outbox, &format!("[xterm-256color:{}]", dir.display())).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn resize_changes_the_size_the_shell_sees() {
    let f = fixture();
    let outbox = Arc::new(Outbox::default());
    let terminal_id = f.open(&outbox);
    f.terminals.resize(&terminal_id, &outbox, 123, 45).unwrap();
    f.type_line(&terminal_id, &outbox, "stty size").await;
    read_until(&outbox, "45 123").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_attached_clients_type_or_resize() {
    let f = fixture();
    let attached = Arc::new(Outbox::default());
    let terminal_id = f.open(&attached);
    let stranger = Arc::new(Outbox::default());
    let err = f
        .terminals
        .input(&terminal_id, &stranger, b"x".to_vec())
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict);
    let err = f
        .terminals
        .resize(&terminal_id, &stranger, 1, 1)
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict);
    let err = f
        .terminals
        .resize(&terminal_id, &attached, 0, 1)
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    let missing = TerminalId::new("missing");
    let err = f.terminals.attach(&missing, &stranger).unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shell_exit_closes_the_terminal_and_updates_the_list() {
    let f = fixture();
    let outbox = Arc::new(Outbox::default());
    let terminal_id = f.open(&outbox);
    let opened = f.next_list().await;
    assert_eq!(
        opened,
        [Terminal {
            terminal_id: terminal_id.clone(),
            purpose: TerminalPurpose::Shell {
                session_id: SessionId::new("s1"),
            },
        }]
    );
    assert_eq!(f.terminals.list(), opened);
    f.type_line(&terminal_id, &outbox, "exit 3").await;
    assert_eq!(f.next_closed().await, (terminal_id.clone(), Some(3)));
    assert_eq!(f.next_list().await, []);
    assert!(f.terminals.list().is_empty());
    let err = f.terminals.attach(&terminal_id, &outbox).unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_background_job_does_not_keep_its_shell_s_terminal_open() {
    let f = fixture();
    let outbox = Arc::new(Outbox::default());
    let terminal_id = f.open(&outbox);
    f.next_list().await;
    // Outlives the shell, writing to the terminal all the while, then says so in a file.
    let survived = f.dir.path().join("survived");
    f.type_line(
        &terminal_id,
        &outbox,
        "(i=0; while [ $i -lt 25 ]; do echo job; i=$((i+1)); sleep 0.1; done; \
         touch survived; sleep 30) &",
    )
    .await;
    // The command echoes as typed; only its output reads "last words".
    let exited = std::time::Instant::now();
    f.type_line(&terminal_id, &outbox, "printf 'last %s\\n' words; exit 3")
        .await;
    assert_eq!(f.next_closed().await, (terminal_id.clone(), Some(3)));
    assert!(exited.elapsed() < Duration::from_secs(10), "not soon after");
    assert_eq!(f.next_list().await, []);
    read_until(&outbox, "last words").await;
    while outbox.pop().is_some() {}
    // The job runs on: closing the terminal did not stop it, and it no longer reaches clients.
    tokio::time::timeout(TIMEOUT, async {
        while !survived.exists() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the background job stopped");
    assert!(outbox.pop().is_none(), "output after the terminal closed");
}

#[tokio::test]
async fn an_exit_hook_s_line_comes_last_while_a_background_job_writes() {
    let f = fixture();
    let outbox = Arc::new(Outbox::default());
    let mut command = CommandBuilder::new("/bin/sh");
    command.args([
        "-c",
        "trap '' HUP; (i=0; while [ $i -lt 100 ]; do echo job; i=$((i+1)); sleep 0.05; done) & \
         exit 4",
    ]);
    f.terminals
        .open_install(
            Provider::Codex,
            command,
            80,
            24,
            &outbox,
            Box::new(|exit_code| format!("exited {exit_code:?}")),
        )
        .unwrap();
    f.next_list().await;
    assert_eq!(f.next_closed().await.1, Some(4));
    let output = read_until(&outbox, "exited Some(4)").await;
    // The job did write; macOS may cut it off as the shell exits.
    if cfg!(target_os = "linux") {
        assert!(output.contains("job\r\n"), "{output:?}");
    }
    assert!(output.ends_with("exited Some(4)"), "{output:?}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(outbox.pop().is_none(), "output after the last line");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archiving_a_session_closes_its_terminals() {
    let f = fixture();
    let outbox = Arc::new(Outbox::default());
    let terminal_id = f.open(&outbox);
    f.next_list().await;
    let sink = KillOnArchive {
        next: Arc::clone(&f.fanout) as Arc<dyn EventSink>,
        terminals: f.terminals.clone(),
    };
    let status = |status| Event {
        session_id: SessionId::new("s1"),
        seq: 2,
        at: jiff::Timestamp::UNIX_EPOCH,
        by: None,
        body: EventBody::SessionStatusChanged {
            status,
            retry_at: None,
        },
    };
    sink.event(&status(SessionStatus::Idle));
    assert_eq!(f.terminals.list().len(), 1);
    sink.event(&status(SessionStatus::Archived));
    // The hang-up kills the shell: a signal, not an exit code.
    assert_eq!(f.next_closed().await, (terminal_id, None));
    assert_eq!(f.next_list().await, []);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_that_falls_behind_is_let_go() {
    let f = fixture();
    let slow = Arc::new(Outbox::default());
    let terminal_id = f.open(&slow);
    let fast = Arc::new(Outbox::default());
    f.terminals.attach(&terminal_id, &fast).unwrap();
    let term = f.terminals.get(&terminal_id).unwrap();
    // `slow` never reads; `fast` keeps up.
    for _ in 0..=crate::fanout::TERMINAL_BACKLOG {
        term.publish(&terminal_id, b"x");
        while fast.pop().is_some() {}
    }
    assert_eq!(slow.state(), crate::fanout::OutboxState::Overflowed);
    let output = lock(&term.output);
    assert!(!output.is_attached(&slow));
    assert!(output.is_attached(&fast));
}

#[test]
fn scrollback_keeps_only_the_latest_bytes() {
    let mut scrollback = VecDeque::new();
    keep(&mut scrollback, &vec![b'a'; SCROLLBACK]);
    keep(&mut scrollback, b"tail");
    assert_eq!(scrollback.len(), SCROLLBACK);
    assert!(scrollback.iter().rev().take(5).eq(b"liata".iter()));
}

#[tokio::test]
async fn a_login_is_hung_up_once_it_has_logged_in() {
    let f = fixture();
    let outbox = Arc::new(Outbox::default());
    let (ended, exit) = std::sync::mpsc::channel();
    let mut command = CommandBuilder::new("/bin/sh");
    command.args(["-c", "sleep 60"]);
    let terminal_id = f
        .terminals
        .open_login(
            AccountId::new("claude-2"),
            command,
            80,
            24,
            &outbox,
            LoginHooks {
                done: Box::new(|| true),
                on_exit: Box::new(move |exit_code| {
                    let _ = ended.send(exit_code);
                    String::new()
                }),
            },
        )
        .unwrap();
    assert_eq!(f.next_list().await.len(), 1);
    let (closed, exit_code) = tokio::time::timeout(TIMEOUT, f.next_closed())
        .await
        .unwrap();
    assert_eq!(closed, terminal_id);
    // Hung up, not exited: the account is added by its status check, not the exit code.
    assert_eq!(exit_code, None);
    assert_eq!(exit.recv_timeout(TIMEOUT).unwrap(), None);
}

#[tokio::test]
async fn closing_a_login_hangs_it_up_and_runs_its_exit() {
    let f = fixture();
    let outbox = Arc::new(Outbox::default());
    let (ended, exit) = std::sync::mpsc::channel();
    let mut command = CommandBuilder::new("/bin/sh");
    command.args(["-c", "sleep 60"]);
    let terminal_id = f
        .terminals
        .open_login(
            AccountId::new("claude-2"),
            command,
            80,
            24,
            &outbox,
            LoginHooks {
                done: Box::new(|| false),
                on_exit: Box::new(move |exit_code| {
                    let _ = ended.send(exit_code);
                    String::new()
                }),
            },
        )
        .unwrap();
    assert_eq!(f.next_list().await.len(), 1);
    // Any owner may close it, attached or not.
    f.terminals.detach(&terminal_id, &outbox).unwrap();
    f.terminals.close(&terminal_id).unwrap();
    assert_eq!(f.next_closed().await, (terminal_id.clone(), None));
    assert_eq!(f.next_list().await, []);
    // The login's cleanup runs as for any other end.
    assert_eq!(exit.recv_timeout(TIMEOUT).unwrap(), None);
    let err = f.terminals.close(&terminal_id).unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn an_install_prints_its_command_before_its_output() {
    let f = fixture();
    let outbox = Arc::new(Outbox::default());
    let mut command = CommandBuilder::new("/bin/sh");
    command.args(["-c", "echo \"it's installing\"; exit 1"]);
    f.terminals
        .open_install(
            Provider::Codex,
            command,
            80,
            24,
            &outbox,
            Box::new(|_| String::new()),
        )
        .unwrap();
    let output = read_until(&outbox, "it's installing\r\n").await;
    assert!(
        output.starts_with("$ /bin/sh -c 'echo \"it'\\''s installing\"; exit 1'\r\n"),
        "{output:?}"
    );
}

#[tokio::test]
async fn an_exit_hook_can_spawn_on_the_runtime() {
    let f = fixture();
    let outbox = Arc::new(Outbox::default());
    let mut command = CommandBuilder::new("/bin/sh");
    command.args(["-c", "exit 0"]);
    let (spawned, done) = tokio::sync::oneshot::channel();
    f.terminals
        .open_install(
            Provider::Codex,
            command,
            80,
            24,
            &outbox,
            // As a login's adds its account, which pulls the skill library in the background.
            Box::new(move |_| {
                tokio::spawn(async move { spawned.send(()) });
                String::new()
            }),
        )
        .unwrap();
    tokio::time::timeout(TIMEOUT, done).await.unwrap().unwrap();
}

#[test]
fn a_command_line_quotes_what_the_shell_would_split() {
    let argv =
        ["npm", "install", "-g", "@openai/codex@latest", "a b", ""].map(std::ffi::OsString::from);
    assert_eq!(
        command_line(&argv),
        "npm install -g @openai/codex@latest 'a b' ''"
    );
}
