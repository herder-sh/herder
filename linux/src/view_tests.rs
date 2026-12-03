//! The session view in the window, fed the screenshots' demo session, with a sender that
//! records the commands instead of sending them.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;

use herder_protocol::{
    AccountId, Answer, ApprovalDecision, ApprovalId, Bytes, CommandBody, CommandResult, EventBody,
    HostId, Image, PermissionMode, QuestionId, SessionId, SessionStatus, Timestamp,
};

use crate::images::tests::png;
use crate::lists::SessionKey;
use crate::screenshots::{IMAGE_GONE, IMAGE_NARROW, IMAGE_WIDE, machines, moment, settle};
use crate::window::MainWindow;

fn api() -> SessionKey {
    SessionKey {
        host_id: HostId::new("h1"),
        session_id: SessionId::new("s-api"),
    }
}

/// A window showing the api session at `moment`, and the commands it sends.
fn open(name: &str) -> (MainWindow, Rc<RefCell<Vec<CommandBody>>>) {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&sent);
    window.set_sender(Rc::new(move |host_id, command| {
        assert_eq!(host_id, HostId::new("h1"));
        log.borrow_mut().push(command);
        Box::pin(async { Ok(CommandResult::Applied) })
    }));
    let (status, update) = moment(name);
    window.show_machines(&machines(status));
    window.apply(&api(), &update);
    window.open(&api());
    (window, sent)
}

fn has(texts: &[String], wanted: &str) -> bool {
    texts.iter().any(|text| text.contains(wanted))
}

#[gtk::test]
fn the_transcript_draws_items_tools_and_the_reply_footer() {
    let (window, _) = open("chat");
    let view = window.session_view();
    assert_eq!(view.key(), Some(api()));
    let texts = view.transcript_texts();
    for wanted in [
        "Add a health endpoint and test it.",
        "+ Thought: Where the router lives: src/api.rs builds it with Router::new.",
        "src/api.rs",
        "\"Router::new\" in src (3 matches)",
        "+6",
        "Run the tests",
        "cargo test --workspace",
        "20s",
        "Todos",
        "write the tests",
        "claude-main · claude-opus-4 · 1m 32s",
        "#12",
        // The reply streaming now, with its cursor.
        "Adding a Health checks section to README.md, after ▌",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    // Tool calls are one row each until expanded.
    assert!(!has(&texts, "running 12 tests"), "{texts:?}");
    assert!(!has(&texts, "… 5 more lines"), "{texts:?}");
    view.toggle_tool("Run the tests");
    let texts = view.transcript_texts();
    assert!(has(&texts, "running 12 tests"), "{texts:?}");
    assert!(has(&texts, "… 5 more lines"), "{texts:?}");
    assert!(!has(&texts, "test result: ok. 12 passed; 0 failed"));
    view.toggle_tool("Run the tests");
    assert!(!has(&view.transcript_texts(), "running 12 tests"));
    // Inline Markdown is drawn, not shown.
    assert!(
        has(&texts, "I added GET /health; it returns 200"),
        "{texts:?}"
    );
    assert_eq!(view.bottom_child().as_deref(), Some("composer"));
}

#[gtk::test]
fn a_tool_call_is_redrawn_when_its_result_comes() {
    let (window, _) = open("chat");
    let view = window.session_view();
    let call = crate::session::tests::item(
        "late",
        herder_protocol::ItemBody::ToolCall {
            name: "Read".to_owned(),
            input: serde_json::json!({"file_path": "/home/dev/.herder/worktrees/api/README.md"}),
        },
    );
    let mut update = crate::session::tests::events(vec![(None, call)]);
    update.events[0].seq = 100;
    window.apply(&api(), &update);
    let done = |texts: Vec<String>| texts.iter().filter(|text| *text == "✓").count();
    let before = done(view.transcript_texts());
    let result = crate::session::tests::item(
        "late-r",
        herder_protocol::ItemBody::ToolResult {
            call_id: herder_protocol::ItemId::new("late"),
            output: "# app".to_owned(),
            is_error: false,
        },
    );
    let mut update = crate::session::tests::events(vec![(None, result)]);
    update.events[0].seq = 101;
    window.apply(&api(), &update);
    let texts = view.transcript_texts();
    assert_eq!(done(texts.clone()), before + 1, "{texts:?}");
    assert!(has(&texts, "README.md"));
}

#[gtk::test]
fn an_approval_replaces_the_composer_and_its_buttons_answer_it() {
    let (window, sent) = open("approval");
    let view = window.session_view();
    assert_eq!(view.bottom_child().as_deref(), Some("request"));
    let texts = view.request_texts();
    for wanted in [
        "△ approval",
        "Bash",
        // Asked 12 s before the fixture was built; a second may have passed since.
        "asked 1",
        "$ rm -rf target/",
        "Allow",
        "Deny",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    view.click("Allow");
    settle(Duration::from_millis(50));
    assert_eq!(
        *sent.borrow(),
        [CommandBody::AnswerApproval {
            session_id: SessionId::new("s-api"),
            approval_id: ApprovalId::new("ap1"),
            decision: ApprovalDecision::Allow,
        }]
    );

    // Once resolved, the composer is back.
    let mut update = crate::session::tests::events(vec![(
        Some("dev"),
        EventBody::ApprovalResolved {
            approval_id: ApprovalId::new("ap1"),
            decision: ApprovalDecision::Allow.into(),
            answered_by: herder_protocol::Answerer::User,
        },
    )]);
    update.events[0].seq = 100;
    update.events[0].at = Timestamp::now();
    window.apply(&api(), &update);
    assert_eq!(view.bottom_child().as_deref(), Some("composer"));
    assert!(has(&view.transcript_texts(), "△ allowed Bash · by you"));
}

#[gtk::test]
fn a_question_is_answered_by_a_choice_or_in_words() {
    let (window, sent) = open("question");
    let view = window.session_view();
    let texts = view.request_texts();
    for wanted in [
        "? question",
        "Which heading level should the API page use?",
        "h2 under Reference",
        "h1, its own page",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    view.answer_choice(1);
    view.answer_text("an h3");
    settle(Duration::from_millis(50));
    let question = |answer| CommandBody::AnswerQuestion {
        session_id: SessionId::new("s-api"),
        question_id: QuestionId::new("q1"),
        images: Vec::new(),
        files: Vec::new(),
        answer,
    };
    assert_eq!(
        *sent.borrow(),
        [
            question(Answer::Choice { index: 1 }),
            question(Answer::Text {
                text: "an h3".to_owned()
            }),
        ]
    );
}

#[gtk::test]
fn a_long_questions_text_scrolls_and_its_choices_stay_in_view() {
    let (window, _) = open("long-question");
    window.present();
    window.set_size(420, 700);
    settle(Duration::from_millis(400));
    let card = window.session_view().request_box();
    let mut scrolls: Vec<gtk::ScrolledWindow> = Vec::new();
    crate::window::find_all_for_test(&card, &mut scrolls);
    let text = scrolls
        .iter()
        .find(|scroll| scroll.has_css_class("question-text"))
        .expect("the question's text scrolls");
    assert!(
        text.height() <= crate::session_view::QUESTION_HEIGHT + 2,
        "the question's text is {} tall",
        text.height()
    );
    assert!(
        text.height() >= 60,
        "the question shows {} of its text",
        text.height()
    );
    let mut lists: Vec<gtk::ListBox> = Vec::new();
    crate::window::find_all_for_test(&card, &mut lists);
    let choices = lists.first().expect("the choices are shown");
    assert!(choices.is_mapped() && choices.height() > 0);
    for scroll in &scrolls {
        assert!(
            !choices.is_ancestor(scroll),
            "the choices scroll with the question's text"
        );
    }
}

#[gtk::test]
fn the_composer_sends_prompts_which_wait_marked_until_they_join() {
    let (window, sent) = open("chat");
    let view = window.session_view();
    view.submit("  Also add a changelog entry.\n");
    view.submit("   ");
    settle(Duration::from_millis(50));
    assert_eq!(
        *sent.borrow(),
        [CommandBody::SendPrompt {
            session_id: SessionId::new("s-api"),
            text: "Also add a changelog entry.".to_owned(),
            files: Vec::new(),
            images: Vec::new(),
        }]
    );
    // A turn runs: the prompt waits, queued.
    let texts = view.transcript_texts();
    assert!(has(&texts, "QUEUED"), "{texts:?}");
    let message = crate::session::tests::item(
        "u3",
        herder_protocol::ItemBody::UserMessage {
            text: "Also add a changelog entry.".to_owned(),
            attachments: Vec::new(),
        },
    );
    let mut update = crate::session::tests::events(vec![(Some("dev"), message)]);
    update.events[0].seq = 100;
    window.apply(&api(), &update);
    let texts = view.transcript_texts();
    assert!(!has(&texts, "QUEUED"), "{texts:?}");
    assert_eq!(
        texts
            .iter()
            .filter(|t| *t == "Also add a changelog entry.")
            .count(),
        1
    );

    // A refusal takes the prompt back off.
    window.set_sender(Rc::new(|_, _| {
        Box::pin(async { Err("the session is archived".to_owned()) })
    }));
    view.submit("One more.");
    assert!(has(&view.transcript_texts(), "One more."));
    settle(Duration::from_millis(50));
    assert!(!has(&view.transcript_texts(), "One more."));
}

/// Runs the main loop until `done` holds, for at most 10 s.
fn until(what: &str, done: impl Fn() -> bool) {
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(
            std::time::Instant::now() < end,
            "timed out waiting for {what}"
        );
        settle(Duration::from_millis(10));
    }
}

/// Attach leads the controls row, as a +, and Send ends it: a click meant for one never lands
/// on the other.
#[gtk::test]
fn the_composer_leads_with_attach_and_ends_with_send() {
    let (window, _) = open("chat");
    let controls = window.session_view().composer_controls();
    assert_eq!(
        controls.first().map(String::as_str),
        Some("list-add-symbolic"),
        "{controls:?}"
    );
    assert_eq!(
        controls.last().map(String::as_str),
        Some("go-up-symbolic"),
        "{controls:?}"
    );
}

#[gtk::test]
fn the_composer_attaches_images_and_sends_them_with_the_prompt() {
    let (window, sent) = open("chat");
    let view = window.session_view();
    let red = png(40, 30, 0xf776_8eff);
    let blue = png(30, 40, 0x7aa2_f7ff);
    view.attach_image(red.clone());
    until("the first image", || view.attached().len() == 1);
    view.attach_image(blue.clone());
    until("the second image", || view.attached().len() == 2);
    // What is not an image is refused, with a toast, and nothing joins.
    view.attach_image(b"not an image".to_vec());
    settle(Duration::from_millis(200));
    assert_eq!(view.attached().len(), 2);

    view.remove_attached(0);
    assert_eq!(view.attached(), ["image/png"]);
    view.submit("The layout is off here.");
    // An image alone is a prompt too.
    view.attach_image(red.clone());
    until("the image", || view.attached().len() == 1);
    view.submit("");
    settle(Duration::from_millis(50));
    assert!(view.attached().is_empty());
    let image = |data: Vec<u8>| Image {
        media_type: "image/png".to_owned(),
        data: Bytes(data),
    };
    assert_eq!(
        *sent.borrow(),
        [
            CommandBody::SendPrompt {
                session_id: SessionId::new("s-api"),
                text: "The layout is off here.".to_owned(),
                files: Vec::new(),
                images: vec![image(blue)],
            },
            CommandBody::SendPrompt {
                session_id: SessionId::new("s-api"),
                text: String::new(),
                files: Vec::new(),
                images: vec![image(red)],
            },
        ]
    );
    // While they wait, queued, the prompts show their images.
    assert_eq!(view.message_thumbs(), [true, true]);
}

#[gtk::test]
fn a_prompts_images_are_fetched_once_and_open_full_size() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let fetched = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&fetched);
    window.set_sender(Rc::new(move |_, command| {
        let CommandBody::GetAttachment { attachment_id, .. } = command else {
            return Box::pin(async { Ok(CommandResult::Applied) });
        };
        log.borrow_mut().push(attachment_id.to_string());
        let reply = if attachment_id.as_str() == IMAGE_GONE {
            Err("the hub holds no image".to_owned())
        } else {
            Ok(CommandResult::Attachment {
                media_type: "image/png".to_owned(),
                data: Bytes(png(64, 48, 0x9ece_6aff)),
            })
        };
        Box::pin(async move { reply })
    }));
    let (status, update) = moment("images");
    window.show_machines(&machines(status));
    window.apply(&api(), &update);
    window.open(&api());
    let view = window.session_view();
    // A card each while they load.
    assert_eq!(view.message_thumbs(), [false, false, false]);
    until("the images", || {
        view.message_thumbs() == [true, true]
            && has(&view.transcript_texts(), "Image not available")
    });
    // Redrawn, the session fetches none again.
    window.apply(&api(), &update);
    settle(Duration::from_millis(100));
    assert_eq!(
        *fetched.borrow(),
        [IMAGE_WIDE, IMAGE_NARROW, IMAGE_GONE],
        "each once"
    );

    assert!(window.root().visible_dialog().is_none());
    view.open_image();
    settle(Duration::from_millis(100));
    let dialog = window.root().visible_dialog().expect("the image opens");
    assert_eq!(dialog.title(), "Image");
}

#[gtk::test]
fn the_controls_switch_account_provider_model_and_mode() {
    let (window, sent) = open("chat");
    let view = window.session_view();
    assert_eq!(
        view.controls(),
        ("claude-main".into(), "claude-opus-4".into(), "ask".into())
    );
    // Same provider: the conversation continues; another provider replays the transcript.
    view.pick_account(1);
    view.pick_account(2);
    // The current account changes nothing.
    view.pick_account(0);
    view.pick_model("claude-sonnet-4");
    view.pick_model("claude-opus-4");
    view.pick_mode(PermissionMode::AutoEdit);
    view.pick_mode(PermissionMode::Ask);
    settle(Duration::from_millis(50));
    let s = || SessionId::new("s-api");
    assert_eq!(
        *sent.borrow(),
        [
            CommandBody::SwitchAccount {
                session_id: s(),
                account_id: AccountId::new("claude-alt"),
            },
            CommandBody::SwitchProvider {
                session_id: s(),
                account_id: AccountId::new("codex-work"),
                model: None,
            },
            CommandBody::SetModel {
                session_id: s(),
                model: "claude-sonnet-4".to_owned(),
            },
            CommandBody::SetPermissionMode {
                session_id: s(),
                mode: PermissionMode::AutoEdit,
            },
        ]
    );
}

#[gtk::test]
fn an_archived_session_or_a_hubs_has_no_composer() {
    let (window, _) = open("chat");
    let view = window.session_view();
    let (_, update) = moment("chat");
    let mut fleet = machines(SessionStatus::Archived);
    window.show_machines(&fleet);
    window.apply(&api(), &update);
    assert_eq!(view.bottom_child().as_deref(), Some("read-only"));
    fleet = machines(SessionStatus::Idle);
    window.show_machines(&fleet);
    assert_eq!(view.bottom_child().as_deref(), Some("composer"));
    // Gone from its machine, it closes.
    fleet[0]
        .sessions
        .retain(|head| head.session_id.as_str() != "s-api");
    window.show_machines(&fleet);
    assert_eq!(view.key(), None);
}

#[gtk::test]
fn the_sessions_prs_list_over_the_transcript_open_link_and_unlink() {
    let (window, sent) = open("chat");
    let view = window.session_view();
    let texts = view.pr_texts();
    for wanted in [
        "#9",
        "Document the health endpoint",
        "draft",
        "… ci",
        "#12",
        "Add a health endpoint",
        "open",
        "✓ ci",
        "… review",
        "✓ merge",
        "herder/api",
    ] {
        assert!(
            texts.iter().any(|text| text == wanted),
            "{wanted} in {texts:?}"
        );
    }
    // Live first, in the order they were linked.
    let rows = view.pr_rows();
    assert_eq!(rows.len(), 2);

    // A row opens its PR in the browser.
    rows[0].emit_by_name::<()>("activate", &[]);
    crate::prs::OPENED.with(|opened| {
        assert_eq!(
            opened.borrow().last().map(String::as_str),
            Some("https://github.com/org/app/pull/12")
        );
    });

    // Its menu unlinks it, once confirmed.
    rows[0]
        .activate_action("pr.unlink", None)
        .expect("the row unlinks");
    let dialog = window
        .root()
        .visible_dialog()
        .and_downcast::<adw::AlertDialog>()
        .expect("the confirmation");
    assert_eq!(dialog.heading().as_deref(), Some("Unlink #12?"));
    dialog.emit_by_name::<()>("response", &[&"unlink"]);
    dialog.force_close();

    // The session's menu links another by its link.
    view.link_pr_for_test();
    let dialog = window
        .root()
        .visible_dialog()
        .and_downcast::<adw::AlertDialog>()
        .expect("the link dialog");
    assert!(!dialog.is_response_enabled("link"));
    let entry = dialog
        .extra_child()
        .and_downcast::<gtk::Entry>()
        .expect("its entry");
    entry.set_text("https://github.com/org/app/pull/41");
    assert!(dialog.is_response_enabled("link"));
    dialog.emit_by_name::<()>("response", &[&"link"]);
    dialog.force_close();
    settle(Duration::from_millis(50));
    assert_eq!(
        *sent.borrow(),
        [
            CommandBody::UnlinkPr {
                session_id: SessionId::new("s-api"),
                number: 12,
            },
            CommandBody::LinkPr {
                session_id: SessionId::new("s-api"),
                number: 41,
            },
        ]
    );

    // Read-only, it can neither link nor unlink.
    window.show_machines(&machines(SessionStatus::Archived));
    assert!(!view.can_link_pr());
    let rows = view.pr_rows();
    assert!(rows[0].activate_action("pr.unlink", None).is_err());
}

#[gtk::test]
fn the_list_goes_once_every_pr_is_unlinked() {
    let (window, _) = open("chat");
    let view = window.session_view();
    let mut update = crate::session::tests::events(vec![
        (None, EventBody::PrUnlinked { number: 12 }),
        (None, EventBody::PrUnlinked { number: 9 }),
    ]);
    for (event, seq) in update.events.iter_mut().zip(100..) {
        event.seq = seq;
    }
    window.apply(&api(), &update);
    assert!(view.pr_texts().is_empty());
    assert!(has(&view.transcript_texts(), "pull request #12 unlinked"));
}

#[gtk::test]
fn an_owner_removes_an_account_after_confirming_and_sees_a_refusal() {
    let (window, sent) = open("chat");
    let mut fleet = machines(SessionStatus::Idle);
    let mut hub = fleet[0].accounts[0].clone();
    hub.account_id = AccountId::new("hub-claude");
    hub.label = "Claude (hub)".to_owned();
    hub.hub_login = Some("claude-team".to_owned());
    fleet[0].accounts.push(hub);
    window.show_machines(&fleet);
    window.pick_for_test(crate::lists::Section::Hub);
    window.root().present();
    window.open_machine(&HostId::new("h1"));
    settle(Duration::from_millis(50));
    let texts = window.hub_texts();
    for wanted in ["Accounts", "Claude (work)", "codex", "Claude (hub)", "hub"] {
        assert!(
            texts.iter().any(|text| text == wanted),
            "{wanted} in {texts:?}"
        );
    }
    // The hub's login has no remove: it is removed on the hub.
    let removes = window.machines_buttons("Remove Account…");
    assert_eq!(removes.len(), 3);

    // Cancelling sends nothing.
    removes[2].emit_clicked();
    settle(Duration::from_millis(50));
    let texts = window.window_texts();
    assert!(has(&texts, "Remove Codex from box?"), "{texts:?}");
    assert!(
        has(
            &texts,
            "Its sessions must be archived first. The login stays in its config dir."
        ),
        "{texts:?}"
    );
    window.respond("cancel");
    settle(Duration::from_millis(50));
    assert!(sent.borrow().is_empty());

    removes[2].emit_clicked();
    settle(Duration::from_millis(50));
    window.respond("remove");
    settle(Duration::from_millis(50));
    assert_eq!(
        *sent.borrow(),
        [CommandBody::RemoveAccount {
            account_id: AccountId::new("codex-work")
        }]
    );

    // The daemon's refusal shows as the app's other refusals do.
    let refusal = "1 unarchived session runs on account codex-work; archive it first: s-api";
    window.set_sender(Rc::new(move |_, _| {
        Box::pin(async move { Err(refusal.to_owned()) })
    }));
    removes[2].emit_clicked();
    settle(Duration::from_millis(50));
    window.respond("remove");
    until("the refusal", || has(&window.window_texts(), refusal));

    // A member sees the accounts but cannot remove them.
    fleet[0].role = Some(herder_protocol::Role::Member);
    window.show_machines(&fleet);
    assert!(has(&window.hub_texts(), "Claude (work)"));
    assert!(window.machines_buttons("Remove Account…").is_empty());
}

/// A fleet of two hubs, each with its machines, and a machine that syncs to neither.
fn two_hubs() -> Vec<herder_client_core::Machine> {
    use crate::lists::tests::machine;
    let host = |id: &str| -> herder_protocol::FleetHost {
        serde_json::from_value(serde_json::json!({ "host_id": id, "host_name": id, "online": true, "last_seen": "2026-11-01T00:00:00Z" }))
            .expect("a host")
    };
    let mut home = machine("home-hub", "home-hub", Vec::new());
    home.hosts = vec![host("devbox"), host("laptop")];
    let mut office = machine("office-hub", "office-hub", Vec::new());
    office.hosts = vec![host("studio")];
    office.role = Some(herder_protocol::Role::Member);
    let mut laptop = machine("laptop", "laptop", Vec::new());
    laptop.connection = herder_client_core::ConnectionState::Disconnected {
        error: "asleep".to_owned(),
    };
    vec![
        home,
        office,
        machine("devbox", "devbox", Vec::new()),
        laptop,
        machine("studio", "studio", Vec::new()),
        machine("spare", "spare", Vec::new()),
    ]
}

/// The hub WireGuard switches this device asked for, by hub.
type Switched = Rc<RefCell<Vec<(HostId, bool)>>>;

struct FakeOps(Switched);

impl crate::machines::MachineOps for FakeOps {
    fn reconnect(&self, _: HostId) {}
    fn rename(&self, _: HostId, _: String) -> Result<(), String> {
        Ok(())
    }
    fn forget(&self, _: HostId) -> Result<(), String> {
        Ok(())
    }
    fn log_in(
        &self,
        _: herder_client_core::FleetMachine,
        _: Box<dyn Fn(String)>,
        _: Box<dyn FnOnce(Result<String, String>)>,
    ) {
    }
    fn set_hub_wireguard(
        &self,
        host_id: HostId,
        enabled: bool,
        done: Box<dyn FnOnce(Result<(), String>)>,
    ) {
        self.0.borrow_mut().push((host_id, enabled));
        done(Ok(()));
    }
}

#[gtk::test]
fn hub_hangs_each_hubs_machines_under_it_with_its_remote_access() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let asked = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&asked);
    window.set_sender(Rc::new(move |host_id: HostId, command| {
        log.borrow_mut().push((host_id.clone(), command));
        Box::pin(async move {
            if host_id == HostId::new("office-hub") {
                return Err("unsupported: get_remote_access".to_owned());
            }
            let remote_access = serde_json::from_value(serde_json::json!({
                "wireguard": { "endpoint": "home.example.net:51900", "enrolled": false },
                "tunnel": { "url": "wss://hub.example.com", "state": "up" },
            }))
            .expect("remote access");
            Ok(CommandResult::RemoteAccess {
                remote_access: Box::new(remote_access),
            })
        })
    }));
    let switched: Switched = Rc::default();
    window.set_ops(Rc::new(FakeOps(Rc::clone(&switched))));
    window.show_machines(&two_hubs());
    window.pick_for_test(crate::lists::Section::Hub);
    window.root().present();
    until("the hubs' remote access", || {
        has(&window.hub_texts(), "Use on this device")
    });
    let texts = window.hub_texts();
    let at = |wanted: &str| {
        texts
            .iter()
            .position(|text| text == wanted)
            .unwrap_or_else(|| panic!("{wanted} in {texts:?}"))
    };
    // Each hub, then the machines that sync to it, then the others.
    let order = [
        "Hub and machines",
        "home-hub",
        "devbox",
        "laptop",
        "office-hub",
        "studio",
        "Other machines",
        "spare",
        "Remote access · home-hub",
        "Remote access · office-hub",
    ];
    let places: Vec<usize> = order.iter().map(|wanted| at(wanted)).collect();
    assert!(places.is_sorted(), "{order:?} in order in {texts:?}");
    for wanted in [
        "Hub · Connected\nReachable on its network only\nKeeps session copies, secrets and provider logins",
        "On another network",
        "These don’t sync to the hub. An owner turns it on from the machine’s page.",
        "On, at home.example.net:51900 · not used on this device",
        "Up at hub.example.com",
        "The hub’s herder is too old for this. Update it.",
    ] {
        assert!(
            texts.iter().any(|text| text == wanted),
            "{wanted} in {texts:?}"
        );
    }
    // Both hubs were asked; only the owned one offers to turn WireGuard off.
    let hubs: Vec<HostId> = asked
        .borrow()
        .iter()
        .map(|(host, _)| host.clone())
        .collect();
    assert!(hubs.contains(&HostId::new("home-hub")) && hubs.contains(&HostId::new("office-hub")));
    let mut buttons = Vec::new();
    for row in window.hub_rows() {
        let mut found = Vec::new();
        crate::window::find_all_for_test(row.upcast_ref(), &mut found);
        buttons.extend(
            found
                .into_iter()
                .filter_map(|button: gtk::Button| button.label()),
        );
    }
    assert_eq!(buttons, ["Turn Off"]);

    // Using it on this device enrolls through the client, then asks the hub again.
    let switch = window
        .hub_rows()
        .into_iter()
        .find_map(|row| row.downcast::<adw::SwitchRow>().ok())
        .expect("the switch");
    switch.set_active(true);
    settle(Duration::from_millis(50));
    assert_eq!(*switched.borrow(), [(HostId::new("home-hub"), true)]);

    // A machine's row opens its page.
    let devbox = window
        .hub_rows()
        .into_iter()
        .find(|row| row.title() == "devbox")
        .expect("devbox's row");
    devbox.emit_activate();
    settle(Duration::from_millis(50));
    assert!(has(&window.hub_texts(), "127.0.0.1:7447"));
}

/// `studio`, which runs the trash-can bot, and `laptop`, whose session came from a bot but
/// which is offline.
fn bot_fleet() -> Vec<herder_client_core::Machine> {
    use crate::lists::tests::{head, machine, project};
    let mut studio = machine("studio", "studio", Vec::new());
    studio.projects = vec![project("github.com/acme/api", "api")];
    let from_bot = herder_protocol::SessionHead {
        origin: Some(
            serde_json::from_value(serde_json::json!({
                "bot_id": "ops", "kind": "telegram", "by": "Sam", "place": { "type": "direct" },
            }))
            .expect("an origin"),
        ),
        ..head("s-ops", None)
    };
    let mut laptop = machine("laptop", "laptop", vec![from_bot]);
    laptop.connection = herder_client_core::ConnectionState::Disconnected {
        error: "asleep".to_owned(),
    };
    vec![studio, laptop]
}

fn trash_can() -> herder_protocol::Bot {
    serde_json::from_value(serde_json::json!({
        "bot_id": "trash-can", "kind": "slack", "name": "trash-can",
        "token": "bot-trash-can/BOT_TOKEN", "app_token": "bot-trash-can/APP_TOKEN",
        "allow": [
            { "external_user_id": "U04SAM0001", "display_name": "Sam", "dm": true,
              "channels": true, "approve": true, "notify": false, "owner": true },
            { "external_user_id": "U04ALEX002", "display_name": "Alex", "dm": true,
              "channels": true },
        ],
        "defaults": { "project_id": "github.com/acme/api" },
    }))
    .expect("a bot")
}

#[gtk::test]
fn integrations_lists_the_machines_bots_then_the_catalog() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&sent);
    window.set_sender(Rc::new(move |host_id: HostId, command: CommandBody| {
        log.borrow_mut().push((host_id, command.clone()));
        Box::pin(async move {
            Ok(match command {
                CommandBody::ListBots => CommandResult::Bots {
                    bots: vec![trash_can()],
                },
                CommandBody::GetBotStatus => CommandResult::BotStatus {
                    bots: vec![
                        serde_json::from_value(serde_json::json!({
                            "bot_id": "trash-can", "state": "connected",
                        }))
                        .expect("a status"),
                    ],
                },
                _ => CommandResult::Applied,
            })
        })
    }));
    window.show_machines(&bot_fleet());
    window.pick_for_test(crate::lists::Section::Integrations);
    window.root().present();
    until("the bots", || {
        has(&window.integrations_texts(), "Connected")
    });
    let texts = window.integrations_texts();
    for wanted in [
        "Installed",
        "trash-can",
        "Slack · studio · 2 people",
        "ops",
        "laptop is offline.",
        "Available",
        "Talk to sessions from Slack: DMs, channels and threads, approvals with a tap.",
        "GitHub",
        "PagerDuty",
    ] {
        assert!(
            texts.iter().any(|text| text == wanted),
            "{wanted} in {texts:?}"
        );
    }
    // Slack and Telegram install; the nine others are coming soon, with no action.
    let rows = window.integrations_rows();
    let mut installs = 0;
    for row in &rows {
        let mut buttons: Vec<gtk::Button> = Vec::new();
        crate::window::find_all_for_test(row.upcast_ref(), &mut buttons);
        let labels: Vec<String> = buttons
            .iter()
            .filter_map(|b| b.label().map(|l| l.to_string()))
            .collect();
        installs += labels.iter().filter(|l| *l == "Install").count();
    }
    assert_eq!(installs, 2);
    assert_eq!(
        texts.iter().filter(|text| *text == "Coming soon").count(),
        9
    );
    let soon = rows
        .iter()
        .find(|row| row.title() == "GitHub")
        .expect("GitHub's row");
    assert!(!soon.is_activatable());
    // The bot this device can't manage does not open.
    let ops = rows
        .iter()
        .find(|row| row.title() == "ops")
        .expect("the ops bot's row");
    assert!(!ops.is_activatable());

    // Tapping the bot opens its settings; a role picked applies to the machine.
    rows.iter()
        .find(|row| row.title() == "trash-can")
        .expect("the bot's row")
        .emit_activate();
    settle(Duration::from_millis(50));
    let texts = window.integrations_texts();
    for wanted in [
        "People",
        "Sam",
        "Alex",
        "New threads",
        "Project",
        "api",
        "Remove this bot",
    ] {
        assert!(
            texts.iter().any(|text| text == wanted),
            "{wanted} in {texts:?}"
        );
    }
    let mut picks: Vec<gtk::DropDown> = Vec::new();
    for row in window.integrations_rows() {
        crate::window::find_all_for_test(row.upcast_ref(), &mut picks);
    }
    // Alex is a driver; make them an approver.
    let alex = picks
        .iter()
        .find(|pick| pick.tooltip_text().as_deref() == Some("Role of Alex"))
        .expect("Alex's role");
    assert_eq!(alex.selected(), 0);
    sent.borrow_mut().clear();
    alex.set_selected(2);
    settle(Duration::from_millis(50));
    let put = sent
        .borrow()
        .iter()
        .find_map(|(host, command)| match command {
            CommandBody::PutBot { bot } if host == &HostId::new("studio") => Some(bot.clone()),
            _ => None,
        })
        .expect("the bot put");
    let alex = &put.allow[1];
    assert!(alex.dm && alex.channels && alex.approve && !alex.owner);
}
