//! The session view in the window, fed the screenshots' demo session, with a sender that
//! records the commands instead of sending them.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gdk, glib};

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
    // What the page's sections asked the machine for.
    sent.borrow_mut().clear();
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
    fn install_provider(
        &self,
        _: HostId,
        _: herder_protocol::Provider,
        done: Box<dyn FnOnce(Result<(), String>)>,
    ) {
        done(Ok(()));
    }
    fn set_addresses(&self, _: HostId, _: Vec<String>) -> Result<(), String> {
        Ok(())
    }
    fn connect_through(&self, _: HostId, _: String, _: Box<dyn FnOnce(Result<(), String>)>) {}
    fn set_route(
        &self,
        _: HostId,
        _: String,
        _: herder_client_core::RouteChoice,
    ) -> Result<(), String> {
        Ok(())
    }
    fn wireguard_tunnels(&self) -> Vec<herder_client_core::WireGuardTunnel> {
        Vec::new()
    }
    fn import_wireguard(&self, _: String, _: String) -> Result<(), String> {
        Ok(())
    }
    fn remove_wireguard(&self, _: String) -> Result<(), String> {
        Ok(())
    }
    fn set_address_headers(
        &self,
        _: HostId,
        _: String,
        _: std::collections::HashMap<String, String>,
    ) -> Result<(), String> {
        Ok(())
    }
    fn front_door_sign_in(
        &self,
        _: HostId,
        _: String,
        _: Box<dyn FnOnce(String)>,
        _: Box<dyn FnOnce(Result<(), String>)>,
    ) {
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
    let card = "home-hub · Reached at home only · set up access from anywhere";
    until("the hubs' remote access", || {
        settle(Duration::from_millis(10));
        has(&window.hub_texts(), card)
    });
    let texts = window.hub_texts();
    let at = |wanted: &str| {
        texts
            .iter()
            .position(|text| text == wanted)
            .unwrap_or_else(|| panic!("{wanted} in {texts:?}"))
    };
    // Each hub, then the machines that sync to it, then the others, then a Remote access
    // card per hub.
    let order = [
        "Hub and machines",
        "home-hub",
        "devbox",
        "laptop",
        "office-hub",
        "studio",
        "Other machines",
        "spare",
        "Remote access",
        card,
        "office-hub · Reached at home only · set up access from anywhere",
    ];
    let places: Vec<usize> = order.iter().map(|wanted| at(wanted)).collect();
    assert!(places.is_sorted(), "{order:?} in order in {texts:?}");
    for wanted in [
        "Hub · Connected\nReachable on its network only\nKeeps session copies, secrets and provider logins",
        "On another network",
        "These don’t sync to the hub. An owner turns it on from the machine’s page.",
    ] {
        assert!(
            texts.iter().any(|text| text == wanted),
            "{wanted} in {texts:?}"
        );
    }
    // Both hubs were asked.
    let hubs: Vec<HostId> = asked
        .borrow()
        .iter()
        .map(|(host, _)| host.clone())
        .collect();
    assert!(hubs.contains(&HostId::new("home-hub")) && hubs.contains(&HostId::new("office-hub")));

    // The card opens the hub's page, titled with its name among several hubs; the owned hub
    // offers to turn its WireGuard off, the other says why it cannot say.
    let open = |name: &str| {
        window.hub_pop_to_root_for_test();
        window
            .hub_rows()
            .into_iter()
            .find(|row| {
                row.title()
                    .starts_with(&format!("Remote access, {name} · "))
            })
            .expect("the card")
            .emit_activate();
        settle(Duration::from_millis(50));
    };
    open("office-hub");
    let texts = window.hub_texts();
    for wanted in [
        "Remote access · office-hub",
        "The hub’s herder is too old for this. Update it from Hub › Updates.",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    open("home-hub");
    let texts = window.hub_texts();
    for wanted in [
        "Remote access · home-hub",
        "On, at home.example.net:51900 · not used on this device",
        "Up at hub.example.com",
        "Turn Off",
        "Change…",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }

    // Using it on this device enrolls through the client, then asks the hub again.
    let asked_before = asked.borrow().len();
    let switch = window
        .hub_rows()
        .into_iter()
        .find_map(|row| row.downcast::<adw::SwitchRow>().ok())
        .expect("the switch");
    switch.set_active(true);
    settle(Duration::from_millis(50));
    assert_eq!(*switched.borrow(), [(HostId::new("home-hub"), true)]);
    assert!(asked.borrow().len() > asked_before);

    // A machine's row opens its page.
    window.hub_pop_to_root_for_test();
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

/// A machine's settings as a daemon sends them: `mcp_servers` and `public_addresses` as given.
pub fn settings(
    mcp_servers: Vec<herder_protocol::McpServerSettings>,
    public_addresses: Vec<String>,
) -> herder_protocol::DaemonSettings {
    serde_json::from_value(serde_json::json!({
        "listen": ["0.0.0.0:7447"],
        "public_addresses": public_addresses,
        "log": { "level": "info", "format": "pretty" },
        "binaries": [],
        "failover": { "pin": false },
        "titles": { "enabled": true },
        "resources": {
            "memory_max_percent": 50, "memory_high_percent": 75, "cpu_weight": 100,
            "child_cpu_weight": 100, "nice": 0, "min_memory_available_mib": 1024,
            "max_memory_pressure": 30, "max_load_percent": 150,
        },
        "projects": { "dir": "~/Projects", "exclude": [], "setup_timeout_secs": 900 },
        "backup": { "attachments": true, "attachments_cap": 1073741824, "archive_retention_days": 30 },
        "mcp_servers": mcp_servers,
    }))
    .expect("daemon settings")
}

/// `devbox`, an owned machine linked to `home-hub`, as a machine page shows it: its
/// resources, version and round trips.
fn page_fleet() -> Vec<herder_client_core::Machine> {
    let mut fleet = two_hubs();
    let devbox = fleet
        .iter_mut()
        .find(|m| m.name == "devbox")
        .expect("devbox");
    devbox.address = Some("devbox.tail1234.ts.net:7447".to_owned());
    devbox.addresses = vec![
        "devbox.tail1234.ts.net:7447".to_owned(),
        "192.168.1.20:7447".to_owned(),
    ];
    devbox.herder_version = Some("0.27.4".to_owned());
    devbox.quality.last_rtt_ms = Some(38);
    devbox.quality.average_rtt_ms = Some(41);
    devbox.quality.min_rtt_ms = Some(30);
    devbox.quality.max_rtt_ms = Some(52);
    devbox.resources = Some(
        serde_json::from_value(serde_json::json!({
            "cpu_cores": 8, "cpu_percent": 12.0, "load_1m": 0.8,
            "memory_total_bytes": 17179869184_u64, "memory_available_bytes": 8589934592_u64,
            "running_turns": 2, "max_turns": 4, "waiting_turns": 1,
        }))
        .expect("resources"),
    );
    fleet
}

/// What a machine page asks: devbox's settings, its link to home-hub, and home-hub's sets.
fn page_answers(command: &CommandBody) -> Result<CommandResult, String> {
    let github: herder_protocol::McpServerSettings = serde_json::from_value(serde_json::json!({
        "name": "github", "enabled": true,
        "transport": { "type": "stdio", "command": "npx", "args": ["-y", "@modelcontextprotocol/server-github"] },
    }))
    .expect("a server");
    Ok(match command {
        CommandBody::GetSettings | CommandBody::SetSettings { .. } => CommandResult::Settings {
            settings: Box::new(match command {
                CommandBody::SetSettings { settings } => (**settings).clone(),
                _ => settings(vec![github], vec!["home.example.net:7447".to_owned()]),
            }),
            restart_required: false,
            data_dir: "/var/lib/herder".to_owned(),
            is_hub: false,
        },
        CommandBody::GetHubLink => CommandResult::HubLink {
            is_hub: false,
            hub: Some(herder_protocol::LinkedHub {
                address: "127.0.0.1:7447".to_owned(),
                fingerprint: "ab".repeat(32),
                backup: true,
                secrets: true,
                cliproxyapi: None,
            }),
            volume: None,
            local_hub: false,
        },
        CommandBody::ListSecrets => CommandResult::Secrets {
            sets: vec![
                herder_protocol::SecretSet {
                    name: "prod".to_owned(),
                    hosts: vec![HostId::new("devbox")],
                    host_use: Vec::new(),
                },
                herder_protocol::SecretSet {
                    name: "ci".to_owned(),
                    hosts: Vec::new(),
                    host_use: Vec::new(),
                },
            ],
            secrets: Vec::new(),
        },
        _ => CommandResult::Applied,
    })
}

#[gtk::test]
fn a_machine_page_shows_its_sections_and_sends_their_changes() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent: Rc<RefCell<Vec<(HostId, CommandBody)>>> = Rc::default();
    let log = Rc::clone(&sent);
    window.set_sender(Rc::new(move |host_id: HostId, command| {
        log.borrow_mut().push((host_id, command.clone()));
        Box::pin(async move { page_answers(&command) })
    }));
    window.set_ops(Rc::new(FakeOps(Rc::default())));
    let fleet = page_fleet();
    window.show_machines(&fleet);
    window.pick_for_test(crate::lists::Section::Hub);
    window.root().present();
    window.open_machine(&HostId::new("devbox"));
    until("the machine's answers", || {
        has(&window.hub_texts(), "1 set granted to this machine")
    });
    let texts = window.hub_texts();
    for wanted in [
        "MCP servers",
        "github",
        "npx -y @modelcontextprotocol/server-github",
        "Capacity",
        "Turns at once",
        "16 GB, 8 cores · about 6 fit",
        "1 waiting",
        "Backup",
        "Back up sessions",
        "Secrets",
        "Secrets from home-hub",
        "Fetch secrets",
        "Public addresses",
        "home.example.net:7447",
        "Connection",
        "Route",
        "Tailscale · WebSocket",
        "38 ms · 41 ms on average",
        "Name on this device",
        "Addresses",
        "Connected through devbox.tail1234.ts.net:7447",
        "Fast: 41 ms on average",
        "herder",
        "0.27.4",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    // Backs up to the hub this device pairs with, by its fingerprint.
    assert!(
        texts.iter().any(|t| t.starts_with("Backs up to ")),
        "{texts:?}"
    );

    // The server's switch turns it off on the machine, from what the machine has then.
    sent.borrow_mut().clear();
    let mut switches: Vec<gtk::Switch> = Vec::new();
    for row in window.hub_rows() {
        crate::window::find_all_for_test(row.upcast_ref(), &mut switches);
    }
    let github = switches
        .iter()
        .find(|s| s.tooltip_text().as_deref() == Some("github enabled"))
        .expect("github's switch");
    github.set_active(false);
    until("the change", || {
        sent.borrow()
            .iter()
            .any(|(_, c)| matches!(c, CommandBody::SetSettings { .. }))
    });
    let saved = sent
        .borrow()
        .iter()
        .find_map(|(host, command)| match command {
            CommandBody::SetSettings { settings } if host == &HostId::new("devbox") => {
                Some(settings.mcp_servers.clone())
            }
            _ => None,
        })
        .expect("the servers saved");
    assert_eq!(saved.len(), 1);
    assert!(!saved[0].enabled);

    // The turn limit is sent as it is picked.
    sent.borrow_mut().clear();
    let mut spins: Vec<gtk::SpinButton> = Vec::new();
    for row in window.hub_rows() {
        crate::window::find_all_for_test(row.upcast_ref(), &mut spins);
    }
    spins.first().expect("the turn limit").set_value(6.0);
    until("the limit", || {
        sent.borrow()
            .iter()
            .any(|(_, c)| matches!(c, CommandBody::SetResourceLimits { max_turns: 6 }))
    });
}

/// The dialog of type `D` the window shows.
fn shown_dialog<D: IsA<gtk::Widget>>(window: &MainWindow) -> D {
    let mut found: Vec<D> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut found);
    found.pop().expect("the dialog")
}

/// The keys the cheat sheet shows, as `(title, key)`.
fn cheat_sheet_keys(window: &MainWindow) -> Vec<(String, String)> {
    window.act("win.cheat-sheet");
    let sheet: adw::Dialog = shown_dialog(window);
    assert_eq!(sheet.title(), "Keyboard Shortcuts");
    let mut caps: Vec<gtk::ShortcutLabel> = Vec::new();
    crate::window::find_all_for_test(sheet.upcast_ref(), &mut caps);
    let keys = caps
        .iter()
        .map(|caps| {
            let row = caps.parent().expect("its row");
            let title = row
                .first_child()
                .and_downcast::<gtk::Label>()
                .expect("its title");
            (
                title.label().to_string(),
                caps.accelerator()
                    .map(|key| key.to_string())
                    .unwrap_or_default(),
            )
        })
        .collect();
    sheet.close();
    keys
}

#[gtk::test]
fn the_cheat_sheet_lists_every_shortcut_by_group_with_its_key() {
    let (window, _) = open("idle");
    window.present();
    let keys = cheat_sheet_keys(&window);
    let key = |title: &str| {
        keys.iter()
            .find(|(each, _)| each == title)
            .map(|(_, key)| key.as_str())
    };
    assert_eq!(key("New Session"), Some("<Control>n"));
    assert_eq!(key("Reconnect"), Some("<Control>r"));
    assert_eq!(key("Keyboard Shortcuts"), Some("<Control>slash"));
    assert_eq!(
        key("Collapse or Expand the Sidebar"),
        Some("<Shift><Control>backslash")
    );
    assert_eq!(key("Board"), Some("<Control>1"));
    assert_eq!(key("Integrations"), Some("<Control>4"));
    assert_eq!(key("Send"), Some("Return"));
    assert_eq!(key("New Line"), Some("<Shift>Return"));

    window.act("win.cheat-sheet");
    let texts = window.window_texts();
    for heading in [
        "GENERAL",
        "VIEW",
        "GO",
        "COMPOSER",
        "Change them in Settings (Ctrl+,)",
    ] {
        assert!(has(&texts, heading), "{heading} in {texts:?}");
    }
}

#[gtk::test]
fn settings_rebinds_clears_resets_and_refuses_a_key_another_has() {
    use glib::translate::IntoGlib;

    let (window, _) = open("idle");
    window.present();
    window.act("win.settings");
    let settings: adw::PreferencesDialog = shown_dialog(&window);
    let row_buttons = |title: &str| {
        let mut rows: Vec<adw::ActionRow> = Vec::new();
        crate::window::find_all_for_test(settings.upcast_ref(), &mut rows);
        let row = rows
            .into_iter()
            .find(|row| row.title() == title)
            .expect("the shortcut's row");
        let mut buttons: Vec<gtk::Button> = Vec::new();
        crate::window::find_all_for_test(row.upcast_ref(), &mut buttons);
        // The recorder, Clear and the reset.
        (buttons[0].clone(), buttons[1].clone(), buttons[2].clone())
    };
    let press = |key: gdk::Key, modifiers: gdk::ModifierType| {
        let keys = settings
            .observe_controllers()
            .into_iter()
            .filter_map(|controller| controller.ok().and_downcast::<gtk::EventControllerKey>())
            .next_back()
            .expect("the recorder's keys");
        keys.emit_by_name::<bool>("key-pressed", &[&key.into_glib(), &0u32, &modifiers]);
    };
    let restore = || {
        let mut buttons: Vec<gtk::Button> = Vec::new();
        crate::window::find_all_for_test(settings.upcast_ref(), &mut buttons);
        buttons
            .into_iter()
            .find(|button| button.label().as_deref() == Some("Restore Defaults"))
            .expect("Restore Defaults")
    };
    let (record, _, reset) = row_buttons("Reconnect");
    assert!(!reset.is_sensitive());
    assert!(!restore().is_sensitive());

    // Ctrl+N is New Session's: refused, saying so.
    record.emit_clicked();
    assert_eq!(record.label().as_deref(), Some("Press Shortcut"));
    press(gdk::Key::n, gdk::ModifierType::CONTROL_MASK);
    assert!(
        has(
            &window.window_texts(),
            "Ctrl+N is New Session’s. Change that one first."
        ),
        "{:?}",
        window.window_texts()
    );

    // Ctrl+Shift+R is free: Reconnect has it now, in the cheat sheet too.
    record.emit_clicked();
    press(gdk::Key::Control_L, gdk::ModifierType::CONTROL_MASK);
    press(
        gdk::Key::R,
        gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK,
    );
    assert!(reset.is_sensitive());
    assert!(restore().is_sensitive());
    settings.close();
    let keys = cheat_sheet_keys(&window);
    assert!(keys.contains(&("Reconnect".to_owned(), "<Shift><Control>r".to_owned())));

    window.act("win.settings");
    let settings: adw::PreferencesDialog = shown_dialog(&window);
    let mut rows: Vec<adw::ActionRow> = Vec::new();
    crate::window::find_all_for_test(settings.upcast_ref(), &mut rows);
    let mut buttons: Vec<gtk::Button> = Vec::new();
    let hub = rows
        .iter()
        .find(|row| row.title() == "Hub")
        .expect("Hub's row");
    crate::window::find_all_for_test(hub.upcast_ref(), &mut buttons);
    // Clear: Hub has no key, and its recorder offers to record one.
    buttons[1].emit_clicked();
    assert_eq!(buttons[0].label().as_deref(), Some("Record Shortcut"));
    assert!(!buttons[1].is_sensitive());
    settings.close();
    assert!(cheat_sheet_keys(&window).contains(&("Hub".to_owned(), String::new())));

    // Reset puts Reconnect back; Restore Defaults puts back the rest.
    window.act("win.settings");
    let settings: adw::PreferencesDialog = shown_dialog(&window);
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(settings.upcast_ref(), &mut buttons);
    let mut rows: Vec<adw::ActionRow> = Vec::new();
    crate::window::find_all_for_test(settings.upcast_ref(), &mut rows);
    let reconnect = rows
        .iter()
        .find(|row| row.title() == "Reconnect")
        .expect("its row");
    let mut its: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(reconnect.upcast_ref(), &mut its);
    its[2].emit_clicked();
    buttons
        .iter()
        .find(|button| button.label().as_deref() == Some("Restore Defaults"))
        .expect("Restore Defaults")
        .emit_clicked();
    settings.close();
    let keys = cheat_sheet_keys(&window);
    assert!(keys.contains(&("Reconnect".to_owned(), "<Control>r".to_owned())));
    assert!(keys.contains(&("Hub".to_owned(), "<Control>3".to_owned())));
}

#[gtk::test]
fn the_go_and_view_shortcuts_pick_their_section_and_fold_the_sidebar() {
    let (window, _) = open("idle");
    window.act("win.go-hub");
    assert_eq!(window.main_page(), "hub");
    window.act("win.go-chats");
    assert_eq!(window.main_page(), "tasks");
    assert_eq!(window.list_title().0, "Chats");
    window.act("win.go-board");
    assert_eq!(window.list_title().0, "Board");
    let shown = window.shows_sidebar();
    window.act("win.toggle-sidebar");
    assert_eq!(window.shows_sidebar(), !shown);
}

/// The commands a window sent, with their machines.
type Sent = Rc<RefCell<Vec<(HostId, CommandBody)>>>;

/// A window over the skills fleet, and the commands it sends with their machines.
fn skills_window() -> (MainWindow, Sent) {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&sent);
    window.set_sender(Rc::new(move |host_id, command| {
        log.borrow_mut().push((host_id, command));
        Box::pin(async { Ok(CommandResult::Applied) })
    }));
    window.show_machines(&crate::screenshots::skills_fleet());
    window.root().present();
    (window, sent)
}

/// The dialog the window shows on top.
fn top_dialog(window: &MainWindow) -> adw::Dialog {
    let mut found: Vec<adw::Dialog> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut found);
    found.pop().expect("the dialog")
}

/// The entry row titled `title` in `widget`.
fn entry(widget: &impl IsA<gtk::Widget>, title: &str) -> adw::EntryRow {
    let mut rows: Vec<adw::EntryRow> = Vec::new();
    crate::window::find_all_for_test(widget.upcast_ref(), &mut rows);
    rows.into_iter()
        .find(|row| row.title() == title)
        .unwrap_or_else(|| panic!("no entry {title}"))
}

#[gtk::test]
fn skills_lists_the_library_and_its_switches_and_writes_through_the_sheets() {
    let (window, sent) = skills_window();
    window.pick_for_test(crate::lists::Section::Skills);
    let skills = window.skills();
    assert_eq!(skills.tab_titles(), ["Library 2", "Account 1", "Project 1"]);
    let texts = skills.texts();
    for wanted in [
        "review-pr",
        "Review a pull request for bugs and style",
        "Claude, Codex",
        "git@github.com:acme/skills.git",
        "laptop is behind",
        "pdf",
        "Claude (work) · devbox",
        "release-notes",
        ".claude/skills/release-notes",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }

    // review-pr's switch on laptop turns it on there only; deploy is not on laptop yet.
    let rows = skills.rows(crate::skills::Tab::Library);
    let switch = rows
        .iter()
        .filter_map(|row| row.clone().downcast::<adw::SwitchRow>().ok())
        .find(|row| {
            row.title() == "laptop"
                && row
                    .parent()
                    .and_then(|p| p.ancestor(adw::ExpanderRow::static_type()))
                    .and_downcast::<adw::ExpanderRow>()
                    .is_some_and(|e| e.title() == "review-pr")
        })
        .expect("review-pr on laptop");
    assert!(!switch.is_active());
    switch.set_active(true);
    until("the switch is sent", || !sent.borrow().is_empty());
    assert_eq!(
        sent.borrow().last(),
        Some(&(
            HostId::new("laptop"),
            CommandBody::SetSkillEnabled {
                name: "review-pr".to_owned(),
                enabled: true
            }
        ))
    );
    assert!(has(&skills.texts(), "laptop is behind; pull to get deploy"));

    // New Skill writes a SKILL.md through devbox, which laptop pulls from.
    let (pull, import, new_skill) = skills.header_buttons();
    assert!(pull.is_visible() && import.is_visible() && new_skill.is_visible());
    new_skill.emit_clicked();
    let editor: adw::Dialog = top_dialog(&window);
    assert!(has(&window.window_texts(), "Agents use it as `$name`."));
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(editor.upcast_ref(), &mut buttons);
    let save = buttons
        .into_iter()
        .find(|b| b.label().as_deref() == Some("Save"))
        .expect("Save");
    assert!(!save.is_sensitive());
    entry(&editor, "Name").set_text("Bad Name");
    entry(&editor, "Description").set_text("Summarise a thread");
    assert!(!save.is_sensitive());
    entry(&editor, "Name").set_text("summarise");
    assert!(save.is_sensitive());
    sent.borrow_mut().clear();
    save.emit_clicked();
    until("the skill is sent", || !sent.borrow().is_empty());
    let (host_id, command) = sent.borrow()[0].clone();
    assert_eq!(host_id, HostId::new("devbox"));
    let CommandBody::PutSkill { name, files } = command else {
        panic!("{command:?}");
    };
    assert_eq!(name, "summarise");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "SKILL.md");
    assert_eq!(
        String::from_utf8_lossy(&files[0].data.0),
        "---\nname: summarise\ndescription: Summarise a thread\n---\n\n\n"
    );
    assert_eq!(sent.borrow().len(), 1);

    // Import from git.
    import.emit_clicked();
    let sheet: adw::Dialog = top_dialog(&window);
    let mut toggles: Vec<gtk::ToggleButton> = Vec::new();
    crate::window::find_all_for_test(sheet.upcast_ref(), &mut toggles);
    toggles
        .iter()
        .find(|t| t.label().as_deref() == Some("Git"))
        .expect("Git")
        .set_active(true);
    entry(&sheet, "https://github.com/you/skills.git").set_text("https://github.com/acme/more.git");
    entry(
        &sheet,
        "skills/review-pr, or empty for the whole repository",
    )
    .set_text("skills/lint");
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(sheet.upcast_ref(), &mut buttons);
    sent.borrow_mut().clear();
    buttons
        .into_iter()
        .find(|b| b.label().as_deref() == Some("Import"))
        .expect("Import")
        .emit_clicked();
    until("the import is sent", || !sent.borrow().is_empty());
    assert_eq!(
        sent.borrow()[0].1,
        CommandBody::ImportSkill {
            git_url: "https://github.com/acme/more.git".to_owned(),
            path: Some("skills/lint".to_owned()),
        }
    );

    // Delete, once confirmed.
    let mut buttons: Vec<gtk::Button> = Vec::new();
    for row in skills.rows(crate::skills::Tab::Library) {
        crate::window::find_all_for_test(row.upcast_ref(), &mut buttons);
    }
    buttons
        .iter()
        .find(|b| b.tooltip_text().as_deref() == Some("Delete deploy"))
        .expect("Delete deploy")
        .emit_clicked();
    assert!(has(&window.window_texts(), "Delete deploy?"));
    sent.borrow_mut().clear();
    window.respond("delete");
    until("the delete is sent", || !sent.borrow().is_empty());
    assert_eq!(
        sent.borrow()[0],
        (
            HostId::new("devbox"),
            CommandBody::DeleteSkill {
                name: "deploy".to_owned()
            }
        )
    );
}

#[gtk::test]
fn a_projects_settings_show_where_it_is_and_send_their_changes() {
    let (window, sent) = skills_window();
    window.pick_for_test(crate::lists::Section::Project(
        herder_protocol::ProjectId::new("github.com/acme/web"),
    ));
    let settings = window.open_project_settings_for_test();
    assert_eq!(settings.subtitle(), "On 1 machine · github.com/acme/web");
    let texts = window.window_texts();
    for wanted in [
        "Appearance",
        "None found in the clone",
        "New sessions",
        "What agents may do without asking",
        "Most room left",
        "Machines",
        "/home/dev/src/web",
        "1 session",
        "Not cloned · clones git@github.com:acme/web.git into its projects folder",
        "1 checked-in skill",
        "Danger zone",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    let rows = settings.rows();
    let private = rows
        .iter()
        .filter_map(|row| row.clone().downcast::<adw::SwitchRow>().ok())
        .find(|row| row.title() == "Keep artifacts private")
        .expect("the switch");
    private.set_active(true);
    until("the settings are sent", || !sent.borrow().is_empty());
    assert!(matches!(
        &sent.borrow()[0],
        (host, CommandBody::SetProjectSettings { name: Some(name), private_artifacts: true, .. })
            if host == &HostId::new("devbox") && name == "web"
    ));

    // laptop can clone it.
    let mut buttons: Vec<gtk::Button> = Vec::new();
    for row in &rows {
        crate::window::find_all_for_test(row.upcast_ref(), &mut buttons);
    }
    sent.borrow_mut().clear();
    buttons
        .iter()
        .find(|b| b.label().as_deref() == Some("Clone"))
        .expect("Clone")
        .emit_clicked();
    until("the clone is sent", || !sent.borrow().is_empty());
    assert_eq!(
        sent.borrow()[0],
        (
            HostId::new("laptop"),
            CommandBody::CloneProject {
                url: "git@github.com:acme/web.git".to_owned(),
                path: None
            }
        )
    );
}

/// A widget's labels and rows' titles, in order.
fn dialog_texts(dialog: &adw::Dialog) -> Vec<String> {
    let mut labels: Vec<gtk::Label> = Vec::new();
    crate::window::find_all_for_test(dialog.upcast_ref(), &mut labels);
    labels
        .iter()
        .filter(|label| label.is_visible())
        .map(|label| label.label().to_string())
        .collect()
}

/// `studio` with trash-can's people as [`trash_can`] has them, what it remembers, and a
/// conversation it started for Kim in #general.
fn bot_people_window() -> (MainWindow, Rc<RefCell<Vec<CommandBody>>>) {
    use crate::lists::tests::bot_head;
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&sent);
    window.set_sender(Rc::new(move |_: HostId, command: CommandBody| {
        log.borrow_mut().push(command.clone());
        Box::pin(async move {
            let fact = serde_json::json!({
                "id": "f1", "text": "Ada leads payments", "learned_at": "2026-12-01T00:00:00Z",
                "by": "Ada", "place": { "type": "channel", "name": "infra" },
            });
            let memory = |facts: Vec<serde_json::Value>| CommandResult::BotMemory {
                bot_id: herder_protocol::BotId::new("trash-can"),
                memory: serde_json::from_value(serde_json::json!({ "facts": facts }))
                    .expect("a memory"),
            };
            Ok(match command {
                CommandBody::ListBots => CommandResult::Bots {
                    bots: vec![trash_can()],
                },
                CommandBody::GetBotMemory { .. } => memory(vec![fact]),
                CommandBody::SetBotFact { text, .. } => memory(vec![
                    fact,
                    serde_json::json!({
                        "id": "f2", "text": text, "learned_at": "2026-12-02T00:00:00Z",
                    }),
                ]),
                CommandBody::ListPeople => CommandResult::People {
                    people: vec![
                        serde_json::from_value(serde_json::json!({
                            "person_id": "p-alex", "name": "Alex Doe", "role": "member",
                            "passkeys": [], "devices": [],
                        }))
                        .expect("a person"),
                    ],
                },
                _ => CommandResult::Applied,
            })
        })
    }));
    let mut fleet = bot_fleet();
    fleet[0].sessions = vec![bot_head(
        "b1",
        "trash-can",
        "Kim",
        herder_protocol::BotPlace::Channel {
            name: "general".to_owned(),
        },
    )];
    window.show_machines(&fleet);
    window.root().present();
    (window, sent)
}

#[gtk::test]
fn a_bots_person_sheet_changes_their_switches_and_herder_user() {
    let (window, sent) = bot_people_window();
    window.pick_for_test(crate::lists::Section::Integrations);
    until("the bots", || {
        has(&window.integrations_texts(), "trash-can")
    });
    window.open_bot(
        &HostId::new("studio"),
        &herder_protocol::BotId::new("trash-can"),
    );
    until("the memory", || {
        has(&window.integrations_texts(), "No instructions · 1 fact")
    });
    window
        .integrations_rows()
        .iter()
        .find(|row| row.title() == "Alex")
        .expect("Alex's row")
        .emit_activate();
    let sheet = top_dialog(&window);
    until("the machine's people", || {
        sent.borrow().contains(&CommandBody::ListPeople)
    });
    settle(Duration::from_millis(50));
    let texts = dialog_texts(&sheet);
    for wanted in [
        "Alex",
        "U04ALEX002",
        "Message the bot directly",
        "Alex’s DMs to trash-can start sessions",
        "May bind channels to projects and change trash-can’s memory from chat",
        "herder user",
        "Role: Driver",
        "Remove Alex",
        "Done",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    let mut switches: Vec<adw::SwitchRow> = Vec::new();
    crate::window::find_all_for_test(sheet.upcast_ref(), &mut switches);
    let on: Vec<bool> = switches.iter().map(|s| s.is_active()).collect();
    assert_eq!(on, [true, true, false, false, false]);
    sent.borrow_mut().clear();
    switches[3].set_active(true);
    let mut picks: Vec<adw::ComboRow> = Vec::new();
    crate::window::find_all_for_test(sheet.upcast_ref(), &mut picks);
    picks[0].set_selected(1);
    settle(Duration::from_millis(50));
    let puts: Vec<herder_protocol::Bot> = sent
        .borrow()
        .iter()
        .filter_map(|command| match command {
            CommandBody::PutBot { bot } => Some((**bot).clone()),
            _ => None,
        })
        .collect();
    assert!(puts[0].allow[1].notify);
    let last = puts.last().expect("a put");
    assert!(last.allow[1].notify);
    assert_eq!(
        last.allow[1].user_id.as_ref().map(|id| id.as_str()),
        Some("p-alex")
    );
    assert!(has(&dialog_texts(&sheet), "Role: Custom"));
}

#[gtk::test]
fn a_bots_instructions_and_memory_open_in_one_sheet() {
    let (window, sent) = bot_people_window();
    window.pick_for_test(crate::lists::Section::Integrations);
    until("the bots", || {
        has(&window.integrations_texts(), "trash-can")
    });
    window.open_bot(
        &HostId::new("studio"),
        &herder_protocol::BotId::new("trash-can"),
    );
    until("the memory", || {
        has(&window.integrations_texts(), "No instructions · 1 fact")
    });
    window
        .integrations_rows()
        .iter()
        .find(|row| row.title() == "Instructions &amp; memory")
        .expect("the knowledge row")
        .emit_activate();
    let sheet = top_dialog(&window);
    until("the facts", || {
        has(&dialog_texts(&sheet), "Ada leads payments")
    });
    let texts = dialog_texts(&sheet);
    for wanted in [
        "Instructions & memory",
        "Instructions",
        "Markdown. Every new session the bot starts is told these first.",
        "Memory · 1 of 40",
        "Learned from Ada in #infra",
        "People can also tell the bot to remember or forget things in chat.",
        "Clear memory…",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    let mut entries: Vec<adw::EntryRow> = Vec::new();
    crate::window::find_all_for_test(sheet.upcast_ref(), &mut entries);
    let add = entries
        .iter()
        .find(|row| row.title() == "Add a fact, such as who leads a team")
        .expect("the add row");
    add.set_text("Releases go out on Tuesdays");
    add.emit_by_name::<()>("apply", &[]);
    until("the new fact", || {
        has(&dialog_texts(&sheet), "Memory · 2 of 40")
    });
    assert!(sent.borrow().iter().any(|command| matches!(
        command,
        CommandBody::SetBotFact { fact_id: None, text, .. } if text == "Releases go out on Tuesdays"
    )));
}

#[gtk::test]
fn bots_list_the_bots_conversations_by_bot() {
    let (window, _) = bot_people_window();
    window.pick_for_test(crate::lists::Section::Bots(None));
    settle(Duration::from_millis(200));
    assert_eq!(window.list_title().0, "Bots");
    let texts = window.list_texts();
    for wanted in ["TRASH-CAN", "Title of b1", "Kim · #general"] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    let sidebar = window.sidebar_texts();
    // laptop's ops, offline, then studio's trash-can.
    let at = sidebar.iter().position(|t| t == "Bots").expect("Bots");
    assert_eq!(sidebar[at + 1..at + 3], ["ops", "trash-can"]);
    // Each bot's row filters Bots to its own.
    window.pick_for_test(crate::lists::Section::Bots(Some((
        HostId::new("studio"),
        herder_protocol::BotId::new("trash-can"),
    ))));
    settle(Duration::from_millis(200));
    assert_eq!(window.list_title().0, "trash-can");
    // Kept out of its project.
    window.pick_for_test(crate::lists::Section::Project(
        herder_protocol::ProjectId::new("p-api"),
    ));
    settle(Duration::from_millis(200));
    assert!(!has(&window.list_texts(), "Title of b1"));
}

/// A hub reached through its tunnel, a machine pinned to the hub's relay, one on Tailscale,
/// one at home: as the Mac's Remote access screenshots show it.
pub fn remote_fleet() -> Vec<herder_client_core::Machine> {
    use crate::lists::tests::machine;
    let host = |id: &str, relay: bool| -> herder_protocol::FleetHost {
        serde_json::from_value(serde_json::json!({ "host_id": id, "host_name": id, "online": true, "last_seen": "2026-11-01T00:00:00Z", "relay": relay }))
            .expect("a host")
    };
    let connected = |machine: &mut herder_client_core::Machine, address: &str, rtt: u32| {
        machine.address = Some(address.to_owned());
        machine.quality.last_rtt_ms = Some(rtt);
        machine.quality.average_rtt_ms = Some(rtt);
    };
    let mut hub = machine("herder-hub-0", "herder-hub-0", Vec::new());
    hub.hosts = vec![
        host("work-mbp", true),
        host("trash-can-01", true),
        host("draugelis", false),
    ];
    hub.addresses = vec![
        "192.168.1.4:7448".to_owned(),
        "wss://hub.example.com".to_owned(),
    ];
    connected(&mut hub, "wss://hub.example.com", 20);
    hub.address_headers.insert(
        "wss://hub.example.com".to_owned(),
        vec![
            "cf-access-client-id".to_owned(),
            "cf-access-client-secret".to_owned(),
        ],
    );
    let mut work = machine("work-mbp", "work-mbp", Vec::new());
    work.addresses = vec![
        "work.tail1.ts.net:7447".to_owned(),
        "hub://herder-hub-0".to_owned(),
    ];
    connected(&mut work, "hub://herder-hub-0", 12);
    work.pinned_address = Some("hub://herder-hub-0".to_owned());
    let mut can = machine("trash-can-01", "trash-can-01", Vec::new());
    can.addresses = vec!["can.tail1.ts.net:7447".to_owned()];
    connected(&mut can, "can.tail1.ts.net:7447", 38);
    let mut draugelis = machine("draugelis", "draugelis", Vec::new());
    draugelis.addresses = vec!["172.20.40.12:7447".to_owned()];
    connected(&mut draugelis, "172.20.40.12:7447", 61);
    vec![work, can, draugelis, hub]
}

/// What the hub of [`remote_fleet`] says of its remote access: its WireGuard on, to an owner.
pub fn remote_answers(command: &CommandBody) -> Result<CommandResult, String> {
    Ok(match command {
        CommandBody::GetRemoteAccess | CommandBody::SetRemoteAccess { .. } => {
            CommandResult::RemoteAccess {
                remote_access: Box::new(
                    serde_json::from_value(serde_json::json!({
                        "settings": { "wireguard": { "port": 51900, "endpoint": "home.example.net:51900" } },
                        "wireguard": { "endpoint": "home.example.net:51900", "enrolled": true },
                    }))
                    .expect("remote access"),
                ),
            }
        }
        CommandBody::ListSecrets => CommandResult::Secrets {
            sets: Vec::new(),
            secrets: Vec::new(),
        },
        _ => CommandResult::Applied,
    })
}

/// The client as Remote access drives it, each call logged.
pub struct RemoteOps(pub Rc<RefCell<Vec<String>>>);

impl crate::machines::MachineOps for RemoteOps {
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
    fn set_hub_wireguard(&self, _: HostId, _: bool, done: Box<dyn FnOnce(Result<(), String>)>) {
        done(Ok(()));
    }
    fn install_provider(
        &self,
        host_id: HostId,
        provider: herder_protocol::Provider,
        done: Box<dyn FnOnce(Result<(), String>)>,
    ) {
        self.0
            .borrow_mut()
            .push(format!("install {} {}", provider.as_str(), host_id));
        done(Ok(()));
    }
    fn set_addresses(&self, host_id: HostId, addresses: Vec<String>) -> Result<(), String> {
        self.0
            .borrow_mut()
            .push(format!("addresses {host_id} {}", addresses.join(" ")));
        Ok(())
    }
    fn connect_through(&self, _: HostId, _: String, _: Box<dyn FnOnce(Result<(), String>)>) {}
    fn set_route(
        &self,
        host_id: HostId,
        address: String,
        choice: herder_client_core::RouteChoice,
    ) -> Result<(), String> {
        self.0
            .borrow_mut()
            .push(format!("route {host_id} {address} {choice:?}"));
        Ok(())
    }
    fn wireguard_tunnels(&self) -> Vec<herder_client_core::WireGuardTunnel> {
        vec![herder_client_core::WireGuardTunnel {
            id: "home-router".to_owned(),
            name: "Home router".to_owned(),
            endpoint: "home.example.net:51821".to_owned(),
            addresses: vec!["10.8.0.2/32".to_owned()],
            allowed_ips: vec!["172.20.40.0/24".to_owned()],
            kind: herder_client_core::WireGuardKind::Imported,
            up: true,
        }]
    }
    fn import_wireguard(&self, name: String, config: String) -> Result<(), String> {
        if !config.contains("[Peer]") {
            return Err("the config has no [Peer]".to_owned());
        }
        self.0.borrow_mut().push(format!("import {name}"));
        Ok(())
    }
    fn remove_wireguard(&self, id: String) -> Result<(), String> {
        self.0.borrow_mut().push(format!("remove {id}"));
        Ok(())
    }
    fn set_address_headers(
        &self,
        host_id: HostId,
        address: String,
        headers: std::collections::HashMap<String, String>,
    ) -> Result<(), String> {
        let mut names: Vec<String> = headers
            .into_iter()
            .map(|(n, v)| format!("{n}={v}"))
            .collect();
        names.sort();
        self.0
            .borrow_mut()
            .push(format!("headers {host_id} {address} {}", names.join(" ")));
        Ok(())
    }
    fn front_door_sign_in(
        &self,
        _: HostId,
        _: String,
        _: Box<dyn FnOnce(String)>,
        _: Box<dyn FnOnce(Result<(), String>)>,
    ) {
    }
}

/// Every widget of type `W` in the window, dialogs too.
fn all_in<W: IsA<gtk::Widget>>(window: &MainWindow) -> Vec<W> {
    let mut found = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut found);
    found
}

#[gtk::test]
fn remote_access_reads_the_fleets_reach_and_changes_its_routes() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&sent);
    window.set_sender(Rc::new(move |_: HostId, command: CommandBody| {
        log.borrow_mut().push(command.clone());
        Box::pin(async move { remote_answers(&command) })
    }));
    let calls = Rc::new(RefCell::new(Vec::new()));
    window.set_ops(Rc::new(RemoteOps(Rc::clone(&calls))));
    window.show_machines(&remote_fleet());
    window.pick_for_test(crate::lists::Section::Hub);
    window.root().present();
    let summary = "Reachable from anywhere through the hub";
    until("the remote access card", || {
        has(&window.hub_texts(), summary)
    });
    window
        .hub_rows()
        .into_iter()
        .find(|row| row.title() == format!("Remote access, {summary}"))
        .expect("the card")
        .emit_activate();
    settle(Duration::from_millis(50));

    // The summary, then the hub's facts and each machine's route, then the tabs.
    let texts = window.hub_texts();
    for wanted in [
        "Remote access",
        summary,
        "All 4 connected · 4 routes · 12–61 ms",
        "Public address",
        "hub.example.com",
        "Connected through it now",
        "Sends cf-access-client-id, cf-access-client-secret",
        "trash-can-01 and work-mbp",
        "Public addresses and proxy headers are set on herder-hub-0’s page.",
        "Open herder-hub-0",
        "Your VPN",
        "Hub WireGuard",
        "Cloudflare",
        "Tailscale & others",
        "WireGuard configs",
        "1 config · up now",
        "Home router",
        "Import Another…",
        "On, at home.example.net:51900 · this device uses it away from home",
        "These carry herder by themselves once they reach your machines: nothing to set up here.",
        "On 2 machines · 1 answers on it now",
        "Every connection is end-to-end encrypted to the machine, whatever carries it. None of these is required: use any, or none.",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    // The hub's facts and the machines show once the summary is open.
    let rows = window.hub_rows();
    let machine_row = rows
        .iter()
        .find(|row| row.title() == "work-mbp")
        .expect("work-mbp's routes");
    assert!(!machine_row.is_visible());
    let summary_row = rows
        .iter()
        .find_map(|row| row.clone().downcast::<adw::ExpanderRow>().ok())
        .expect("the summary");
    summary_row.set_expanded(true);
    assert!(machine_row.is_visible());
    let texts = window.hub_texts();
    for wanted in [
        "Through herder-hub-0 · 12 ms · pinned",
        "Tailscale · 38 ms",
        "Local network · 61 ms",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }

    // A route is pinned, disabled or moved through its menu.
    let menus: Vec<gtk::MenuButton> = all_in(&window);
    let menu = menus
        .iter()
        .find(|m| m.tooltip_text().as_deref() == Some("How this route is used"))
        .expect("a route's menu");
    assert_eq!(menu.label().as_deref(), Some("Auto"));
    menu.activate_action("route.choice", Some(&"disabled".to_variant()))
        .expect("the choice");
    menu.activate_action("route.later", None).expect("later");
    assert_eq!(
        *calls.borrow(),
        [
            "route work-mbp work.tail1.ts.net:7447 Disabled",
            "addresses work-mbp hub://herder-hub-0 work.tail1.ts.net:7447",
        ]
    );
    calls.borrow_mut().clear();

    // A config is imported from its text, after a refusal shows in the dialog.
    let import: Vec<gtk::Button> = all_in(&window);
    import
        .iter()
        .find(|b| b.label().as_deref() == Some("Import Another…"))
        .expect("Import Another…")
        .emit_clicked();
    settle(Duration::from_millis(50));
    let views: Vec<gtk::TextView> = all_in(&window);
    let text = views.last().expect("the config's text");
    text.buffer().set_text("[Interface]");
    let entries: Vec<adw::EntryRow> = all_in(&window);
    entries
        .iter()
        .find(|e| e.title() == "Name, e.g. Home router")
        .expect("the name")
        .set_text("Office");
    let buttons: Vec<gtk::Button> = all_in(&window);
    let save = buttons
        .iter()
        .find(|b| b.label().as_deref() == Some("Import"))
        .expect("Import")
        .clone();
    save.emit_clicked();
    assert!(has(&window.window_texts(), "the config has no [Peer]"));
    text.buffer().set_text("[Interface]\n[Peer]");
    save.emit_clicked();
    settle(Duration::from_millis(50));
    assert_eq!(*calls.borrow(), ["import Office"]);
    calls.borrow_mut().clear();

    // Turning the hub's WireGuard off keeps the rest of its settings.
    let buttons: Vec<gtk::Button> = all_in(&window);
    buttons
        .iter()
        .find(|b| b.label().as_deref() == Some("Turn Off"))
        .expect("Turn Off")
        .emit_clicked();
    settle(Duration::from_millis(50));
    assert!(sent.borrow().iter().any(|command| matches!(
        command,
        CommandBody::SetRemoteAccess { settings } if settings.wireguard.is_none()
    )));
}

#[gtk::test]
fn proxy_headers_are_typed_as_name_value_lines() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    window.root().present();
    let calls = Rc::new(RefCell::new(Vec::new()));
    crate::remote_page::address_headers(
        &window.root(),
        Rc::new(RemoteOps(Rc::clone(&calls))),
        &HostId::new("herder-hub-0"),
        "wss://hub.example.com",
        &[
            "cf-access-client-secret".to_owned(),
            "cf-access-client-id".to_owned(),
        ],
    );
    settle(Duration::from_millis(50));
    let texts = window.window_texts();
    for wanted in [
        "Proxy headers",
        "wss://hub.example.com",
        "Headers",
        "Sends cf-access-client-id, cf-access-client-secret now. Saving replaces them.",
        "Kept on this device only, never sent to the machine.",
        "Remove",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    let views: Vec<gtk::TextView> = all_in(&window);
    let text = views.last().expect("the headers");
    let buttons: Vec<gtk::Button> = all_in(&window);
    let save = buttons
        .iter()
        .find(|b| b.label().as_deref() == Some("Save"))
        .expect("Save")
        .clone();
    text.buffer().set_text("CF-Access-Client-Id abc");
    save.emit_clicked();
    assert!(has(
        &window.window_texts(),
        "“CF-Access-Client-Id abc” is not Name: value"
    ));
    assert!(calls.borrow().is_empty());
    text.buffer()
        .set_text("CF-Access-Client-Id: abc\nCF-Access-Client-Secret: s3cret\n");
    save.emit_clicked();
    assert_eq!(
        *calls.borrow(),
        [
            "headers herder-hub-0 wss://hub.example.com CF-Access-Client-Id=abc CF-Access-Client-Secret=s3cret"
        ]
    );
}

/// Hub as the Mac app's screenshots have it: herder-hub-0 backing up trash-can-01, caught up,
/// and work-mbp, 6 h behind; trash-can-01 on an older herder with older CLIs and a signed-out
/// account; draugelis offline, syncing to no hub. You are on all of them.
pub fn hub_fleet() -> Vec<herder_client_core::Machine> {
    use crate::lists::tests::{head, machine, project};
    use herder_client_core::ConnectionState;
    use herder_protocol::{PersonId, Role};
    let now = Timestamp::now();
    let ago = |seconds: i64| {
        Timestamp::from_second(now.as_second() - seconds)
            .expect("a time")
            .to_string()
    };
    let session = |id: &str, host: &str, project: &str, status: SessionStatus| {
        let mut head = head(id, Some(project));
        head.host_id = Some(HostId::new(host));
        head.status = status;
        head
    };
    let mut hub = machine(
        "herder-hub-0",
        "herder-hub-0",
        vec![
            session("s1", "trash-can-01", "p-trip1", SessionStatus::Running),
            session("s2", "trash-can-01", "p-trip1", SessionStatus::Idle),
            session("s3", "trash-can-01", "p-trip1", SessionStatus::Archived),
            session("s4", "trash-can-01", "p-herder", SessionStatus::Archived),
            session("s5", "work-mbp", "p-herder", SessionStatus::Idle),
            session("s6", "work-mbp", "p-herder", SessionStatus::Archived),
            session("s7", "work-mbp", "p-trip1", SessionStatus::Archived),
        ],
    );
    hub.projects = vec![project("p-trip1", "trip1"), project("p-herder", "herder")];
    hub.hosts = serde_json::from_value(serde_json::json!([
        { "host_id": "trash-can-01", "host_name": "trash-can-01", "online": true, "last_seen": ago(60) },
        { "host_id": "work-mbp", "host_name": "work-mbp", "online": false, "last_seen": ago(6 * 3600 + 120) },
    ]))
    .expect("hosts");
    hub.hub = Some(
        serde_json::from_value(serde_json::json!({
            "sessions": 7, "events": 4210, "storage_bytes": 245_000_000_u64,
            "hosts": [
                { "host_id": "trash-can-01", "sessions": 4, "events": 2400, "last_event_at": ago(182), "lag_ms": 2000 },
                { "host_id": "work-mbp", "sessions": 3, "events": 1810, "last_event_at": ago(6 * 3600 + 200), "lag_ms": 3000 },
            ],
        }))
        .expect("a hub status"),
    );
    let providers = |claude: &str, codex: &str| -> Vec<herder_protocol::ProviderStatus> {
        serde_json::from_value(serde_json::json!([
            { "provider": "claude", "installed": true, "version": format!("{claude} (Claude Code)"), "latest_version": "2.1.14", "can_install": true, "can_update": true },
            { "provider": "codex", "installed": true, "version": format!("codex-cli {codex}"), "latest_version": "0.98.0", "can_install": true, "can_update": true },
        ]))
        .expect("providers")
    };
    let mut can = machine("trash-can-01", "trash-can-01", Vec::new());
    can.herder_version = Some("0.20.0".to_owned());
    can.providers = providers("2.1.9", "0.97.0");
    can.accounts = serde_json::from_value(serde_json::json!([
        { "account_id": "claude-ops", "provider": "claude", "label": "ops", "usage": [], "needs_login": ago(3600) },
    ]))
    .expect("accounts");
    let mut work = machine("work-mbp", "work-mbp", Vec::new());
    work.herder_version = Some("0.21.0".to_owned());
    work.providers = providers("2.1.14", "0.98.0");
    let mut draugelis = machine("draugelis", "draugelis", Vec::new());
    draugelis.connection = ConnectionState::Disconnected {
        error: "asleep".to_owned(),
    };
    let mut fleet = vec![hub, can, work, draugelis];
    for machine in &mut fleet {
        machine.role = Some(Role::Owner);
        machine.person_id = Some(PersonId::new("me"));
    }
    fleet
}

/// What the machines of [`hub_fleet`] say of their people: you, on a Linux app and an iPhone
/// on both machines, and a teammate on an iPhone.
pub fn hub_people(host_id: &HostId) -> CommandResult {
    let device = |id: &str, client: &str| serde_json::json!({ "device_id": format!("{id}-{host_id}"), "client": client, "paired_at": "2026-11-01T00:00:00Z", "online": true });
    CommandResult::People {
        people: serde_json::from_value(serde_json::json!([
            { "person_id": "me", "name": "Robin", "role": "owner", "passkeys": [],
              "devices": [device("gtk", "herder-gtk/0.27.4"), device("ios", "herder-ios/0.27.4")] },
            { "person_id": "sam", "name": "Sam", "role": "member", "passkeys": [],
              "devices": [device("sam-ios", "herder-ios/0.27.4")] },
        ]))
        .expect("people"),
    }
}

/// What the machines of [`hub_fleet`] answer: their people; the hub's secrets, a set granted
/// to trash-can-01 and an empty one, and their latest fetch.
pub fn hub_answers(host_id: &HostId, command: &CommandBody) -> Result<CommandResult, String> {
    Ok(match command {
        CommandBody::ListPeople => hub_people(host_id),
        CommandBody::ListSecrets => CommandResult::Secrets {
            sets: serde_json::from_value(serde_json::json!([
                { "name": "prod", "hosts": ["trash-can-01"] },
                { "name": "staging", "hosts": [] },
            ]))
            .expect("sets"),
            secrets: serde_json::from_value(serde_json::json!([
                { "set": "prod", "name": "STRIPE_KEY", "description": "Charges in production", "updated_at": "2026-11-30T10:00:00Z" },
                { "set": "prod", "name": "DATABASE_URL", "description": "The production database", "updated_at": "2026-11-12T09:00:00Z" },
            ]))
            .expect("secrets"),
        },
        CommandBody::ListSecretAudit { .. } => CommandResult::SecretAudit {
            entries: serde_json::from_value(serde_json::json!([
                { "id": 1, "at": "2026-12-01T10:00:00Z", "host_id": "trash-can-01", "purpose": "deploy", "set": "prod", "name": "STRIPE_KEY" },
            ]))
            .expect("entries"),
        },
        CommandBody::ListProviderLogins
        | CommandBody::CompleteProviderLogin { .. }
        | CommandBody::SetProviderLogin { .. } => CommandResult::ProviderLogins {
            logins: hub_logins(),
        },
        CommandBody::GetHubUsage { period } => {
            let total = |pin: &str, host: &str, day: &str, model: &str, tokens: u64, cost: f64| {
                serde_json::json!({
                    "pin": pin, "host_id": host, "day": day,
                    "usage": { "account_id": "hub", "provider": "claude", "model": model, "turns": 12,
                               "input": tokens / 2, "output": tokens / 4, "cache_read": tokens / 4,
                               "cache_write": 0, "cost_usd": cost, "cost_estimated": false },
                })
            };
            CommandResult::HubUsage {
                period: *period,
                since: Timestamp::now(),
                totals: serde_json::from_value(serde_json::json!([
                    total("p1", "trash-can-01", "2026-12-01", "claude-opus-4-5", 2_400_000, 38.20),
                    total("p1", "work-mbp", "2026-12-02", "claude-sonnet-4-5", 900_000, 6.10),
                    total("p2", "work-mbp", "2026-12-02", "gpt-5-codex", 400_000, 3.05),
                ]))
                .expect("totals"),
                failovers: serde_json::from_value(serde_json::json!([
                    { "pin": "p2", "host_id": "work-mbp",
                      "failovers": { "account_id": "hub", "limit_hits": 3, "failovers_out": 1, "failovers_in": 0 } },
                ]))
                .expect("failovers"),
            }
        }
        CommandBody::StartProviderLogin { .. } => CommandResult::ProviderLoginStarted {
            login_id: "login-1".to_owned(),
            url: "https://claude.ai/oauth/authorize?code=true&client_id=9d1c".to_owned(),
        },
        other => remote_answers(other)?,
    })
}

/// The logins in the CLIProxyAPI next to [`hub_fleet`]'s hub, as the Mac's screenshot has
/// them: one in use, a fallback one cooling down, and one signed out.
pub fn hub_logins() -> Vec<herder_protocol::ProviderLogin> {
    let at = |seconds: i64| {
        Timestamp::from_second(Timestamp::now().as_second() + seconds)
            .expect("a time")
            .to_string()
    };
    serde_json::from_value(serde_json::json!([
        { "name": "claude-ada.json", "provider": "claude", "label": "Work", "email": "ada@example.com",
          "fallback": false, "pin": "p1", "state": "active",
          "usage": [
              { "window": "five_hour", "used_percent": 42.0, "resets_at": at(119 * 60 + 30) },
              { "window": "seven_day", "used_percent": 81.0, "resets_at": at(4 * 86_400 + 3 * 3600 + 30) },
          ] },
        { "name": "codex-ada.json", "provider": "codex", "label": "ada@example.com", "email": "ada@example.com",
          "fallback": true, "pin": "p2", "state": "cooling_down", "until": at(59 * 60 + 30),
          "message": "quota exhausted",
          "usage": [{ "window": "five_hour", "used_percent": 100.0, "resets_at": at(59 * 60 + 30) }] },
        { "name": "claude-old.json", "provider": "claude", "fallback": false, "pin": "p3",
          "state": "needs_sign_in", "message": "unauthorized (refresh token invalid)", "usage": [] },
    ]))
    .expect("logins")
}

/// The buttons labelled `label` anywhere in the window, in order.
fn buttons(window: &MainWindow, label: &str) -> Vec<gtk::Button> {
    let mut found: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut found);
    found.retain(|button| button.label().as_deref() == Some(label) && button.is_mapped());
    found
}

#[gtk::test]
fn hub_says_what_needs_you_the_updates_and_your_devices() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent: Rc<RefCell<Vec<(HostId, CommandBody)>>> = Rc::default();
    let log = Rc::clone(&sent);
    window.set_sender(Rc::new(move |host_id: HostId, command| {
        log.borrow_mut().push((host_id.clone(), command.clone()));
        Box::pin(async move { hub_answers(&host_id, &command) })
    }));
    let ops = Rc::new(RefCell::new(Vec::new()));
    window.set_ops(Rc::new(RemoteOps(Rc::clone(&ops))));
    window.show_machines(&hub_fleet());
    window.pick_for_test(crate::lists::Section::Hub);
    window.root().present();
    until("your devices", || {
        settle(Duration::from_millis(10));
        has(&window.hub_texts(), "Your devices")
    });
    let texts = window.hub_texts();
    let at = |wanted: &str| {
        texts
            .iter()
            .position(|text| text == wanted)
            .unwrap_or_else(|| panic!("{wanted} in {texts:?}"))
    };
    // What needs you first, then the machines, remote access, the updates and your devices.
    assert!(
        has(&texts, "1 needs you"),
        "the header's count in {texts:?}"
    );
    let order = [
        "Needs you  1",
        "Claude · ops is signed out on trash-can-01",
        "Sessions there can’t use it until it signs in again.",
        "Sign In…",
        "Hub and machines",
        "herder-hub-0",
        "Other machines",
        "draugelis",
        "Remote access",
        "Updates",
        "herder 0.21.0 is out",
        "trash-can-01 runs 0.20.0.",
        "Claude and Codex have updates",
        "On trash-can-01.",
        "Update All",
        "Your devices  2",
        "Linux",
        "On 3 machines",
        "This device",
        "iPhone",
    ];
    let places: Vec<usize> = order.iter().map(|wanted| at(wanted)).collect();
    assert!(places.is_sorted(), "{order:?} in order in {texts:?}");

    // Update updates herder when the machine is idle; Update All each CLI that can be.
    buttons(&window, "Update")[0].emit_clicked();
    buttons(&window, "Update All")[0].emit_clicked();
    settle(Duration::from_millis(50));
    assert!(sent.borrow().iter().any(|(host, command)| {
        *host == HostId::new("trash-can-01")
            && *command
                == CommandBody::UpdateDaemon {
                    when: herder_protocol::UpdateWhen::Idle,
                }
    }));
    assert_eq!(
        *ops.borrow(),
        ["install claude trash-can-01", "install codex trash-can-01"]
    );
    // Sign In… opens the account's machine.
    buttons(&window, "Sign In…")[0].emit_clicked();
    settle(Duration::from_millis(50));
    assert!(has(&window.hub_texts(), "trash-can-01"));
    assert!(!has(&window.hub_texts(), "Needs you"));
}

#[gtk::test]
fn a_hubs_page_says_how_current_each_host_is_and_keeps_its_secrets() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent: Rc<RefCell<Vec<CommandBody>>> = Rc::default();
    let log = Rc::clone(&sent);
    window.set_sender(Rc::new(move |host_id: HostId, command| {
        log.borrow_mut().push(command.clone());
        Box::pin(async move { hub_answers(&host_id, &command) })
    }));
    window.set_ops(Rc::new(RemoteOps(Rc::default())));
    window.show_machines(&hub_fleet());
    window.pick_for_test(crate::lists::Section::Hub);
    window.root().present();
    settle(Duration::from_millis(50));
    window
        .hub_rows()
        .into_iter()
        .find(|row| row.title() == "herder-hub-0")
        .expect("the hub's row")
        .emit_activate();
    settle(Duration::from_millis(50));
    let texts = window.hub_texts();
    for wanted in [
        "herder-hub-0",
        "Connected · backing up 2 hosts · last batch 3 min. ago",
        "7 sessions",
        "2 idle",
        "4 archived",
        "245 MB",
        "Hosts  2",
        "trash-can-01",
        "✓ caught up",
        "trip1 3 · herder 1",
        "work-mbp",
        "6 h behind",
        "Why?",
        "herder 2 · trip1 1",
        "Remote access",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }

    // Secrets lists the sets, granted to hosts by switches, and the latest fetches.
    buttons(&window, "Secrets")[0].emit_clicked();
    until("the secrets", || {
        settle(Duration::from_millis(10));
        has(&window.hub_texts(), "STRIPE_KEY")
    });
    let texts = window.hub_texts();
    for wanted in [
        "prod",
        "Granted to",
        "trash-can-01",
        "Charges in production",
        "Recent access",
        "prod/STRIPE_KEY",
        "trash-can-01 · deploy",
        "New set",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    let work = window
        .hub_rows()
        .into_iter()
        .find_map(|row| {
            row.downcast::<adw::SwitchRow>()
                .ok()
                .filter(|row| row.title() == "work-mbp")
        })
        .expect("work-mbp's switch");
    assert!(!work.is_active());
    work.set_active(true);
    settle(Duration::from_millis(50));
    assert!(sent.borrow().contains(&CommandBody::GrantSecretSet {
        set: "prod".to_owned(),
        host_id: HostId::new("work-mbp"),
        host_use: false,
        assertion: None,
    }));
    // A set's name is checked before it is sent.
    let entry = window
        .hub_rows()
        .into_iter()
        .find_map(|row| row.downcast::<adw::EntryRow>().ok())
        .expect("the new set's field");
    entry.set_text("Staging");
    buttons(&window, "Create")[0].emit_clicked();
    settle(Duration::from_millis(50));
    assert!(has(
        &window.hub_texts(),
        "A set's name is lowercase letters, digits and single hyphens"
    ));
    let entry = window
        .hub_rows()
        .into_iter()
        .find_map(|row| row.downcast::<adw::EntryRow>().ok())
        .expect("the new set's field");
    entry.set_text("staging");
    buttons(&window, "Create")[0].emit_clicked();
    settle(Duration::from_millis(50));
    assert!(sent.borrow().contains(&CommandBody::CreateSecretSet {
        set: "staging".to_owned(),
        assertion: None,
    }));
}

#[gtk::test]
fn people_list_everyone_and_a_teammates_sheet_signs_a_device_out() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent: Rc<RefCell<Vec<(HostId, CommandBody)>>> = Rc::default();
    let log = Rc::clone(&sent);
    window.set_sender(Rc::new(move |host_id: HostId, command| {
        log.borrow_mut().push((host_id.clone(), command.clone()));
        Box::pin(async move { hub_answers(&host_id, &command) })
    }));
    window.set_ops(Rc::new(RemoteOps(Rc::default())));
    window.show_machines(&hub_fleet());
    window.pick_for_test(crate::lists::Section::Hub);
    window.root().present();
    until("the people", || {
        settle(Duration::from_millis(10));
        has(&window.hub_texts(), "People  2")
    });
    let texts = window.hub_texts();
    let at = |wanted: &str| {
        texts
            .iter()
            .rposition(|text| text == wanted)
            .unwrap_or_else(|| panic!("{wanted} in {texts:?}"))
    };
    let order = [
        "People  2",
        "Robin",
        "Owner of every machine",
        "You",
        "Owner",
        "Sam",
        "All machines",
        "Member",
    ];
    assert!(has(&texts, crate::people::LEGEND));
    let places: Vec<usize> = order.iter().map(|wanted| at(wanted)).collect();
    assert!(places.is_sorted(), "{order:?} in order in {texts:?}");

    // Sam's row opens their sheet; signing their iPhone out revokes it on each machine.
    window
        .hub_rows()
        .into_iter()
        .find(|row| row.title() == "Sam")
        .expect("Sam's row")
        .emit_activate();
    settle(Duration::from_millis(100));
    let texts = window.window_texts();
    for wanted in [
        "Member on all your machines · 1 device",
        "Per machine",
        "trash-can-01",
        "iPhone",
        "On 3 machines",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    let mut found: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut found);
    found
        .into_iter()
        .find(|button| button.label().as_deref() == Some("Sign Out…"))
        .expect("Sign Out…")
        .emit_clicked();
    settle(Duration::from_millis(100));
    let revoked: Vec<String> = sent
        .borrow()
        .iter()
        .filter_map(|(_, command)| match command {
            CommandBody::RevokeDevice { device_id, .. } => Some(device_id.to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(
        revoked,
        [
            "sam-ios-herder-hub-0",
            "sam-ios-trash-can-01",
            "sam-ios-work-mbp"
        ]
    );

    // A machine's page leads to its people.
    window.open_machine(&HostId::new("trash-can-01"));
    settle(Duration::from_millis(50));
    window
        .hub_rows()
        .into_iter()
        .find(|row| row.title() == "People on this machine")
        .expect("the People row")
        .emit_activate();
    settle(Duration::from_millis(50));
    let texts = window.hub_texts();
    for wanted in ["People  2", "Robin", "Sam", "Member"] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
}

#[gtk::test]
fn a_hubs_logins_are_listed_changed_and_added_through_the_browser() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent: Rc<RefCell<Vec<CommandBody>>> = Rc::default();
    let log = Rc::clone(&sent);
    window.set_sender(Rc::new(move |host_id: HostId, command| {
        log.borrow_mut().push(command.clone());
        Box::pin(async move { hub_answers(&host_id, &command) })
    }));
    window.set_ops(Rc::new(RemoteOps(Rc::default())));
    window.show_machines(&hub_fleet());
    window.pick_for_test(crate::lists::Section::Hub);
    window.root().present();
    settle(Duration::from_millis(50));
    window
        .hub_rows()
        .into_iter()
        .find(|row| row.title() == "herder-hub-0")
        .expect("the hub's row")
        .emit_activate();
    settle(Duration::from_millis(50));
    buttons(&window, "Logins")[0].emit_clicked();
    until("the logins", || {
        settle(Duration::from_millis(10));
        has(&window.hub_texts(), "Provider logins  3")
    });
    let texts = window.hub_texts();
    for wanted in [
        "claude-old.json needs signing in again",
        "Work",
        "Claude · ada@example.com\n5-hour 58% left · 1h 59m    Weekly 19% left · 4d 3h",
        "In use",
        "Fallback",
        "Cooling down, back in 59m",
        "Codex · quota exhausted\n5-hour 0% left · 59m",
        "Needs signing in",
        "Its tokens no longer work: sessions on it fail until you log in again, as its own account.",
        "Log in again",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    // The fallback switch marks a login fallback-only on every host.
    let switch = {
        let mut switches: Vec<gtk::Switch> = Vec::new();
        crate::window::find_all_for_test(window.root().upcast_ref(), &mut switches);
        switches.into_iter().next().expect("Work's switch")
    };
    switch.set_active(true);
    settle(Duration::from_millis(50));
    assert!(sent.borrow().contains(&CommandBody::SetProviderLogin {
        name: "claude-ada.json".to_owned(),
        label: None,
        fallback: Some(true),
    }));

    // Usage adds each login's use up, with its limits and failovers.
    buttons(&window, "Usage")[0].emit_clicked();
    until("the usage", || {
        settle(Duration::from_millis(10));
        has(&window.hub_texts(), "Usage by login") && has(&window.hub_texts(), "$44.30")
    });
    let texts = window.hub_texts();
    for wanted in [
        "3.3M   $44.30",
        "Claude · 5-hour 58% left · 1h 59m    Weekly 19% left · 4d 3h",
        "3 limit hits · 1 failover off it",
        "No limits reported",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    buttons(&window, "Logins")[0].emit_clicked();
    settle(Duration::from_millis(50));

    // Add login starts the proxy's sign-in, then hands it the address the browser ended on.
    buttons(&window, "Add login")[0].emit_clicked();
    settle(Duration::from_millis(100));
    let mut found: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut found);
    found
        .iter()
        .find(|b| b.label().as_deref() == Some("Start"))
        .expect("Start")
        .emit_clicked();
    settle(Duration::from_millis(100));
    assert!(sent.borrow().contains(&CommandBody::StartProviderLogin {
        provider: herder_protocol::Provider::Claude,
        name: None,
    }));
    assert!(has(
        &window.window_texts(),
        "https://claude.ai/oauth/authorize?code=true"
    ));
    let mut entries: Vec<adw::EntryRow> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut entries);
    entries
        .iter()
        .find(|e| e.title().starts_with("http://localhost"))
        .expect("the address field")
        .set_text("http://localhost:54545/callback?code=abc");
    found
        .iter()
        .find(|b| b.label().as_deref() == Some("Add Login"))
        .expect("Add Login")
        .emit_clicked();
    settle(Duration::from_millis(100));
    assert!(sent.borrow().contains(&CommandBody::CompleteProviderLogin {
        login_id: "login-1".to_owned(),
        redirect_url: "http://localhost:54545/callback?code=abc".to_owned(),
    }));
    // Finished, it cancels nothing.
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|c| matches!(c, CommandBody::CancelProviderLogin { .. }))
    );
}
