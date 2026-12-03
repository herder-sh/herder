//! A made-up fleet and session for the session view's tests, and the screenshots in the PR
//! and docs, rendered from the real window over the demo fleet the Mac app offers:
//! `cargo test -p herder-gtk screenshots -- --ignored` with a display (broadway or a
//! headless X server) writes them to `docs/screenshots/p8-8/`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::{glib, graphene};
use herder_client_core::{Machine, SessionUpdate};
use herder_protocol::{
    Account, AccountId, ApprovalId, Attachment, AttachmentId, CiStatus, Event, EventBody, Item,
    ItemBody, ItemId, Mergeable, PermissionMode, PrState, Provider, PullRequest, QuestionId,
    ReviewStatus, Route, SessionHead, SessionId, SessionStatus, Timestamp, TurnId, UsageWindow,
    UserId,
};
use serde_json::json;

use crate::lists::SessionKey;
use crate::lists::tests::{created, head, machine, pr};
use crate::window::MainWindow;

/// The `images` moment's prompt's images: two the machine has, one it does not.
pub const IMAGE_WIDE: &str = "01JIMAGEWIDE";
pub const IMAGE_NARROW: &str = "01JIMAGENARROW";
pub const IMAGE_GONE: &str = "01JIMAGEGONE";

/// Runs the main loop for `time`, so the window lays out and draws.
pub fn settle(time: Duration) {
    let context = glib::MainContext::default();
    let end = Instant::now() + time;
    while Instant::now() < end {
        while context.iteration(false) {}
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn usage(window: &str, percent: f64) -> UsageWindow {
    UsageWindow {
        window: window.to_owned(),
        used_percent: percent,
        resets_at: None,
    }
}

fn account(id: &str, provider: Provider, label: &str, usage: Vec<UsageWindow>) -> Account {
    serde_json::from_value(json!({
        "account_id": AccountId::new(id),
        "provider": provider,
        "label": label,
        "usage": usage,
    }))
    .expect("an account")
}

/// `box` with the api session and its task, and a second project.
pub fn machines(status: SessionStatus) -> Vec<Machine> {
    let api = SessionHead {
        status,
        children_need_you: 0,
        ..head("s-api", Some("github.com/acme/app"))
    };
    let tests = SessionHead {
        status: SessionStatus::Running,
        parent: Some(SessionId::new("s-api")),
        task: Some("write the tests".to_owned()),
        ..head("s-tests", Some("github.com/acme/app"))
    };
    let login = SessionHead {
        status: SessionStatus::Idle,
        ..head("s-login", Some("github.com/acme/app"))
    };
    let docs = SessionHead {
        status: SessionStatus::Running,
        ..head("s-docs", Some("github.com/acme/site"))
    };
    let mut fleet = machine("h1", "box", vec![api, tests, login, docs]);
    fleet.accounts = vec![
        account(
            "claude-main",
            Provider::Claude,
            "Claude (work)",
            vec![usage("five_hour", 38.0), usage("seven_day", 12.0)],
        ),
        account(
            "claude-alt",
            Provider::Claude,
            "Claude (personal)",
            vec![usage("five_hour", 4.0)],
        ),
        account(
            "codex-work",
            Provider::Codex,
            "Codex",
            vec![usage("daily", 91.0)],
        ),
    ];
    vec![fleet]
}

/// Events with their times: `ago` seconds before now.
fn timed(bodies: Vec<(i64, Option<&str>, EventBody)>) -> Vec<Event> {
    let now = Timestamp::now().as_second();
    bodies
        .into_iter()
        .zip(1..)
        .map(|((ago, by, body), seq)| Event {
            session_id: SessionId::new("s-api"),
            seq,
            at: Timestamp::from_second(now - ago).unwrap_or(Timestamp::UNIX_EPOCH),
            by: by.map(UserId::new),
            body,
        })
        .collect()
}

fn item(id: &str, turn: &str, body: ItemBody) -> EventBody {
    EventBody::ItemAdded {
        item: Item {
            agent_message: None,
            follow_up: None,
            parent_call_id: None,
            id: ItemId::new(id),
            turn_id: TurnId::new(turn),
            body,
        },
    }
}

fn result(id: &str, call: &str, output: &str) -> EventBody {
    item(
        id,
        "t1",
        ItemBody::ToolResult {
            call_id: ItemId::new(call),
            output: output.to_owned(),
            is_error: false,
        },
    )
}

/// The first turn of the api session: a health endpoint, as the TUI's screenshots show it.
fn first_turn() -> Vec<(i64, Option<&'static str>, EventBody)> {
    let wt = "/home/dev/.herder/worktrees/api";
    let mut created = created("/home/dev/src/app", "herder/api");
    if let EventBody::SessionCreated {
        worktree, model, ..
    } = &mut created
    {
        *worktree = wt.to_owned();
        *model = "claude-opus-4".to_owned();
    }
    vec![
        (300, None, created),
        (290, None, EventBody::TurnStarted { turn_id: TurnId::new("t1") }),
        (290, Some("dev"), item("u1", "t1", ItemBody::UserMessage {
            text: "Add a health endpoint and test it.".to_owned(),
            attachments: Vec::new(),
        })),
        (288, None, item("r1", "t1", ItemBody::Reasoning {
            text: "Where the router lives: src/api.rs builds it with Router::new.\nA GET /health returning the build version is enough for the load balancer.".to_owned(),
        })),
        (285, None, item("c1", "t1", ItemBody::ToolCall {
            name: "Read".to_owned(),
            input: json!({"file_path": format!("{wt}/src/api.rs")}),
        })),
        (285, None, result("c1r", "c1", "pub fn router() -> Router { … }")),
        (283, None, item("c2", "t1", ItemBody::ToolCall {
            name: "Grep".to_owned(),
            input: json!({"pattern": "Router::new", "path": format!("{wt}/src")}),
        })),
        (283, None, result("c2r", "c2", "Found 3 files\nsrc/api.rs\nsrc/main.rs\nsrc/admin.rs")),
        (270, None, item("c3", "t1", ItemBody::ToolCall {
            name: "Edit".to_owned(),
            input: json!({
                "file_path": format!("{wt}/src/api.rs"),
                "old_string": "pub fn router() -> Router {\n    Router::new()\n        .route(\"/\", get(index))\n}\n",
                "new_string": "pub fn router() -> Router {\n    Router::new()\n        .route(\"/\", get(index))\n        .route(\"/health\", get(health))\n}\n\n/// 200 with the build version, for load balancers.\nasync fn health() -> &'static str {\n    env!(\"CARGO_PKG_VERSION\")\n}\n",
            }),
        })),
        (269, None, result("c3r", "c3", "ok")),
        (240, None, item("c4", "t1", ItemBody::ToolCall {
            name: "Bash".to_owned(),
            input: json!({"command": "cargo test --workspace", "description": "Run the tests"}),
        })),
        (220, None, result("c4r", "c4", "running 12 tests\ntest api::index ... ok\ntest api::health ... ok\ntest admin::login ... ok\ntest admin::logout ... ok\ntest db::migrate ... ok\ntest db::pool ... ok\ntest db::seed ... ok\ntest jobs::queue ... ok\ntest jobs::retry ... ok\ntest jobs::cancel ... ok\ntest web::assets ... ok\ntest web::routes ... ok\n\ntest result: ok. 12 passed; 0 failed")),
        (215, None, item("c5", "t1", ItemBody::ToolCall {
            name: "TodoWrite".to_owned(),
            input: json!({"todos": [
                {"content": "Add the route", "status": "completed"},
                {"content": "Test it", "status": "completed"},
                {"content": "Document it", "status": "in_progress"},
                {"content": "Open a PR", "status": "pending"},
            ]}),
        })),
        (215, None, result("c5r", "c5", "ok")),
        (210, None, EventBody::ChildSpawned {
            child_session_id: SessionId::new("s-tests"),
            host_id: None,
            task: "write the tests".to_owned(),
        }),
        (200, None, item("a1", "t1", ItemBody::AssistantMessage {
            text: "I added `GET /health`; it returns **200** with the build version so load balancers can probe it.\n\n- one route in `src/api.rs`\n- one test, in a child session".to_owned(),
        })),
        (198, None, EventBody::TurnCompleted { turn_id: TurnId::new("t1"), usage: None }),
        (150, None, EventBody::PrLinked {
            pr: PullRequest {
                title: "Add a health endpoint".to_owned(),
                head_branch: Some("herder/api".to_owned()),
                review: ReviewStatus::Required,
                ..pr(12, PrState::Open, CiStatus::Passing)
            },
        }),
        (120, None, EventBody::PrLinked {
            pr: PullRequest {
                title: "Document the health endpoint".to_owned(),
                head_branch: Some("herder/api-docs".to_owned()),
                mergeable: Mergeable::Unknown,
                ..pr(9, PrState::Draft, CiStatus::Pending)
            },
        }),
    ]
}

/// A question long enough to scroll in its pinned card, its choices described under it.
pub const LONG_QUESTION: &str = "The Watch app can talk to the daemon through the iPhone app \
(WatchConnectivity), with no server or protocol changes. Notifications and the widget need an \
Apple push relay on the hub, which is its own piece of work, and a complication needs the \
timeline the widget already builds. Recording on the Watch and sending the audio to the phone \
works offline, but transcribing it there needs the phone in reach.

The relay and push would each take a week; the standalone app needs the hub reachable from \
the internet, which most homelabs are not, and its own login on the Watch.

Which should the first version ship?

- **Phone relay only (Recommended)**: Ship the voice session through the phone; no hub work
- **Phone relay and push**: Also build the push relay, so the Watch wakes on a question
- **Standalone Watch app**: The Watch talks to the hub over Wi-Fi or cellular itself
- **Mock only**: A clickable mock in the Mac app, to decide before building anything";

/// The api session at one of the moments the screenshots show.
pub fn moment(name: &str) -> (SessionStatus, SessionUpdate) {
    let mut bodies = first_turn();
    let mut streaming = Vec::new();
    let status = match name {
        "chat" => {
            bodies.push((
                40,
                None,
                EventBody::TurnStarted {
                    turn_id: TurnId::new("t2"),
                },
            ));
            bodies.push((
                40,
                Some("dev"),
                item(
                    "u2",
                    "t2",
                    ItemBody::UserMessage {
                        text: "Good. Now document the endpoint in the README.".to_owned(),
                        attachments: Vec::new(),
                    },
                ),
            ));
            streaming.push(Item {
                agent_message: None,
                follow_up: None,
                parent_call_id: None,
                id: ItemId::new("a2"),
                turn_id: TurnId::new("t2"),
                body: ItemBody::AssistantMessage {
                    text: "Adding a **Health checks** section to `README.md`, after".to_owned(),
                },
            });
            SessionStatus::Running
        }
        "approval" => {
            bodies.push((
                40,
                None,
                EventBody::TurnStarted {
                    turn_id: TurnId::new("t2"),
                },
            ));
            bodies.push((
                40,
                Some("dev"),
                item(
                    "u2",
                    "t2",
                    ItemBody::UserMessage {
                        text: "Good. Now remove the old target directory.".to_owned(),
                        attachments: Vec::new(),
                    },
                ),
            ));
            bodies.push((14, None, item("c6", "t2", ItemBody::ToolCall {
                name: "Bash".to_owned(),
                input: json!({"command": "rm -rf target/", "description": "Remove the old build output"}),
            })));
            bodies.push((
                12,
                None,
                EventBody::ApprovalRequested {
                    approval_id: ApprovalId::new("ap1"),
                    turn_id: TurnId::new("t2"),
                    tool_call_id: ItemId::new("c6"),
                    summary: "Remove the old build output".to_owned(),
                    routed_to: Route::User,
                    secret: None,
                    secret_request: None,
                    reason: None,
                },
            ));
            SessionStatus::NeedsYou
        }
        "question" => {
            bodies.push((
                60,
                None,
                EventBody::TurnStarted {
                    turn_id: TurnId::new("t2"),
                },
            ));
            bodies.push((
                60,
                Some("dev"),
                item(
                    "u2",
                    "t2",
                    ItemBody::UserMessage {
                        text: "Document the endpoint too.".to_owned(),
                        attachments: Vec::new(),
                    },
                ),
            ));
            bodies.push((
                30,
                None,
                EventBody::QuestionAsked {
                    question_id: QuestionId::new("q1"),
                    turn_id: TurnId::new("t2"),
                    text: "Which heading level should the API page use?".to_owned(),
                    choices: vec![
                        "h2 under Reference".to_owned(),
                        "h1, its own page".to_owned(),
                    ],
                    routed_to: Route::User,
                    multi_select: false,
                    reason: None,
                },
            ));
            SessionStatus::NeedsYou
        }
        "long-question" => {
            bodies.push((
                40,
                None,
                EventBody::TurnStarted {
                    turn_id: TurnId::new("t2"),
                },
            ));
            bodies.push((
                30,
                None,
                EventBody::QuestionAsked {
                    question_id: QuestionId::new("q1"),
                    turn_id: TurnId::new("t2"),
                    text: LONG_QUESTION.to_owned(),
                    choices: vec![
                        "Phone relay only (Recommended)".to_owned(),
                        "Phone relay and push".to_owned(),
                        "Standalone Watch app".to_owned(),
                        "Mock only".to_owned(),
                    ],
                    routed_to: Route::User,
                    multi_select: false,
                    reason: None,
                },
            ));
            SessionStatus::NeedsYou
        }
        "images" => {
            bodies.push((
                60,
                None,
                EventBody::TurnStarted {
                    turn_id: TurnId::new("t2"),
                },
            ));
            let attachment = |id: &str, media_type: &str| Attachment {
                attachment_id: AttachmentId::new(id),
                media_type: media_type.to_owned(),
                name: None,
                size: 0,
            };
            bodies.push((
                60,
                Some("dev"),
                item(
                    "u2",
                    "t2",
                    ItemBody::UserMessage {
                        text: "The PR list looks off next to the chat: compare the two. Match \
                               the chat's spacing."
                            .to_owned(),
                        attachments: vec![
                            attachment(IMAGE_WIDE, "image/png"),
                            attachment(IMAGE_NARROW, "image/png"),
                            attachment(IMAGE_GONE, "image/jpeg"),
                        ],
                    },
                ),
            ));
            bodies.push((20, None, item("a2", "t2", ItemBody::AssistantMessage {
                text: "The list's rows pad 9 px where the chat's cards pad 10, and its headings sit 3 px higher. I aligned both to the chat's 6 px grid.".to_owned(),
            })));
            bodies.push((
                18,
                None,
                EventBody::TurnCompleted {
                    turn_id: TurnId::new("t2"),
                    usage: None,
                },
            ));
            SessionStatus::Idle
        }
        "switched" => {
            bodies.push((
                90,
                Some("dev"),
                EventBody::PermissionModeChanged {
                    mode: PermissionMode::AutoEdit,
                },
            ));
            bodies.push((
                80,
                Some("dev"),
                EventBody::ProviderSwitched {
                    provider: Provider::Codex,
                    account_id: AccountId::new("codex-work"),
                    model: "gpt-5-codex".to_owned(),
                },
            ));
            SessionStatus::Idle
        }
        _ => SessionStatus::Idle,
    };
    (
        status,
        SessionUpdate {
            events: timed(bodies),
            streaming,
        },
    )
}

/// Renders `widget` as it is drawn now to `path`, at twice its size.
pub fn capture(widget: &impl IsA<gtk::Widget>, path: &Path) {
    let widget = widget.as_ref();
    let (width, height) = (widget.width() as f32, widget.height() as f32);
    let paintable = gtk::WidgetPaintable::new(Some(widget));
    // A widget has something to paint once a frame drew it, which a display without a
    // client may hold back: ask for frames until one comes.
    let mut tries = 0;
    let node = loop {
        let snapshot = gtk::Snapshot::new();
        snapshot.scale(2.0, 2.0);
        paintable.snapshot(&snapshot, f64::from(width), f64::from(height));
        if let Some(node) = snapshot.to_node() {
            break node;
        }
        tries += 1;
        assert!(tries < 50, "the widget never draws");
        widget.queue_draw();
        settle(Duration::from_millis(100));
    };
    let renderer = widget
        .native()
        .and_then(|native| native.renderer())
        .expect("the widget is realized");
    let texture = renderer.render_texture(
        node,
        Some(&graphene::Rect::new(0.0, 0.0, width * 2.0, height * 2.0)),
    );
    texture
        .save_to_png(path)
        .expect("the screenshot is written");
}

fn out_dir(todo: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../docs/screenshots/{todo}"));
    std::fs::create_dir_all(&dir).expect("the screenshot dir");
    dir
}

/// The window over the demo fleet, as `herder-gtk --demo` opens it, laid out and drawn.
fn demo_window(client: &herder_client_core::Client) -> MainWindow {
    adw::init().expect("libadwaita initializes");
    crate::theme::load();
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_enable_animations(false);
    }
    let window = MainWindow::new(None);
    crate::app::wire(&window, client);
    window.present();
    window.set_size(1440, 900);
    settle(Duration::from_millis(2500));
    window.flush();
    settle(Duration::from_millis(500));
    window
}

/// The window over the demo fleet, as `herder-gtk --demo` opens it: the Board, a session
/// waiting on an approval, a running task tree, and the machines.
#[gtk::test]
#[ignore = "writes the PR's screenshots; needs a display"]
fn screenshots() {
    let runtime = tokio::runtime::Runtime::new().expect("a tokio runtime");
    let _runtime = runtime.enter();
    let client = crate::app::open_demo().expect("the demo opens");
    let dir = out_dir("p8-8");
    let window = demo_window(&client);
    capture(&window.root(), &dir.join("board.png"));

    let machines = client.machines();
    let find = |title: &str| {
        machines.iter().find_map(|machine| {
            machine
                .sessions
                .iter()
                .find(|head| head.title.as_deref() == Some(title))
                .map(|head| SessionKey {
                    host_id: machine.host_id.clone(),
                    session_id: head.session_id.clone(),
                })
        })
    };
    for (title, name) in [
        ("Upgrade date-fns to v4", "approval"),
        ("Roll out 30-day log retention", "task"),
        ("Fix the flaky checkout e2e test", "done"),
    ] {
        let Some(key) = find(title) else {
            panic!("the demo has no session {title}");
        };
        window.open(&key);
        settle(Duration::from_millis(1200));
        window.scroll_to_end();
        settle(Duration::from_millis(400));
        capture(&window.root(), &dir.join(format!("session-{name}.png")));
    }
    window.pick_for_test(crate::lists::Section::Hub);
    settle(Duration::from_millis(600));
    capture(&window.root(), &dir.join("machines.png"));
    window.pick_for_test(crate::lists::Section::Board);
    window.set_size(900, 800);
    settle(Duration::from_millis(1200));
    capture(&window.root(), &dir.join("medium.png"));
    window.set_size(420, 800);
    settle(Duration::from_millis(1200));
    capture(&window.root(), &dir.join("narrow-session.png"));
    window.show_list();
    settle(Duration::from_millis(800));
    capture(&window.root(), &dir.join("narrow.png"));
}

/// Hub over the demo fleet, its hub offering herder's WireGuard, and a machine's page:
/// `cargo test -p herder-gtk hub_screenshots -- --ignored` writes them to
/// `docs/screenshots/linux-hub/`.
#[gtk::test]
#[ignore = "writes the PR's screenshots; needs a display"]
fn hub_screenshots() {
    let runtime = tokio::runtime::Runtime::new().expect("a tokio runtime");
    let _runtime = runtime.enter();
    let client = crate::app::open_demo().expect("the demo opens");
    let dir = out_dir("linux-hub");
    let window = demo_window(&client);
    // The demo's hub does not say what it offers: it offers WireGuard here.
    let demo = client.clone();
    window.set_sender(std::rc::Rc::new(move |host_id, command| {
        let client = demo.clone();
        Box::pin(async move {
            if command == herder_protocol::CommandBody::GetRemoteAccess {
                let remote_access = serde_json::from_value(json!({
                    "settings": { "wireguard": { "port": 51900, "endpoint": "home.example.net:51900" } },
                    "wireguard": { "endpoint": "home.example.net:51900", "enrolled": true },
                }))
                .expect("remote access");
                return Ok(herder_protocol::CommandResult::RemoteAccess {
                    remote_access: Box::new(remote_access),
                });
            }
            client
                .send(host_id, command)
                .await
                .map_err(|err| err.to_string())
        })
    }));
    window.pick_for_test(crate::lists::Section::Hub);
    settle(Duration::from_millis(800));
    capture(&window.root(), &dir.join("hub.png"));
    let devbox = client
        .machines()
        .into_iter()
        .find(|machine| machine.name == "devbox")
        .expect("the demo's devbox");
    window.open_machine(&devbox.host_id);
    settle(Duration::from_millis(800));
    capture(&window.root(), &dir.join("machine.png"));
}

/// Integrations over the demo fleet, a bot's page, and Add Bot:
/// `cargo test -p herder-gtk integrations_screenshots -- --ignored` writes them to
/// `docs/screenshots/linux-integrations/`.
#[gtk::test]
#[ignore = "writes the PR's screenshots; needs a display"]
fn integrations_screenshots() {
    let runtime = tokio::runtime::Runtime::new().expect("a tokio runtime");
    let _runtime = runtime.enter();
    let client = crate::app::open_demo().expect("the demo opens");
    let dir = out_dir("linux-integrations");
    let window = demo_window(&client);
    window.pick_for_test(crate::lists::Section::Integrations);
    settle(Duration::from_millis(1200));
    capture(&window.root(), &dir.join("integrations.png"));
    let devbox = client
        .machines()
        .into_iter()
        .find(|machine| machine.name == "devbox")
        .expect("the demo's devbox");
    window.open_bot(&devbox.host_id, &herder_protocol::BotId::new("trash-can"));
    settle(Duration::from_millis(800));
    capture(&window.root(), &dir.join("bot.png"));
    window.pick_for_test(crate::lists::Section::Hub);
    window.pick_for_test(crate::lists::Section::Integrations);
    window.integrations_pop_for_test();
    settle(Duration::from_millis(400));
    let mut buttons: Vec<gtk::Button> = Vec::new();
    for row in window.integrations_rows() {
        crate::window::find_all_for_test(row.upcast_ref(), &mut buttons);
    }
    buttons
        .iter()
        .find(|button| button.label().as_deref() == Some("Install"))
        .expect("Slack's Install")
        .emit_clicked();
    settle(Duration::from_millis(800));
    let texts = window.window_texts();
    assert!(
        texts.iter().any(|text| text == "Add a Slack Bot"),
        "{texts:?}"
    );
    capture(&window.dialog(), &dir.join("add-bot.png"));
}

/// Welcome, on a device with no machines:
/// `cargo test -p herder-gtk welcome_screenshot -- --ignored` writes it to
/// `docs/screenshots/linux-welcome/`.
#[gtk::test]
#[ignore = "writes the PR's screenshots; needs a display"]
fn welcome_screenshot() {
    adw::init().expect("libadwaita initializes");
    crate::theme::load();
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_enable_animations(false);
    }
    let dir = out_dir("linux-welcome");
    let window = MainWindow::new(None);
    window.show_machines(&[]);
    window.present();
    window.set_size(1440, 900);
    settle(Duration::from_millis(1500));
    capture(&window.root(), &dir.join("welcome.png"));
}

/// A long question pinned over the session, its text scrolled to its end and its choices in
/// view, at the window's full and narrow widths:
/// `cargo test -p herder-gtk question_screenshots -- --ignored` writes them to
/// `docs/screenshots/linux-question/`.
#[gtk::test]
#[ignore = "writes the PR's screenshots; needs a display"]
fn question_screenshots() {
    adw::init().expect("libadwaita initializes");
    crate::theme::load();
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_enable_animations(false);
    }
    let dir = out_dir("linux-question");
    let window = MainWindow::new(None);
    let (status, update) = moment("long-question");
    window.show_machines(&machines(status));
    let key = SessionKey {
        host_id: herder_protocol::HostId::new("h1"),
        session_id: herder_protocol::SessionId::new("s-api"),
    };
    window.apply(&key, &update);
    window.open(&key);
    window.present();
    for (width, height, name) in [(1100, 760, "wide"), (420, 760, "narrow")] {
        window.set_size(width, height);
        settle(Duration::from_millis(1200));
        capture(&window.root(), &dir.join(format!("question-{name}.png")));
    }
}

/// A machine's page over the demo fleet, its sections answered as a machine linked to the
/// demo's hub answers them: `cargo test -p herder-gtk machine_page_screenshots -- --ignored`
/// writes it to `docs/screenshots/linux-machine-page/`.
#[gtk::test]
#[ignore = "writes the PR's screenshots; needs a display"]
fn machine_page_screenshots() {
    use herder_protocol::{CommandBody, CommandResult};
    let runtime = tokio::runtime::Runtime::new().expect("a tokio runtime");
    let _runtime = runtime.enter();
    let client = crate::app::open_demo().expect("the demo opens");
    let dir = out_dir("linux-machine-page");
    let window = demo_window(&client);
    let machines = client.machines();
    let hub = machines
        .iter()
        .find(|machine| crate::hub::is_hub(machine))
        .expect("the demo's hub")
        .clone();
    let devbox_id = machines
        .iter()
        .find(|machine| machine.name == "devbox")
        .expect("the demo's devbox")
        .host_id
        .clone();
    let demo = client.clone();
    window.set_sender(std::rc::Rc::new(move |host_id, command| {
        let client = demo.clone();
        let hub = hub.clone();
        let devbox_id = devbox_id.clone();
        Box::pin(async move {
            let answer = match &command {
                CommandBody::GetSettings => {
                    let github = serde_json::from_value(json!({
                        "name": "github", "enabled": true,
                        "transport": { "type": "stdio", "command": "npx", "args": ["-y", "@modelcontextprotocol/server-github"] },
                    }))
                    .expect("a server");
                    let linear = serde_json::from_value(json!({
                        "name": "linear", "enabled": false,
                        "transport": { "type": "http", "url": "https://mcp.linear.app/mcp" },
                    }))
                    .expect("a server");
                    CommandResult::Settings {
                        settings: Box::new(crate::view_tests::settings(
                            vec![github, linear],
                            vec!["home.example.net:7447".to_owned()],
                        )),
                        restart_required: false,
                        data_dir: "/var/lib/herder".to_owned(),
                        is_hub: false,
                    }
                }
                CommandBody::GetHubLink => CommandResult::HubLink {
                    is_hub: false,
                    hub: Some(herder_protocol::LinkedHub {
                        address: hub.addresses.first().cloned().unwrap_or_default(),
                        fingerprint: hub.fingerprint.clone(),
                        backup: true,
                        secrets: true,
                        cliproxyapi: None,
                    }),
                    volume: None,
                    local_hub: false,
                },
                CommandBody::ListSecrets => CommandResult::Secrets {
                    sets: vec![herder_protocol::SecretSet {
                        name: "prod".to_owned(),
                        hosts: vec![devbox_id.clone()],
                        host_use: Vec::new(),
                    }],
                    secrets: Vec::new(),
                },
                _ => {
                    return client
                        .send(host_id, command)
                        .await
                        .map_err(|err| err.to_string());
                }
            };
            Ok(answer)
        })
    }));
    window.pick_for_test(crate::lists::Section::Hub);
    settle(Duration::from_millis(800));
    let devbox = machines
        .iter()
        .find(|machine| machine.name == "devbox")
        .expect("the demo's devbox");
    window.open_machine(&devbox.host_id);
    settle(Duration::from_millis(1500));
    capture(&window.root(), &dir.join("machine.png"));
    for row in window.hub_rows() {
        if let Ok(addresses) = row.downcast::<adw::ExpanderRow>() {
            addresses.set_expanded(true);
        }
    }
    settle(Duration::from_millis(400));
    // The rest of the page, a window's height at a time.
    let mut part = 2;
    while window.hub_scroll_to(f64::from(part - 1) * 700.0) {
        settle(Duration::from_millis(600));
        capture(&window.root(), &dir.join(format!("machine-{part}.png")));
        part += 1;
    }
}

/// The composer at the foot of the api session, wide and narrow: empty, with a prompt typed,
/// and during a turn, with Stop.
#[gtk::test]
#[ignore = "writes the PR's screenshots; needs a display"]
fn composer_screenshots() {
    adw::init().expect("libadwaita initializes");
    crate::theme::load();
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_enable_animations(false);
    }
    let dir = out_dir("linux-composer");
    let key = SessionKey {
        host_id: herder_protocol::HostId::new("h1"),
        session_id: herder_protocol::SessionId::new("s-api"),
    };
    for (moment_name, text, state) in [
        ("switched", "", "empty"),
        ("switched", "Fix the flaky test", "text"),
        ("chat", "", "stop"),
    ] {
        let window = MainWindow::new(None);
        let (status, update) = moment(moment_name);
        window.show_machines(&machines(status));
        window.apply(&key, &update);
        window.open(&key);
        window.session_view().type_prompt(text);
        window.present();
        for (width, height, name) in [(1100, 760, "wide"), (420, 760, "narrow")] {
            window.set_size(width, height);
            settle(Duration::from_millis(1200));
            capture(
                &window.root(),
                &dir.join(format!("composer-{name}-{state}.png")),
            );
        }
        window.root().close();
    }
}

/// The cheat sheet and Settings → Shortcuts over the demo fleet:
/// `cargo test -p herder-gtk shortcuts_screenshots -- --ignored` writes them to
/// `docs/screenshots/linux-shortcuts/`.
#[gtk::test]
#[ignore = "writes the PR's screenshots; needs a display"]
fn shortcuts_screenshots() {
    let runtime = tokio::runtime::Runtime::new().expect("a tokio runtime");
    let _runtime = runtime.enter();
    let client = crate::app::open_demo().expect("the demo opens");
    let dir = out_dir("linux-shortcuts");
    let window = demo_window(&client);
    let shown = |name: &str| {
        window.act(name);
        settle(Duration::from_millis(800));
        let mut dialogs: Vec<adw::Dialog> = Vec::new();
        crate::window::find_all_for_test(window.root().upcast_ref(), &mut dialogs);
        dialogs.pop().expect("the dialog")
    };
    let sheet = shown("win.cheat-sheet");
    capture(&sheet, &dir.join("cheat-sheet.png"));
    sheet.close();
    settle(Duration::from_millis(400));
    capture(&shown("win.settings"), &dir.join("settings-shortcuts.png"));
}

/// Two machines sharing a skill library from git, `laptop` a commit behind `devbox`, an
/// account's own skills, and a project that checks one in.
pub fn skills_fleet() -> Vec<Machine> {
    let session = SessionHead {
        status: SessionStatus::Running,
        ..head("s-web", Some("github.com/acme/web"))
    };
    let mut devbox = machine("devbox", "devbox", vec![session]);
    let mut web = crate::lists::tests::project("github.com/acme/web", "web");
    web.remote = Some("git@github.com:acme/web.git".to_owned());
    devbox.projects = vec![web];
    devbox.accounts = vec![account(
        "claude-main",
        Provider::Claude,
        "Claude (work)",
        Vec::new(),
    )];
    devbox.skills = Some(
        serde_json::from_value(json!({
            "repo": "git@github.com:acme/skills.git",
            "head": "4f2a9c1e0b",
            "last_pull": "2026-12-01T10:00:00Z",
            "skills": [
                { "name": "deploy", "description": "Ship the web app to staging, then production",
                  "enabled": true, "providers": ["claude"] },
                { "name": "review-pr", "description": "Review a pull request for bugs and style",
                  "enabled": true, "providers": ["claude", "codex"] },
            ],
            "reload": [],
            "accounts": [{ "account_id": "claude-main", "skills": [
                { "name": "pdf", "description": "Read and fill PDF forms", "source": "account",
                  "path": "skills/pdf" },
            ]}],
        }))
        .expect("a skills status"),
    );
    devbox.session_skills.insert(
        SessionId::new("s-web"),
        vec![
            serde_json::from_value(json!({
                "name": "release-notes", "description": "Write the release notes from merged PRs",
                "source": "project", "path": ".claude/skills/release-notes",
            }))
            .expect("a skill"),
        ],
    );
    let mut laptop = machine("laptop", "laptop", Vec::new());
    laptop.skills = Some(
        serde_json::from_value(json!({
            "repo": "git@github.com:acme/skills.git",
            "head": "91bb07d3aa",
            "last_pull": "2026-11-30T10:00:00Z",
            "skills": [
                { "name": "review-pr", "description": "Review a pull request for bugs and style",
                  "enabled": false, "providers": [] },
            ],
            "reload": [],
        }))
        .expect("a skills status"),
    );
    vec![devbox, laptop]
}

/// Skills over a made-up fleet, its sheets, and a project's settings:
/// `cargo test -p herder-gtk skills_screenshots -- --ignored` writes them to
/// `docs/screenshots/linux-skills/`.
#[gtk::test]
#[ignore = "writes the PR's screenshots; needs a display"]
fn skills_screenshots() {
    adw::init().expect("libadwaita initializes");
    crate::theme::load();
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_enable_animations(false);
    }
    let dir = out_dir("linux-skills");
    let window = MainWindow::new(None);
    window.set_sender(std::rc::Rc::new(|_, _| {
        Box::pin(async { Ok(herder_protocol::CommandResult::Applied) })
    }));
    window.show_machines(&skills_fleet());
    window.present();
    window.set_size(1440, 900);
    window.pick_for_test(crate::lists::Section::Skills);
    for row in window.skills().rows(crate::skills::Tab::Library) {
        if let Ok(row) = row.downcast::<adw::ExpanderRow>() {
            row.set_expanded(true);
        }
    }
    settle(Duration::from_millis(1500));
    capture(&window.root(), &dir.join("skills.png"));
    let dialog = |shot: &str| {
        settle(Duration::from_millis(800));
        let mut dialogs: Vec<adw::Dialog> = Vec::new();
        crate::window::find_all_for_test(window.root().upcast_ref(), &mut dialogs);
        let dialog = dialogs.pop().expect("the dialog");
        capture(&dialog, &dir.join(shot));
        dialog.close();
        settle(Duration::from_millis(400));
    };
    let (_, import, new_skill) = window.skills().header_buttons();
    new_skill.emit_clicked();
    dialog("skill-editor.png");
    import.emit_clicked();
    dialog("skill-import.png");
    window.pick_for_test(crate::lists::Section::Project(
        herder_protocol::ProjectId::new("github.com/acme/web"),
    ));
    window.open_project_settings_for_test();
    dialog("project-settings.png");
}

/// `studio`, whose bots trash-can and acme-ops started conversations: one waits for the user.
fn bots_fleet() -> (Vec<Machine>, Vec<(SessionKey, SessionUpdate)>) {
    use crate::lists::tests::{approval, bot_head, key, update};
    use herder_protocol::BotPlace;
    let channel = |name: &str| BotPlace::Channel {
        name: name.to_owned(),
    };
    let titled = |head: SessionHead, title: &str| SessionHead {
        title: Some(title.to_owned()),
        ..head
    };
    let sessions = vec![
        titled(
            bot_head("b1", "acme-ops", "Sam", BotPlace::Direct),
            "Roll back the staging deploy",
        ),
        titled(
            bot_head("b2", "trash-can", "Kim", channel("general")),
            "Partial refunds in the refund policy",
        ),
        titled(
            bot_head("b3", "trash-can", "Alex", BotPlace::Direct),
            "Pricing page shows USD in the EU",
        ),
        titled(
            bot_head("b4", "trash-can", "Kim", channel("web")),
            "Why invoice exports time out",
        ),
    ];
    let mut studio = crate::lists::tests::machine("studio", "studio", sessions);
    studio.projects = vec![crate::lists::tests::project("p-api", "api")];
    let mut waiting = update("b1", vec![approval("a1", "Run kubectl rollout undo")]);
    for event in &mut waiting.events {
        event.at = Timestamp::from_second(Timestamp::now().as_second() - 25 * 60).expect("a time");
    }
    let updates = vec![(key("studio", "b1"), waiting)];
    (vec![studio], updates)
}

/// The bots the screenshots' `studio` runs, with trash-can's people and instructions.
fn screenshot_bots() -> Vec<herder_protocol::Bot> {
    let bot = |id: &str, allow: serde_json::Value, instructions: Option<&str>| {
        serde_json::from_value(serde_json::json!({
            "bot_id": id, "kind": "slack", "name": id,
            "token": format!("bot-{id}/BOT_TOKEN"), "app_token": format!("bot-{id}/APP_TOKEN"),
            "allow": allow, "instructions": instructions,
        }))
        .expect("a bot")
    };
    vec![
        bot(
            "trash-can",
            serde_json::json!([
                { "external_user_id": "U04SAM0001", "display_name": "Sam", "dm": true,
                  "channels": true, "approve": true, "notify": false, "owner": true },
                { "external_user_id": "U04KIM0003", "display_name": "Kim", "dm": true,
                  "channels": true },
                { "external_user_id": "U04ALEX002", "display_name": "Alex", "dm": true,
                  "channels": true, "approve": true },
            ]),
            Some(
                "Answer in British English, briefly.\nPayments questions go to the \
                 **payments** project; anything about deploys to **infra**.",
            ),
        ),
        bot("acme-ops", serde_json::json!([]), None),
    ]
}

#[gtk::test]
#[ignore = "writes the PR's screenshots; needs a display"]
fn bots_screenshots() {
    use herder_protocol::{CommandBody, CommandResult};
    adw::init().expect("libadwaita initializes");
    crate::theme::load();
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_enable_animations(false);
    }
    let dir = out_dir("linux-bots");
    let window = MainWindow::new(None);
    window.set_sender(std::rc::Rc::new(|_, command| {
        Box::pin(async move {
            let ago = |minutes: i64| {
                Timestamp::from_second(Timestamp::now().as_second() - minutes * 60)
                    .expect("a time")
                    .to_string()
            };
            Ok(match command {
                CommandBody::ListBots => CommandResult::Bots {
                    bots: screenshot_bots(),
                },
                CommandBody::GetBotMemory { bot_id } => CommandResult::BotMemory {
                    bot_id,
                    memory: serde_json::from_value(serde_json::json!({ "facts": [
                        { "id": "f1", "text": "Staging deploys go through make deploy-staging",
                          "learned_at": ago(14), "by": "Ada",
                          "place": { "type": "channel", "name": "infra" },
                          "thread": { "kind": "slack", "bot_id": "trash-can", "channel_id": "C1",
                                      "thread_id": "1.2", "url": "https://acme.slack.com/archives/C1/p12" } },
                        { "id": "f2", "text": "Ada leads payments; refunds questions go to her",
                          "learned_at": ago(3 * 24 * 60), "by": "Sam",
                          "place": { "type": "direct" },
                          "thread": { "kind": "slack", "bot_id": "trash-can", "channel_id": "D1",
                                      "thread_id": "3.4", "url": "https://acme.slack.com/archives/D1/p34" } },
                        { "id": "f3", "text": "Release notes are written in the CHANGELOG, never in the PR body",
                          "learned_at": ago(8 * 24 * 60) },
                    ] }))
                    .expect("a memory"),
                },
                _ => CommandResult::Applied,
            })
        })
    }));
    let (machines, updates) = bots_fleet();
    window.show_machines(&machines);
    for (key, update) in &updates {
        window.apply(key, update);
    }
    window.present();
    window.set_size(1440, 900);
    // Integrations lists the bots, which names them.
    window.pick_for_test(crate::lists::Section::Integrations);
    settle(Duration::from_millis(800));
    window.pick_for_test(crate::lists::Section::Bots(None));
    settle(Duration::from_millis(1200));
    capture(&window.root(), &dir.join("bot-sessions.png"));

    let studio = herder_protocol::HostId::new("studio");
    window.pick_for_test(crate::lists::Section::Integrations);
    window.open_bot(&studio, &herder_protocol::BotId::new("trash-can"));
    settle(Duration::from_millis(800));
    let dialog = |row: &str, shot: &str| {
        window
            .integrations_rows()
            .iter()
            .find(|each| each.title() == row)
            .expect("the row")
            .emit_activate();
        settle(Duration::from_millis(1000));
        let mut dialogs: Vec<adw::Dialog> = Vec::new();
        crate::window::find_all_for_test(window.root().upcast_ref(), &mut dialogs);
        let dialog = dialogs
            .into_iter()
            .rfind(|dialog| dialog.is_mapped())
            .expect("the dialog");
        capture(&dialog, &dir.join(shot));
        dialog.close();
        settle(Duration::from_millis(400));
    };
    capture(&window.root(), &dir.join("bot-page.png"));
    dialog("Instructions &amp; memory", "bot-knowledge.png");
    dialog("Kim", "bot-person.png");
}

/// The Remote access page over the Mac's screenshot fleet: its summary open on Your VPN, each
/// other tab, Hub's card, and the proxy headers dialog.
#[gtk::test]
#[ignore = "writes the PR's screenshots; needs a display"]
fn remote_access_screenshots() {
    use herder_protocol::{CommandBody, CommandResult};
    adw::init().expect("libadwaita initializes");
    crate::theme::load();
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_enable_animations(false);
    }
    let dir = out_dir("linux-remote-access");
    let window = MainWindow::new(None);
    window.present();
    window.set_size(1440, 900);
    window.set_sender(std::rc::Rc::new(|_, command| {
        Box::pin(async move {
            Ok(match command {
                CommandBody::GetRemoteAccess => CommandResult::RemoteAccess {
                    remote_access: Box::new(
                        serde_json::from_value(json!({
                            "settings": {
                                "wireguard": { "port": 51820, "endpoint": "home.example.net:51820" },
                                "cloudflare": {
                                    "account_id": "0123456789abcdef", "api_token": "cloudflare/CLOUDFLARE_API_TOKEN",
                                    "relay": true, "tunnel_hostname": "hub.example.com",
                                },
                            },
                            "wireguard": { "endpoint": "home.example.net:51820", "enrolled": true },
                            "tunnel": { "url": "wss://hub.example.com", "state": "up" },
                            "relay": { "url": "", "state": "failed", "error": "the token lacks Workers Scripts edit" },
                        }))
                        .expect("remote access"),
                    ),
                },
                other => crate::view_tests::remote_answers(&other)?,
            })
        })
    }));
    window.set_ops(std::rc::Rc::new(crate::view_tests::RemoteOps(
        std::rc::Rc::default(),
    )));
    let mut fleet = crate::view_tests::remote_fleet();
    if let Some(hub) = fleet.iter_mut().find(|m| m.name == "herder-hub-0") {
        hub.front_doors = vec![herder_client_core::FrontDoor {
            address: "wss://hub.example.com".to_owned(),
            expires_at: Some("2026-12-31T00:00:00Z".parse().expect("a time")),
            sign_in: false,
        }];
    }
    window.show_machines(&fleet);
    window.pick_for_test(crate::lists::Section::Hub);
    settle(Duration::from_millis(1500));
    window.flush();
    settle(Duration::from_millis(500));
    capture(&window.root(), &dir.join("hub.png"));

    window
        .hub_rows()
        .into_iter()
        .find(|row| row.title().starts_with("Remote access, "))
        .expect("the card")
        .emit_activate();
    settle(Duration::from_millis(800));
    let summary = window
        .hub_rows()
        .into_iter()
        .find_map(|row| row.downcast::<adw::ExpanderRow>().ok())
        .expect("the summary");
    summary.set_expanded(true);
    settle(Duration::from_millis(600));
    capture(&window.root(), &dir.join("summary.png"));
    if window.hub_scroll_to(700.0) {
        settle(Duration::from_millis(600));
        capture(&window.root(), &dir.join("summary-2.png"));
        window.hub_scroll_to(0.0);
    }
    summary.set_expanded(false);
    let mut stacks: Vec<gtk::Stack> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut stacks);
    let tabs = stacks
        .into_iter()
        .find(|stack| stack.child_by_name("cloudflare").is_some())
        .expect("the tabs");
    for tab in ["hub-wireguard", "cloudflare", "others"] {
        tabs.set_visible_child_name(tab);
        settle(Duration::from_millis(600));
        capture(&window.root(), &dir.join(format!("{tab}.png")));
        if window.hub_scroll_to(700.0) {
            settle(Duration::from_millis(600));
            capture(&window.root(), &dir.join(format!("{tab}-2.png")));
            window.hub_scroll_to(0.0);
        }
    }

    let dialog = crate::remote_page::address_headers(
        &window.root(),
        std::rc::Rc::new(crate::view_tests::RemoteOps(std::rc::Rc::default())),
        &herder_protocol::HostId::new("herder-hub-0"),
        "wss://hub.example.com",
        &[
            "cf-access-client-id".to_owned(),
            "cf-access-client-secret".to_owned(),
        ],
    );
    settle(Duration::from_millis(800));
    capture(&dialog, &dir.join("address-headers.png"));
    dialog.close();
}

#[gtk::test]
#[ignore = "writes the PR's screenshots; needs a display"]
fn hub_sections_screenshots() {
    adw::init().expect("libadwaita initializes");
    crate::theme::load();
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_enable_animations(false);
    }
    let dir = out_dir("linux-hub-sections");
    let window = MainWindow::new(None);
    window.present();
    window.set_size(1440, 900);
    window.set_sender(std::rc::Rc::new(|host_id, command| {
        Box::pin(async move { crate::view_tests::hub_answers(&host_id, &command) })
    }));
    window.set_ops(std::rc::Rc::new(crate::view_tests::RemoteOps(
        std::rc::Rc::default(),
    )));
    window.show_machines(&crate::view_tests::hub_fleet());
    window.pick_for_test(crate::lists::Section::Hub);
    settle(Duration::from_millis(1500));
    window.flush();
    settle(Duration::from_millis(500));
    capture(&window.root(), &dir.join("hub.png"));
    if window.hub_scroll_to(700.0) {
        settle(Duration::from_millis(600));
        capture(&window.root(), &dir.join("hub-2.png"));
        window.hub_scroll_to(0.0);
    }

    window
        .hub_rows()
        .into_iter()
        .find(|row| row.title() == "herder-hub-0")
        .expect("the hub's row")
        .emit_activate();
    settle(Duration::from_millis(800));
    capture(&window.root(), &dir.join("hub-page.png"));
    let mut toggles: Vec<gtk::ToggleButton> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut toggles);
    toggles
        .into_iter()
        .find(|button| button.label().as_deref() == Some("Secrets"))
        .expect("the Secrets tab")
        .set_active(true);
    settle(Duration::from_millis(800));
    capture(&window.root(), &dir.join("hub-secrets.png"));
    if window.hub_scroll_to(700.0) {
        settle(Duration::from_millis(600));
        capture(&window.root(), &dir.join("hub-secrets-2.png"));
    }
}

/// People on Hub, a teammate's sheet, and a machine's People page.
#[gtk::test]
#[ignore = "writes the PR's screenshots; needs a display"]
fn people_screenshots() {
    adw::init().expect("libadwaita initializes");
    crate::theme::load();
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_enable_animations(false);
    }
    let dir = out_dir("linux-people");
    let window = MainWindow::new(None);
    window.present();
    window.set_size(1440, 900);
    window.set_sender(std::rc::Rc::new(|host_id, command| {
        Box::pin(async move { crate::view_tests::hub_answers(&host_id, &command) })
    }));
    window.set_ops(std::rc::Rc::new(crate::view_tests::RemoteOps(
        std::rc::Rc::default(),
    )));
    window.show_machines(&crate::view_tests::hub_fleet());
    window.pick_for_test(crate::lists::Section::Hub);
    settle(Duration::from_millis(1500));
    window.hub_scroll_to(5000.0);
    settle(Duration::from_millis(600));
    capture(&window.root(), &dir.join("people.png"));

    window
        .hub_rows()
        .into_iter()
        .find(|row| row.title() == "Sam")
        .expect("Sam's row")
        .emit_activate();
    settle(Duration::from_millis(800));
    let mut dialogs: Vec<adw::Dialog> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut dialogs);
    let dialog = dialogs.pop().expect("Sam's sheet");
    capture(&dialog, &dir.join("person.png"));
    dialog.close();

    window.open_machine(&herder_protocol::HostId::new("trash-can-01"));
    settle(Duration::from_millis(300));
    window
        .hub_rows()
        .into_iter()
        .find(|row| row.title() == "People on this machine")
        .expect("the People row")
        .emit_activate();
    settle(Duration::from_millis(800));
    capture(&window.root(), &dir.join("people-page.png"));
}

/// A hub's Logins and Usage tabs, and Add Login after it started.
#[gtk::test]
#[ignore = "writes the PR's screenshots; needs a display"]
fn hub_logins_screenshots() {
    adw::init().expect("libadwaita initializes");
    crate::theme::load();
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_enable_animations(false);
    }
    let dir = out_dir("linux-hub-logins");
    let window = MainWindow::new(None);
    window.present();
    window.set_size(1440, 900);
    window.set_sender(std::rc::Rc::new(|host_id, command| {
        Box::pin(async move { crate::view_tests::hub_answers(&host_id, &command) })
    }));
    window.set_ops(std::rc::Rc::new(crate::view_tests::RemoteOps(
        std::rc::Rc::default(),
    )));
    window.show_machines(&crate::view_tests::hub_fleet());
    window.pick_for_test(crate::lists::Section::Hub);
    settle(Duration::from_millis(800));
    window
        .hub_rows()
        .into_iter()
        .find(|row| row.title() == "herder-hub-0")
        .expect("the hub's row")
        .emit_activate();
    settle(Duration::from_millis(500));
    let tab = |name: &str| {
        let mut toggles: Vec<gtk::ToggleButton> = Vec::new();
        crate::window::find_all_for_test(window.root().upcast_ref(), &mut toggles);
        toggles
            .into_iter()
            .find(|button| button.label().as_deref() == Some(name))
            .expect("the tab")
            .set_active(true);
        settle(Duration::from_millis(800));
    };
    tab("Logins");
    capture(&window.root(), &dir.join("logins.png"));
    tab("Usage");
    if let Some(row) = window
        .hub_rows()
        .into_iter()
        .find_map(|row| row.downcast::<adw::ExpanderRow>().ok())
    {
        row.set_expanded(true);
    }
    settle(Duration::from_millis(600));
    capture(&window.root(), &dir.join("usage.png"));
    tab("Logins");
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut buttons);
    buttons
        .into_iter()
        .find(|b| b.label().as_deref() == Some("Add login"))
        .expect("Add login")
        .emit_clicked();
    settle(Duration::from_millis(1200));
    let mut dialogs: Vec<adw::Dialog> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut dialogs);
    let dialog = dialogs.pop().expect("Add Login");
    capture(&dialog, &dir.join("add-login.png"));
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(dialog.upcast_ref(), &mut buttons);
    buttons
        .into_iter()
        .find(|b| b.label().as_deref() == Some("Start"))
        .expect("Start")
        .emit_clicked();
    settle(Duration::from_millis(600));
    capture(&dialog, &dir.join("add-login-started.png"));
}
