//! The session view in the window, fed the screenshots' demo session, with a sender that
//! records the commands instead of sending them.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use adw::prelude::*;
use gtk::{gdk, glib};

use herder_protocol::{
    AccountId, Answer, ApprovalDecision, ApprovalId, AttachmentId, Bytes, CommandBody,
    CommandResult, EventBody, HostId, Image, PermissionMode, QuestionId, SessionId, SessionStatus,
    Timestamp,
};

use crate::images::tests::png;
use crate::lists::SessionKey;
use crate::screenshots::{
    IMAGE_GONE, IMAGE_NARROW, IMAGE_WIDE, agent_chat, machines, moment, reports_fleet, settle,
};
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
        // Asked of every session someone prompted, for the acts-for banner.
        if command != CommandBody::ListPeople {
            log.borrow_mut().push(command);
        }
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
        "Approval",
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
        "Question",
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

/// Questions asked together are answered here one after another, with Back to change an earlier
/// answer, and all go to the machine with the last.
#[gtk::test]
fn questions_asked_together_go_back_and_send_with_the_last() {
    let (window, sent) = open("questions");
    let view = window.session_view();
    assert!(has(&view.request_texts(), "Which heading level"));
    view.answer_choice(0);
    settle(Duration::from_millis(50));
    assert!(
        sent.borrow().is_empty(),
        "held until the last: {:?}",
        sent.borrow()
    );
    assert!(has(&view.request_texts(), "error codes"));

    view.go_back();
    settle(Duration::from_millis(50));
    assert!(has(&view.request_texts(), "Which heading level"));
    let mut rows: Vec<gtk::Box> = Vec::new();
    crate::window::find_all_for_test(&view.request_box(), &mut rows);
    assert!(rows.iter().any(|row| row.has_css_class("chosen")));
    view.answer_choice(1);
    settle(Duration::from_millis(50));
    assert!(sent.borrow().is_empty());
    view.answer_choice(0);
    settle(Duration::from_millis(50));
    let question = |id: &str, index| CommandBody::AnswerQuestion {
        session_id: SessionId::new("s-api"),
        question_id: QuestionId::new(id),
        images: Vec::new(),
        files: Vec::new(),
        answer: Answer::Choice { index },
    };
    assert_eq!(*sent.borrow(), [question("q1", 1), question("q2", 0)]);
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
            reply_to: None,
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
    until("the prompt back in the composer", || {
        view.prompt() == "One more."
    });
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

/// Attach leads the controls row, as a +, and one circle ends it: a click meant for one never
/// lands on the other. While a turn runs the circle stops it, until something is typed, which
/// it then sends; never both at once.
#[gtk::test]
fn the_composer_leads_with_attach_and_ends_with_send() {
    let (window, _) = open("chat");
    let view = window.session_view();
    let controls = view.composer_controls();
    assert_eq!(
        controls.first().map(String::as_str),
        Some("list-add-symbolic"),
        "{controls:?}"
    );
    assert_eq!(
        controls[1..],
        ["media-playback-stop-symbolic".to_owned()],
        "the turn runs: {controls:?}"
    );
    view.type_prompt("and the README");
    let controls = view.composer_controls();
    assert_eq!(
        controls[1..],
        ["go-up-symbolic".to_owned()],
        "something to send: {controls:?}"
    );
}

/// The row holds one menu, the model's: the account and the permission mode, set once and left,
/// are picked in it, so the model's name keeps the room.
#[gtk::test]
fn the_permission_mode_is_in_the_model_menu_not_the_row() {
    let (window, _) = open("chat");
    let view = window.session_view();
    assert_eq!(view.composer_menus(), 1);
    assert!(view.modes_in_model_menu());
}

/// The editor keeps at least a line, so its placeholder never sits over the controls.
#[gtk::test]
fn the_composer_editor_is_at_least_a_line_tall() {
    let (window, _) = open("switched");
    window.present();
    window.set_size(1100, 760);
    settle(Duration::from_millis(300));
    let height = window.session_view().editor_height();
    assert!(height >= 32, "the editor is {height} px tall");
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
                reply_to: None,
            },
            CommandBody::SendPrompt {
                session_id: SessionId::new("s-api"),
                text: String::new(),
                files: Vec::new(),
                images: vec![image(red)],
                reply_to: None,
            },
        ]
    );
    // While they wait, queued, the prompts show their images.
    assert_eq!(view.message_thumbs(), [true, true]);
}

/// Send pressed while an image is still loading waits for it: the text and the image go
/// together, not the text alone with the image left for the next prompt.
#[gtk::test]
fn a_prompt_sent_while_its_image_loads_takes_the_image() {
    let (window, sent) = open("chat");
    let view = window.session_view();
    let red = png(40, 30, 0xf776_8eff);
    view.attach_image(red.clone());
    view.submit("What is wrong here?");
    assert!(sent.borrow().is_empty(), "it waits for the image");
    until("the prompt", || !sent.borrow().is_empty());
    assert!(view.attached().is_empty());
    assert_eq!(
        *sent.borrow(),
        [CommandBody::SendPrompt {
            session_id: SessionId::new("s-api"),
            text: "What is wrong here?".to_owned(),
            files: Vec::new(),
            images: vec![Image {
                media_type: "image/png".to_owned(),
                data: Bytes(red),
            }],
            reply_to: None,
        }]
    );
}

/// A reply the test decides: pending until [`DeferredReply::answer`] gives it.
#[derive(Clone, Default)]
struct DeferredReply(Rc<RefCell<Deferred>>);

#[derive(Default)]
struct Deferred {
    reply: Option<Result<CommandResult, String>>,
    waker: Option<Waker>,
}

impl DeferredReply {
    fn new() -> Self {
        Self::default()
    }

    /// Gives the reply and wakes whoever waits for it.
    fn answer(&self, reply: Result<CommandResult, String>) {
        let waker = {
            let mut deferred = self.0.borrow_mut();
            deferred.reply = Some(reply);
            deferred.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl Future for DeferredReply {
    type Output = Result<CommandResult, String>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut deferred = self.get_mut().0.borrow_mut();
        match deferred.reply.take() {
            Some(reply) => Poll::Ready(reply),
            None => {
                deferred.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

/// A prompt the machine was sent and has not answered yet.
struct HeldPrompt {
    text: String,
    images: Vec<Image>,
    reply: DeferredReply,
}

/// Answers every command at once but prompts to `h1`, which wait for the test.
fn holding_sender() -> (crate::session_view::Sender, Rc<RefCell<Vec<HeldPrompt>>>) {
    let held: Rc<RefCell<Vec<HeldPrompt>>> = Rc::default();
    let log = Rc::clone(&held);
    let sender: crate::session_view::Sender =
        Rc::new(move |host_id, command| -> crate::session_view::Reply {
            match command {
                CommandBody::SendPrompt { text, images, .. } => {
                    assert_eq!(host_id, HostId::new("h1"));
                    let reply = DeferredReply::new();
                    log.borrow_mut().push(HeldPrompt {
                        text,
                        images,
                        reply: reply.clone(),
                    });
                    Box::pin(reply)
                }
                _ => Box::pin(async { Ok(CommandResult::Applied) }),
            }
        });
    (sender, held)
}

#[gtk::test]
fn a_refused_prompt_returns_to_the_composer_ahead_of_later_text_and_images() {
    let (window, _) = open("chat");
    let view = window.session_view();
    let (sender, held) = holding_sender();
    window.set_sender(sender);
    let red = png(40, 30, 0xf776_8eff);
    let blue = png(30, 40, 0x7aa2_f7ff);
    view.attach_image(red.clone());
    until("the prompt's image", || view.attached().len() == 1);
    view.submit("Refused text.");
    until("the prompt sent", || held.borrow().len() == 1);
    assert!(view.attached().is_empty());
    assert!(has(&view.transcript_texts(), "Refused text."));
    // Typed and attached since the prompt went.
    view.type_prompt("Typed since.");
    view.attach_image(blue.clone());
    until("the later image", || view.attached().len() == 1);

    let refusal = "the session is archived and read-only";
    held.borrow()[0].reply.answer(Err(refusal.to_owned()));
    until("the refused prompt back", || {
        view.prompt() == "Refused text.\n\nTyped since." && view.attached().len() == 2
    });
    // Off the transcript, and the composer holds it ahead of what came later.
    assert!(!has(&view.transcript_texts(), "Refused text."));
    // Sent again, the restored image goes ahead of the one attached since.
    view.press_in_prompt(gdk::Key::Return);
    until("the prompt sent again", || held.borrow().len() == 2);
    let held = held.borrow();
    assert_eq!(held[1].text, "Refused text.\n\nTyped since.");
    let image = |data: Vec<u8>| Image {
        media_type: "image/png".to_owned(),
        data: Bytes(data),
    };
    assert_eq!(held[1].images, [image(red), image(blue)]);
}

#[gtk::test]
fn a_refused_prompt_goes_to_its_sessions_draft_when_another_is_open() {
    let (window, _) = open("chat");
    let view = window.session_view();
    let (sender, held) = holding_sender();
    window.set_sender(sender);
    let red = png(40, 30, 0xf776_8eff);
    view.attach_image(red.clone());
    until("the prompt's image", || view.attached().len() == 1);
    view.submit("Refused on A.");
    until("the prompt sent", || held.borrow().len() == 1);
    // Typed on A after sending, it stays in A's draft when B opens.
    view.append_prompt("Typed on A.");
    let buffer = view.prompt_buffer();
    buffer.place_cursor(&buffer.iter_at_offset(3));
    let docs = SessionKey {
        host_id: api().host_id,
        session_id: SessionId::new("s-docs"),
    };
    window.open(&docs);
    assert_eq!(view.key(), Some(docs.clone()));
    assert_eq!(view.prompt(), "");
    view.append_prompt("Typed on B.");

    held.borrow()[0]
        .reply
        .answer(Err("the session is archived and read-only".to_owned()));
    until("the refused prompt in A's draft", || {
        view.draft_text(&api()).as_deref() == Some("Refused on A.\n\nTyped on A.")
    });
    // B's composer is its own.
    assert_eq!(view.prompt(), "Typed on B.");
    assert!(view.attached().is_empty());

    // Back on A, the refused prompt waits ahead of what was typed on A before leaving.
    window.open(&api());
    assert_eq!(view.key(), Some(api()));
    assert_eq!(view.prompt(), "Refused on A.\n\nTyped on A.");
    // The cursor kept its place in the typed text, after "Typ".
    assert_eq!(
        buffer.cursor_position(),
        3 + "Refused on A.\n\n".chars().count() as i32
    );
    assert_eq!(view.attached(), ["image/png"]);
    assert!(!has(&view.transcript_texts(), "Refused on A."));
    // Its image is the one sent with it.
    view.press_in_prompt(gdk::Key::Return);
    until("the prompt sent again", || held.borrow().len() == 2);
    let held = held.borrow();
    assert_eq!(held[1].text, "Refused on A.\n\nTyped on A.");
    assert_eq!(
        held[1].images,
        [Image {
            media_type: "image/png".to_owned(),
            data: Bytes(red),
        }]
    );
}

#[gtk::test]
fn prompts_refused_together_go_back_in_the_order_sent() {
    let docs = SessionKey {
        host_id: api().host_id,
        session_id: SessionId::new("s-docs"),
    };
    let images = [png(40, 30, 0xf776_8eff), png(30, 40, 0x7aa2_f7ff)];
    for (away, last_first) in [(false, false), (false, true), (true, false), (true, true)] {
        let (window, _) = open("chat");
        let view = window.session_view();
        let (sender, held) = holding_sender();
        window.set_sender(sender);
        for (text, image) in ["First.", "Second."].into_iter().zip(&images) {
            view.attach_image(image.clone());
            until("the prompt's image", || view.attached().len() == 1);
            view.submit(text);
        }
        until("both prompts sent", || held.borrow().len() == 2);
        view.type_prompt("Third.");
        if away {
            window.open(&docs);
        }
        let mut order: Vec<usize> = (0..2).collect();
        if last_first {
            order.reverse();
        }
        for at in order {
            held.borrow()[at]
                .reply
                .answer(Err("the session is archived and read-only".to_owned()));
        }
        let whole = "First.\n\nSecond.\n\nThird.";
        if away {
            until("the refusals in A's draft", || {
                view.draft_text(&api()).as_deref() == Some(whole)
            });
            assert_eq!(view.prompt(), "");
            window.open(&api());
        } else {
            until("the refusals back", || view.prompt() == whole);
        }
        assert_eq!(view.prompt(), whole, "{away} {last_first}");
        assert_eq!(view.attached().len(), 2, "{away} {last_first}");
        view.press_in_prompt(gdk::Key::Return);
        until("the prompts sent again", || held.borrow().len() == 3);
        let held = held.borrow();
        let image = |data: &[u8]| Image {
            media_type: "image/png".to_owned(),
            data: Bytes(data.to_vec()),
        };
        assert_eq!(held[2].text, whole, "{away} {last_first}");
        assert_eq!(
            held[2].images,
            [image(&images[0]), image(&images[1])],
            "{away} {last_first}"
        );
        window.root().close();
    }
}

/// What was put back and then changed stays as the user has it: a prompt refused later goes
/// ahead of edited text, and its image ahead of those attached since.
#[gtk::test]
fn a_later_refusal_keeps_what_was_changed_in_one_put_back() {
    for edited in [true, false] {
        let (window, _) = open("chat");
        let view = window.session_view();
        let (sender, held) = holding_sender();
        window.set_sender(sender);
        let images = [
            png(40, 30, 0xf776_8eff),
            png(30, 40, 0x7aa2_f7ff),
            png(20, 20, 0x9ece_6aff),
        ];
        for (text, image) in ["First.", "Second."].into_iter().zip(&images) {
            view.attach_image(image.clone());
            until("the prompt's image", || view.attached().len() == 1);
            view.submit(text);
        }
        until("both prompts sent", || held.borrow().len() == 2);
        let refuse = |at: usize| {
            held.borrow()[at]
                .reply
                .answer(Err("the session is archived and read-only".to_owned()));
        };
        refuse(0);
        until("the first prompt back", || view.prompt() == "First.");
        view.remove_attached(0);
        view.attach_image(images[2].clone());
        until("the new image", || view.attached().len() == 1);
        if edited {
            view.append_prompt(" Please.");
        }
        refuse(1);
        let whole = if edited {
            "Second.\n\nFirst. Please."
        } else {
            "First.\n\nSecond."
        };
        until("the second prompt back", || view.prompt() == whole);
        view.press_in_prompt(gdk::Key::Return);
        until("the prompts sent again", || held.borrow().len() == 3);
        let held = held.borrow();
        let image = |data: &[u8]| Image {
            media_type: "image/png".to_owned(),
            data: Bytes(data.to_vec()),
        };
        assert_eq!(held[2].text, whole, "{edited}");
        assert_eq!(
            held[2].images,
            [image(&images[1]), image(&images[2])],
            "{edited}"
        );
        window.root().close();
    }
}

/// A prompt whose Send waits for its image does not go once a refused one joins it: the two
/// wait in the composer.
#[gtk::test]
fn a_refusal_stops_the_send_that_waits_for_an_image() {
    let (window, _) = open("chat");
    let view = window.session_view();
    let (sender, held) = holding_sender();
    window.set_sender(sender);
    view.submit("First.");
    until("the first prompt sent", || held.borrow().len() == 1);
    // Second waits for its image; First's refusal comes before the image is in.
    view.hold_image_loading();
    view.submit("Second.");
    assert_eq!(held.borrow().len(), 1, "Second waits for its image");
    held.borrow()[0]
        .reply
        .answer(Err("the session is archived and read-only".to_owned()));
    until("the first prompt back", || {
        view.prompt() == "First.\n\nSecond."
    });
    view.finish_image_loading();
    settle(Duration::from_millis(50));
    // The image is in, but Second's Send had been called off: nothing went.
    assert_eq!(view.prompt(), "First.\n\nSecond.");
    assert_eq!(held.borrow().len(), 1);
    // Sent again, both go together.
    view.press_in_prompt(gdk::Key::Return);
    until("both sent", || held.borrow().len() == 2);
    assert_eq!(held.borrow()[1].text, "First.\n\nSecond.");
}

#[gtk::test]
fn only_the_refused_prompt_leaves_the_transcript() {
    let (window, _) = open("chat");
    let view = window.session_view();
    let (sender, held) = holding_sender();
    window.set_sender(sender);
    view.submit("Again.");
    view.submit("Again.");
    until("both prompts sent", || held.borrow().len() == 2);
    let count = |texts: &[String]| {
        texts
            .iter()
            .filter(|text| text.as_str() == "Again.")
            .count()
    };
    assert_eq!(count(&view.transcript_texts()), 2);

    held.borrow()[0]
        .reply
        .answer(Err("the session is archived and read-only".to_owned()));
    until("the first prompt back", || {
        view.prompt() == "Again." && count(&view.transcript_texts()) == 1
    });
    // The other, with the same text, still waits in the transcript.
    let texts = view.transcript_texts();
    assert_eq!(count(&texts), 1, "{texts:?}");
    assert!(has(&texts, "QUEUED"), "{texts:?}");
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

/// The model menu lists models by name and searches them; Enter picks the one named exactly,
/// else sends the text as typed, so an alias still reaches the CLI.
#[gtk::test]
fn the_model_menu_searches_by_name_and_keeps_what_is_typed() {
    let (window, sent) = open("chat");
    let view = window.session_view();
    let all = view.search_model("");
    assert!(
        all.iter().all(|name| !name.starts_with("claude-")),
        "{all:?}"
    );
    let other = all
        .iter()
        .find(|name| name.as_str() != "Claude Opus 4")
        .expect("another model")
        .clone();
    let id = herder_client_core::catalog_entry(&herder_protocol::Provider::Claude)
        .and_then(|entry| entry.models.iter().find(|m| m.name == other))
        .map(|m| m.id.to_owned())
        .expect("the catalog's model");
    let shown = view.search_model(&other);
    assert!(shown.contains(&other), "{shown:?}");
    let shown = view.search_model("sonnet");
    assert!(
        shown
            .iter()
            .all(|name| name.to_lowercase().contains("sonnet")),
        "{shown:?}"
    );
    settle(Duration::from_millis(50));
    let s = || SessionId::new("s-api");
    assert_eq!(
        *sent.borrow(),
        [
            CommandBody::SetModel {
                session_id: s(),
                model: id,
            },
            CommandBody::SetModel {
                session_id: s(),
                model: "sonnet".to_owned(),
            },
        ]
    );
}

#[gtk::test]
fn the_controls_switch_account_provider_model_and_mode() {
    let (window, sent) = open("chat");
    let view = window.session_view();
    assert_eq!(
        view.controls(),
        ("Claude (work)".into(), "Claude Opus 4".into(), "Ask".into()),
        "the account and model by their names, never their ids"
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
        "#12",
        "Add a health endpoint",
        "open",
        "herder/api",
    ] {
        assert!(
            texts.iter().any(|text| text == wanted),
            "{wanted} in {texts:?}"
        );
    }
    // Each check is its mark, then its word.
    for wanted in [["…", "ci"], ["✓", "ci"], ["…", "review"], ["✓", "merge"]] {
        assert!(
            texts.windows(2).any(|pair| pair == wanted),
            "{wanted:?} in {texts:?}"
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
    assert_eq!(
        dialog.heading().as_deref(),
        Some("Unlink pull request #12 from this session?")
    );
    dialog.emit_by_name::<()>("response", &[&crate::destructive::CONFIRM]);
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
    // Identifiers carry word joiners so they never break inside; compare their words.
    let plain = |texts: Vec<String>| -> Vec<String> {
        texts
            .into_iter()
            .map(|text| text.replace(['\u{2060}', '\u{200B}'], ""))
            .collect()
    };
    let texts = plain(window.hub_texts());
    for wanted in [
        "Accounts",
        "Claude (work)",
        "codex",
        "Claude (hub)",
        "Hub · all machines",
    ] {
        assert!(
            texts.iter().any(|text| text == wanted),
            "{wanted} in {texts:?}"
        );
    }
    // The hub's login has no remove: it is removed on the hub.
    let removes = window.machines_buttons("Remove account…");
    assert_eq!(removes.len(), 3);

    // Cancelling sends nothing.
    removes[2].emit_clicked();
    settle(Duration::from_millis(50));
    let texts = plain(window.window_texts());
    assert!(
        has(&texts, "Remove Codex login Codex from box?"),
        "{texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|text| text.starts_with("Reaches only box.")
                && text
                    .contains("The sign-in stays on box’s disk, so adding it again is instant.")),
        "{texts:?}"
    );
    window.respond("cancel");
    settle(Duration::from_millis(50));
    assert!(sent.borrow().is_empty());

    removes[2].emit_clicked();
    settle(Duration::from_millis(50));
    window.respond(crate::destructive::CONFIRM);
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
    window.respond(crate::destructive::CONFIRM);
    until("the refusal", || has(&window.window_texts(), refusal));

    // A member sees the accounts but cannot remove them.
    fleet[0].role = Some(herder_protocol::Role::Member);
    window.show_machines(&fleet);
    assert!(has(&plain(window.hub_texts()), "Claude (work)"));
    assert!(window.machines_buttons("Remove account…").is_empty());
}

/// A fleet of two hubs, each with its machines, and a machine that syncs to neither.
pub(crate) fn two_hubs() -> Vec<herder_client_core::Machine> {
    use crate::lists::tests::machine;
    let host = |id: &str| -> herder_protocol::FleetHost {
        serde_json::from_value(serde_json::json!({ "host_id": id, "host_name": id, "online": true, "last_seen": "2026-11-01T00:00:00Z" }))
            .expect("a host")
    };
    let mut home = machine("home-hub", "home-hub", Vec::new());
    home.hosts = vec![host("devbox"), host("laptop")];
    let mut office = machine("office-hub", "office-hub", Vec::new());
    office.hosts = vec![host("studio")];
    // Every hub has a certificate of its own.
    office.fingerprint = "cd".repeat(32);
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

/// [`two_hubs`], the first at an address the config of [`RemoteOps`] covers, the second not.
pub(crate) fn hubs_with_one_covered() -> Vec<herder_client_core::Machine> {
    let mut machines = two_hubs();
    machines[0].addresses = vec![
        "172.20.40.200:7447".to_owned(),
        "wg://home-router/172.20.40.200:7447".to_owned(),
    ];
    machines[1].addresses = vec!["10.0.9.4:7447".to_owned()];
    machines
}

/// The machines this device was asked to sign in to, by a link's dialog.
pub type Logins = Rc<RefCell<Vec<herder_client_core::FleetMachine>>>;

/// The WireGuard configs imported, by name.
pub(crate) type Imported = Rc<RefCell<Vec<String>>>;

pub(crate) struct FakeOps(pub(crate) Logins, pub(crate) Imported);

impl crate::machines::MachineOps for FakeOps {
    fn reconnect(&self, _: HostId) {}
    fn rename(&self, _: HostId, _: String) -> Result<(), String> {
        Ok(())
    }
    fn forget(&self, _: HostId) -> Result<(), String> {
        Ok(())
    }
    /// Waits for an approval that never comes, showing the code the machine gave; a machine
    /// in 10.99.0.0/16, the home network of a device away, can't be reached until a WireGuard
    /// config is imported.
    fn log_in(
        &self,
        machine: herder_client_core::FleetMachine,
        shown: Box<dyn Fn(String)>,
        done: Box<dyn FnOnce(Result<String, crate::machines::Failed>)>,
    ) {
        let away = machine.hosts.iter().all(|host| host.starts_with("10.99."));
        self.0.borrow_mut().push(machine);
        if away && self.1.borrow().is_empty() {
            // Later, as the client answers: never within the response that asked.
            glib::idle_add_local_once(move || {
                done(Err(crate::machines::Failed::Unreachable(
                    "timed out".to_owned(),
                )))
            });
            return;
        }
        shown("K7Q-4PD".to_owned());
    }
    fn share(&self, done: Box<dyn FnOnce(Result<herder_client_core::FleetLink, String>)>) {
        done(Ok(shared_link()));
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
    fn import_wireguard(&self, name: String, _: String) -> Result<(), String> {
        self.1.borrow_mut().push(name);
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

/// The `herder://fleet` link Add › Your iPhone or iPad shares: the hub with its sign-in pass,
/// at a home address, then a machine behind it.
pub fn link_with_pass() -> herder_client_core::FleetLink {
    use herder_client_core::{FleetLink, FleetMachine, FleetPerson};
    use herder_protocol::{SignInPass, WireGuardEnrollment, WireGuardPass};
    let fp = |c: &str| c.repeat(64);
    let pass = SignInPass {
        wireguard: Some(WireGuardPass {
            private_key: "yAnz5TF+lXXJte14tji3zlMNq+hd2rYUIgJBgB3fBmk=".into(),
            enrollment: WireGuardEnrollment {
                endpoint: "home.example.net:51900".into(),
                hub_public_key: "HIgo9xNzJMWLKASShiTqIybxZ0U3wGLiUeJ1PKf8ykw=".into(),
                address: "10.247.255.254".into(),
                hub_address: "10.247.0.1:7447".into(),
            },
        }),
        relay: None,
    };
    let hub_id = HostId::new("home-hub");
    FleetLink {
        person: FleetPerson {
            name: "alice".into(),
            passkeys: vec!["Y3JlZC0x".into()],
        },
        machines: vec![
            FleetMachine {
                hosts: vec!["192.168.1.5:7447".into()],
                fingerprint: fp("a"),
                name: Some("home-hub".into()),
                host_id: Some(hub_id.clone()),
                pass: Some(pass),
            },
            FleetMachine {
                hosts: vec!["192.168.1.9:7447".into(), format!("hub://{hub_id}")],
                fingerprint: fp("b"),
                name: Some("devbox".into()),
                host_id: Some(HostId::new("devbox")),
                pass: None,
            },
        ],
    }
}

/// A window whose Add a machine dialog took [`link_with_pass`] and is waiting for the code it
/// shows to be approved, with the machines it was asked to sign in to.
pub fn joining_with_pass() -> (MainWindow, Logins) {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let logins: Logins = Rc::default();
    window.set_ops(Rc::new(FakeOps(Rc::clone(&logins), Rc::default())));
    window.show_machines(&two_hubs());
    window.root().present();
    window.open_link(&link_with_pass().to_string());
    until("the sign-in dialog", || {
        settle(Duration::from_millis(10));
        has(&window.window_texts(), "Or by address and fingerprint")
    });
    let closed = closes(&window.dialog());
    window.respond("sign-in");
    assert!(!closed.get(), "closed before it showed the code");
    until("the code", || {
        settle(Duration::from_millis(10));
        window
            .window_texts()
            .iter()
            .any(|text| text.contains("K7Q-4PD"))
    });
    (window, logins)
}

/// Away from home nothing answers: the dialog says so once and offers to import the router's
/// WireGuard config, and once imported, signs in to the machines again through it.
#[gtk::test]
fn a_device_away_imports_a_wireguard_config_and_signs_in_through_it() {
    use herder_client_core::{FleetLink, FleetMachine, FleetPerson};
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let logins: Logins = Rc::default();
    let imported: Imported = Rc::default();
    window.set_ops(Rc::new(FakeOps(Rc::clone(&logins), Rc::clone(&imported))));
    window.show_machines(&two_hubs());
    window.root().present();
    let machine = |name: &str, host: &str, fingerprint: &str| FleetMachine {
        name: Some(name.to_owned()),
        ..FleetMachine::at(vec![host.to_owned()], fingerprint.repeat(64))
    };
    let link = FleetLink {
        person: FleetPerson {
            name: "Robin".to_owned(),
            passkeys: vec!["cHJvYmU".to_owned()],
        },
        machines: vec![
            machine("home-hub", "10.99.0.5:7447", "a"),
            machine("devbox", "10.99.0.9:7447", "b"),
        ],
    };
    window.open_link(&link.to_string());
    until("the sign-in dialog", || {
        settle(Duration::from_millis(10));
        has(&window.window_texts(), "Or by address and fingerprint")
    });
    window.respond("sign-in");
    until("the import offered", || {
        settle(Duration::from_millis(10));
        let dialogs: Vec<adw::AlertDialog> = all_in(&window);
        dialogs.iter().any(|d| d.has_response("wireguard"))
    });
    assert!(
        has(
            &window.window_texts(),
            "This computer can’t reach your machines. Join the Wi-Fi they’re on, or import your \
             router’s WireGuard config."
        ),
        "{:?}",
        window.window_texts()
    );
    assert_eq!(logins.borrow().len(), 2);
    // The sign-in is over: the fields can be changed again.
    let mut entries: Vec<gtk::Entry> = Vec::new();
    crate::window::find_all_for_test(window.dialog().upcast_ref(), &mut entries);
    assert!(!entries.is_empty() && entries.iter().all(|entry| entry.is_sensitive()));

    window.respond("wireguard");
    settle(Duration::from_millis(50));
    let views: Vec<gtk::TextView> = all_in(&window);
    views
        .last()
        .expect("the config's text")
        .buffer()
        .set_text("[Interface]\n[Peer]\n");
    let buttons: Vec<gtk::Button> = all_in(&window);
    buttons
        .iter()
        .find(|b| b.label().as_deref() == Some("Import"))
        .expect("Import")
        .emit_clicked();
    until("the sign-in again, through the tunnel", || {
        settle(Duration::from_millis(10));
        window
            .window_texts()
            .iter()
            .any(|text| text.contains("K7Q-4PD"))
    });
    assert_eq!(*imported.borrow(), ["WireGuard"]);
    assert_eq!(
        logins.borrow().len(),
        3,
        "both again, the first waiting on its code"
    );
}

#[gtk::test]
fn a_fleet_link_signs_in_to_its_hub_through_the_pass_it_carries() {
    let (window, logins) = joining_with_pass();
    let closed = closes(&window.dialog());
    // The hub first, with its pass, so log_in reaches it away from home.
    let first = logins.borrow()[0].clone();
    assert_eq!(first, link_with_pass().machines[0]);
    assert!(first.pass.is_some());
    assert!(
        window
            .window_texts()
            .iter()
            .any(|text| text.contains("Approve this device to sign in to home-hub")),
        "{:?}",
        window.window_texts()
    );
    assert!(!closed.get());
    // Another can't start over it.
    let mut entries: Vec<gtk::Entry> = Vec::new();
    crate::window::find_all_for_test(window.dialog().upcast_ref(), &mut entries);
    assert!(!entries.is_empty() && entries.iter().all(|entry| !entry.is_sensitive()));
    window.respond("close");
    until("the dialog closed", || closed.get());
}

/// A test's window starts with no machine an earlier test's sign-in left, as tests share a
/// process under `cargo test`.
#[gtk::test]
fn a_new_window_lists_no_sign_in_an_earlier_test_left() {
    adw::init().expect("libadwaita initializes");
    let left = herder_client_core::FleetMachine {
        name: Some("home-hub".to_owned()),
        ..herder_client_core::FleetMachine::at(vec!["10.0.9.8:7447".to_owned()], "aa".repeat(32))
    };
    crate::machines::Left::here().keep(&[left], &[]);
    let window = MainWindow::new(None);
    window.set_ops(Rc::new(FakeOps(Rc::default(), Rc::default())));
    window.show_machines(&two_hubs());
    window.pick_for_test(crate::lists::Section::Hub);
    window.root().present();
    settle(Duration::from_millis(50));
    let texts = window.hub_texts();
    assert!(!has(&texts, "Not signed in"), "{texts:?}");
}

/// A machine the hub lists that this device isn't signed in to shows on Overview too, with
/// its Sign in, not only under Machines.
#[gtk::test]
fn hub_overview_shows_a_machine_this_device_is_not_signed_in_to() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    window.set_ops(Rc::new(FakeOps(Rc::default(), Rc::default())));
    let mut machines = two_hubs();
    let kiosk: herder_protocol::FleetHost = serde_json::from_value(serde_json::json!({
        "host_id": "kiosk", "host_name": "kiosk", "online": true,
        "last_seen": "2026-11-01T00:00:00Z", "fingerprint": "ef".repeat(32),
        "addresses": ["10.0.9.9:7447"],
    }))
    .expect("a host");
    machines[0].hosts.push(kiosk);
    window.show_machines(&machines);
    window.pick_for_test(crate::lists::Section::Hub);
    window.root().present();
    settle(Duration::from_millis(50));
    let texts = window.hub_texts();
    let at = |wanted: &str| {
        texts
            .iter()
            .position(|text| text == wanted)
            .unwrap_or_else(|| panic!("{wanted} in {texts:?}"))
    };
    assert!(
        at("Not signed in") < at("kiosk") && at("kiosk") < at("Hubs"),
        "{texts:?}"
    );
    // Its Sign in asks first, then stays to show the code.
    let buttons: Vec<gtk::Button> = all_in(&window);
    buttons
        .iter()
        .find(|button| button.label().as_deref() == Some("Sign in"))
        .expect("Sign in")
        .emit_clicked();
    settle(Duration::from_millis(50));
    let closed = closes(&window.dialog());
    window.respond("sign-in");
    until("the code", || {
        window
            .window_texts()
            .iter()
            .any(|text| text.contains("K7Q-4PD"))
    });
    assert!(!closed.get(), "closed before it showed the code");
}

/// The hub's row agrees with Remote access: a hub the imported config covers is reachable
/// through it, and one it does not cover stays on its network only.
#[gtk::test]
fn a_hubs_row_says_the_vpn_that_covers_it() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    window.set_ops(Rc::new(RemoteOps(Rc::default())));
    window.show_machines(&hubs_with_one_covered());
    window.pick_for_test(crate::lists::Section::Hub);
    window.root().present();
    window.hub_section_for_test(crate::hub::Section::Machines);
    settle(Duration::from_millis(50));
    let texts = window.hub_texts();
    for wanted in [
        "Connected\nReachable from anywhere through your router’s VPN\nKeeps session copies, secrets and provider logins",
        "Connected\nReachable on its network only\nKeeps session copies, secrets and provider logins",
    ] {
        assert!(
            texts.iter().any(|text| text == wanted),
            "{wanted} in {texts:?}"
        );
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
    window.set_ops(Rc::new(FakeOps(Rc::default(), Rc::default())));
    window.show_machines(&two_hubs());
    window.pick_for_test(crate::lists::Section::Hub);
    window.root().present();
    let card = "home-hub · Set to work from anywhere through herder’s VPN";
    until("the hubs' remote access", || {
        settle(Duration::from_millis(10));
        has(&window.hub_texts(), card)
    });
    let in_order = |order: &[&str]| {
        let texts = window.hub_texts();
        let at = |wanted: &str| {
            texts
                .iter()
                .position(|text| text == wanted)
                .unwrap_or_else(|| panic!("{wanted} in {texts:?}"))
        };
        let places: Vec<usize> = order.iter().map(|wanted| at(wanted)).collect();
        assert!(places.is_sorted(), "{order:?} in order in {texts:?}");
    };
    // Overview: each hub, what Hub holds, then a Remote access card per hub.
    in_order(&[
        "Hubs",
        "home-hub",
        "office-hub",
        "In your hubs",
        "Machines",
        "Remote access",
        card,
        "office-hub · Works only at home",
    ]);
    // Machines: each hub, then the machines that sync to it, then the others.
    window.hub_section_for_test(crate::hub::Section::Machines);
    settle(Duration::from_millis(20));
    in_order(&[
        "Hub and machines",
        "home-hub",
        "devbox",
        "laptop",
        "office-hub",
        "studio",
        "Other machines",
        "spare",
    ]);
    assert!(!has(&window.hub_texts(), "Remote access"));
    assert!(!has(&window.hub_texts(), "Not signed in"));
    let texts = window.hub_texts();
    for wanted in [
        "Connected\nReachable on its network only\nKeeps session copies, secrets and provider logins",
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

    // The card, on Overview, opens the hub's page, titled with its name among several hubs;
    // the owned hub offers to turn its WireGuard off, the other says why it cannot say.
    window.hub_section_for_test(crate::hub::Section::Overview);
    settle(Duration::from_millis(20));
    let open = |name: &str| {
        window.hub_pop_to_root_for_test();
        window
            .hub_rows()
            .into_iter()
            .find(|row| row.title().starts_with(&format!("{name} · ")))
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
        "On · not joined yet",
        "This device joins it on its next connection",
        "home.example.net:51900",
        "hub.example.com",
        "Turn off on hub…",
        "Change…",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }

    // A machine's row, under Machines, opens its page.
    window.hub_pop_to_root_for_test();
    window.hub_section_for_test(crate::hub::Section::Machines);
    settle(Duration::from_millis(20));
    let devbox = window
        .hub_rows()
        .into_iter()
        .find(|row| row.title() == "devbox")
        .expect("devbox's row");
    devbox.emit_activate();
    settle(Duration::from_millis(50));
    assert!(has(&window.hub_texts(), "127.0.0.1:7447"));
}

#[gtk::test]
fn an_owner_whose_machines_work_only_at_home_turns_on_herders_vpn_in_three_steps() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&sent);
    let on: Rc<RefCell<Option<serde_json::Value>>> = Rc::default();
    window.set_sender(Rc::new(move |_: HostId, command: CommandBody| {
        log.borrow_mut().push(command.clone());
        // Nothing for outside until herder's VPN is turned on.
        if let CommandBody::SetRemoteAccess { settings } = &command {
            *on.borrow_mut() = Some(serde_json::json!({
                "settings": settings,
                "wireguard": { "endpoint": "203.0.113.7:51900", "enrolled": true },
            }));
        }
        let offer = on.borrow().clone().unwrap_or_else(|| serde_json::json!({}));
        Box::pin(async move {
            Ok(CommandResult::RemoteAccess {
                remote_access: serde_json::from_value(offer).expect("remote access"),
            })
        })
    }));
    window.set_ops(Rc::new(FakeOps(Rc::default(), Rc::default())));
    let mut fleet = two_hubs();
    fleet[0].addresses = vec!["172.20.40.200:7448".to_owned()];
    fleet.remove(1);
    window.show_machines(&fleet);
    window.pick_for_test(crate::lists::Section::Hub);
    window.root().present();
    until("the card", || {
        settle(Duration::from_millis(10));
        has(&window.hub_texts(), "Your machines work only at home")
    });
    assert!(has(&window.hub_texts(), "Works only at home"));
    // The router's VPN comes first: its config, from a file or its text.
    let buttons: Vec<gtk::Button> = all_in(&window);
    buttons
        .iter()
        .find(|b| b.label().as_deref() == Some("File or text…"))
        .expect("File or text…")
        .emit_clicked();
    settle(Duration::from_millis(20));
    let import = top_dialog(&window);
    assert!(has(
        &dialog_texts(&import),
        "Optional; it names the config in this list."
    ));
    import.force_close();
    settle(Duration::from_millis(20));
    buttons
        .iter()
        .find(|b| b.label().as_deref() == Some("Or run herder’s own VPN on the hub…"))
        .expect("herder’s own VPN")
        .emit_clicked();
    settle(Duration::from_millis(20));
    let dialog = top_dialog(&window);
    let texts = dialog_texts(&dialog);
    assert!(
        has(
            &texts,
            "On your router, forward UDP port 51900 to 172.20.40.200, home-hub’s home address. A \
             hub in Kubernetes takes it on its Service."
        ),
        "{texts:?}"
    );
    let turn = {
        let mut buttons: Vec<gtk::Button> = Vec::new();
        crate::window::find_all_for_test(dialog.upcast_ref(), &mut buttons);
        buttons
            .into_iter()
            .find(|b| b.label().as_deref() == Some("Turn on"))
            .expect("Turn on")
    };
    assert!(!turn.is_sensitive());
    let address = entry(
        &dialog,
        "Public IP or name, as 203.0.113.7 or home.example.net",
    );
    // An address the provider shares can't be forwarded to: Cloudflare can.
    address.set_text("100.72.1.9");
    assert!(!turn.is_sensitive());
    assert!(has(
        &dialog_texts(&dialog),
        "Your internet provider shares this address"
    ));
    address.set_text("203.0.113.7");
    assert!(turn.is_sensitive());
    turn.emit_clicked();
    until("herder’s VPN on", || {
        settle(Duration::from_millis(10));
        has(&dialog_texts(&dialog), "herder’s VPN is on")
    });
    let set = sent
        .borrow()
        .iter()
        .find_map(|command| match command {
            CommandBody::SetRemoteAccess { settings } => settings.wireguard.clone(),
            _ => None,
        })
        .expect("set");
    assert_eq!(
        (set.port, set.endpoint.as_str()),
        (51900, "203.0.113.7:51900")
    );
    // This device joins it on its own; the card is gone.
    assert!(!has(&window.hub_texts(), "Your machines work only at home"));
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
        has(&window.integrations_texts(), "1 workspace · Connected")
    });
    // One row each for Slack, Telegram, web artifacts, Scheduled jobs, Basecamp, Jira and the
    // personal agent, whatever number of bots; the eight others are named on one coming-soon line.
    let texts = window.integrations_texts();
    for wanted in [
        "Slack",
        "1 workspace · Connected",
        "Telegram",
        "1 bot",
        "Web artifacts",
        "Needs a hub",
    ] {
        assert!(
            texts.iter().any(|text| text == wanted),
            "{wanted} in {texts:?}"
        );
    }
    assert!(!has(&texts, "trash-can"), "a bot's own row: {texts:?}");
    assert!(!has(&texts, "Installed") && !has(&texts, "Available"));
    assert_eq!(
        texts.iter().filter(|text| *text == "Coming soon").count(),
        1
    );
    assert!(texts.iter().any(|text| text.starts_with("GitHub, Linear")));
    let rows = window.integrations_rows();
    assert_eq!(rows.len(), 7, "one row per integration");
    assert!(window.integrations_row("GitHub").is_none());

    // Telegram's page lists the bot this device can't manage, which does not open.
    window
        .integrations_row("Telegram")
        .expect("Telegram's row")
        .emit_activate();
    settle(Duration::from_millis(50));
    let ops = window.integrations_row("ops").expect("the ops bot's row");
    assert!(!ops.is_activatable());
    assert!(has(&window.integrations_texts(), "laptop is offline."));
    window.integrations_pop_for_test();
    settle(Duration::from_millis(50));

    // Slack's page lists trash-can, with Add.
    window
        .integrations_row("Slack")
        .expect("Slack's row")
        .emit_activate();
    settle(Duration::from_millis(50));
    let texts = window.integrations_texts();
    for wanted in ["trash-can", "studio · 2 people", "Connected", "Add"] {
        assert!(
            texts.iter().any(|text| text == wanted),
            "{wanted} in {texts:?}"
        );
    }
    let rows = window.integrations_rows();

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
        "Remove bot",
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
        .find(|pick| {
            pick.tooltip_text()
                .is_some_and(|tip| tip.starts_with("Role of Alex\n"))
        })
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

    // People's one action, Add…, sits on its header and asks for the person.
    let mut buttons: Vec<gtk::Button> = Vec::new();
    for row in window.integrations_rows() {
        if let Some(group) = row.ancestor(adw::PreferencesGroup::static_type()) {
            crate::window::find_all_for_test(&group, &mut buttons);
        }
    }
    buttons
        .iter()
        .find(|button| button.tooltip_text().as_deref() == Some("Add person"))
        .expect("People's Add…")
        .emit_clicked();
    settle(Duration::from_millis(50));
    let ask = top_dialog(&window)
        .downcast::<adw::AlertDialog>()
        .expect("the add-person dialog");
    assert_eq!(ask.heading().as_deref(), Some("Add person"));
    // Without a member ID it says so and stays.
    let closed = closes(&ask);
    entry(&ask, "Name").set_text("Jo");
    click_response(&ask, "Add");
    settle(Duration::from_millis(50));
    assert!(!closed.get(), "closed over its error");
    entry(&ask, "Member ID").set_text("u04jo0004");
    sent.borrow_mut().clear();
    click_response(&ask, "Add");
    until("the dialog closed", || closed.get());
    assert!(sent.borrow().iter().any(|(_, command)| matches!(
        command,
        CommandBody::PutBot { bot } if bot.allow.iter().any(|u| u.external_user_id == "U04JO0004" && u.display_name == "Jo")
    )));

    // Channels: none has a project of its own yet; Add… gives one its project.
    assert!(has(
        &window.integrations_texts(),
        "Every channel uses the default project"
    ));
    let mut buttons: Vec<gtk::Button> = Vec::new();
    for row in window.integrations_rows() {
        if let Some(group) = row.ancestor(adw::PreferencesGroup::static_type()) {
            crate::window::find_all_for_test(&group, &mut buttons);
        }
    }
    buttons
        .iter()
        .find(|button| button.tooltip_text().as_deref() == Some("Add channel"))
        .expect("Channels' Add…")
        .emit_clicked();
    settle(Duration::from_millis(50));
    let ask = top_dialog(&window)
        .downcast::<adw::AlertDialog>()
        .expect("the add-channel dialog");
    assert_eq!(ask.heading().as_deref(), Some("Add channel"));
    let closed = closes(&ask);
    entry(&ask, "Channel ID").set_text("c04web0001");
    // Without a project it says so and stays.
    click_response(&ask, "Add");
    settle(Duration::from_millis(50));
    assert!(!closed.get(), "closed over its error");
    let mut combos: Vec<adw::ComboRow> = Vec::new();
    crate::window::find_all_for_test(ask.upcast_ref(), &mut combos);
    combos
        .iter()
        .find(|c| c.title() == "Project")
        .expect("the project pick")
        .set_selected(1);
    sent.borrow_mut().clear();
    click_response(&ask, "Add");
    until("the dialog closed", || closed.get());
    assert!(sent.borrow().iter().any(|(_, command)| matches!(
        command,
        CommandBody::PutBot { bot } if bot.channel_bindings.iter().any(|b| b.channel_id == "C04WEB0001")
    )));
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
        CommandBody::GetHubWork => CommandResult::HubWork {
            settings: herder_protocol::HubWorkSettings {
                max_permission: PermissionMode::FullAccess,
                always_on: true,
            },
        },
        CommandBody::SetHubWork { settings } => CommandResult::HubWork {
            settings: *settings,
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
fn a_machine_page_sets_its_highest_permission_for_hub_work() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent: Rc<RefCell<Vec<(HostId, CommandBody)>>> = Rc::default();
    let log = Rc::clone(&sent);
    window.set_sender(Rc::new(move |host_id: HostId, command| {
        log.borrow_mut().push((host_id, command.clone()));
        Box::pin(async move { page_answers(&command) })
    }));
    window.set_ops(Rc::new(FakeOps(Rc::default(), Rc::default())));
    window.show_machines(&page_fleet());
    window.pick_for_test(crate::lists::Section::Hub);
    window.root().present();
    window.open_machine(&HostId::new("devbox"));
    let row = |title: &str| {
        let mut rows: Vec<adw::PreferencesRow> = Vec::new();
        for row in window.hub_rows() {
            crate::window::find_all_for_test(row.upcast_ref(), &mut rows);
        }
        rows.into_iter().find(|row| row.title() == title)
    };
    until("the hub work", || {
        row("Highest permission for hub work").is_some_and(|r| r.is::<adw::ComboRow>())
    });
    assert!(
        row("Run work from hub").is_none(),
        "which machines take work is their 24/7 mark"
    );
    assert!(has(&window.hub_texts(), "Hub work"));
    assert!(sent.borrow().iter().any(|(host, command)| {
        host == &HostId::new("devbox") && *command == CommandBody::GetHubWork
    }));
    let set = |sent: &[(HostId, CommandBody)]| {
        sent.iter().rev().find_map(|(host, command)| match command {
            CommandBody::SetHubWork { settings } if host == &HostId::new("devbox") => {
                Some(*settings)
            }
            _ => None,
        })
    };

    let cap: adw::ComboRow = row("Highest permission for hub work")
        .unwrap()
        .downcast()
        .unwrap();
    assert_eq!(cap.selected(), 3, "full access, as the machine has it");
    cap.set_selected(2);
    until("the cap sent", || set(&sent.borrow()).is_some());
    assert_eq!(
        set(&sent.borrow()),
        Some(herder_protocol::HubWorkSettings {
            max_permission: PermissionMode::AutoEdit,
            always_on: true,
        }),
        "the cap keeps the machine's 24/7 mark"
    );

    // The 24/7 switch, next to the cap, keeps the cap.
    until("the cap taken", || {
        settle(Duration::from_millis(10));
        row("Highest permission for hub work")
            .and_then(|r| r.downcast::<adw::ComboRow>().ok())
            .is_some_and(|cap| cap.selected() == 2)
    });
    let always_on: adw::SwitchRow = row("24/7").unwrap().downcast().unwrap();
    assert!(always_on.is_active(), "marked, as the machine has it");
    always_on.set_active(false);
    until("the mark sent", || {
        set(&sent.borrow()).is_some_and(|settings| !settings.always_on)
    });
    assert_eq!(
        set(&sent.borrow()),
        Some(herder_protocol::HubWorkSettings {
            max_permission: PermissionMode::AutoEdit,
            always_on: false,
        })
    );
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
    window.set_ops(Rc::new(FakeOps(Rc::default(), Rc::default())));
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
        "Linked to home-hub",
        "Connected to hub · Backup status unavailable",
        "Fetch secrets from home-hub",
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
    // Linked to the hub this device pairs with, by its fingerprint.
    assert!(
        texts.iter().any(|t| t.starts_with("Linked to ")),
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
    assert_eq!(sheet.title(), "Keyboard shortcuts");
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
    assert_eq!(key("New session"), Some("<Control>n"));
    assert_eq!(key("Reconnect"), Some("<Control>r"));
    assert_eq!(key("Keyboard shortcuts"), Some("<Control>slash"));
    assert_eq!(
        key("Collapse or expand the sidebar"),
        Some("<Shift><Control>backslash")
    );
    assert_eq!(key("Sessions"), Some("<Control>1"));
    assert_eq!(key("Integrations"), Some("<Control>4"));
    assert_eq!(key("Send"), Some("Return"));
    assert_eq!(key("New line"), Some("<Shift>Return"));

    window.act("win.cheat-sheet");
    let texts = window.window_texts();
    for heading in [
        "General",
        "View",
        "Go",
        "Composer",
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
            .find(|button| button.label().as_deref() == Some("Restore defaults"))
            .expect("Restore defaults")
    };
    let (record, _, reset) = row_buttons("Reconnect");
    assert!(!reset.is_sensitive());
    assert!(!restore().is_sensitive());

    // Ctrl+N is New Session's: refused, saying so.
    record.emit_clicked();
    assert_eq!(record.label().as_deref(), Some("Press shortcut"));
    press(gdk::Key::n, gdk::ModifierType::CONTROL_MASK);
    assert!(
        has(
            &window.window_texts(),
            "Ctrl+N is New session’s. Change that one first."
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
    assert_eq!(buttons[0].label().as_deref(), Some("Record shortcut"));
    assert!(!buttons[1].is_sensitive());
    settings.close();
    assert!(cheat_sheet_keys(&window).contains(&("Hub".to_owned(), String::new())));

    // Reset puts Reconnect back; Restore defaults puts back the rest.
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
        .find(|button| button.label().as_deref() == Some("Restore defaults"))
        .expect("Restore defaults")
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
    assert_eq!(window.list_title().0, "Sessions");
    let shown = window.shows_sidebar();
    window.act("win.toggle-sidebar");
    assert_eq!(window.shows_sidebar(), !shown);
}

/// The commands a window sent, with their machines.
pub(crate) type Sent = Rc<RefCell<Vec<(HostId, CommandBody)>>>;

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
    assert_eq!(
        skills.tab_titles(),
        ["Library 2", "Accounts 1", "Projects 1"]
    );
    // What a tab is for is behind the info button, which follows the shown tab.
    let about = |tab: crate::skills::Tab| {
        let mut buttons: Vec<gtk::Button> = Vec::new();
        crate::window::find_all_for_test(window.root().upcast_ref(), &mut buttons);
        buttons
            .iter()
            .any(|b| b.tooltip_text().as_deref() == Some(tab.about()))
    };
    assert!(about(crate::skills::Tab::Library));
    let account = skills.rows(crate::skills::Tab::Account);
    let page = account.first().expect("an account skill");
    let stack = page
        .ancestor(gtk::Stack::static_type())
        .and_downcast::<gtk::Stack>()
        .expect("the tabs");
    let shown = page
        .ancestor(adw::PreferencesPage::static_type())
        .expect("the account tab");
    stack.set_visible_child(&shown);
    assert!(about(crate::skills::Tab::Account) && !about(crate::skills::Tab::Library));
    stack.set_visible_child_name("library");
    let texts = skills.texts();
    assert!(!has(&texts, crate::skills::Tab::Library.about()));
    for wanted in [
        "review-pr",
        "Review a pull request for bugs and style",
        "Claude, Codex",
        "Synced through your hub",
        "Every machine linked to your hub",
        "pdf",
        "Claude (work) · devbox",
        "release-notes",
        ".claude/skills/release-notes",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    // A long name and the status wrap in a narrow window rather than being cut.
    let mut labels: Vec<gtk::Label> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut labels);
    let status = labels
        .iter()
        .find(|label| label.label().contains("in library"))
        .expect("the status line");
    assert!(status.wraps() && status.ellipsize() == gtk::pango::EllipsizeMode::None);
    let skill = skills
        .rows(crate::skills::Tab::Library)
        .into_iter()
        .find_map(|row| row.downcast::<adw::ExpanderRow>().ok())
        .expect("a skill row");
    assert_eq!(skill.title_lines(), 3);

    // review-pr's one switch turns it off on every machine, sent to one of them only.
    let rows = skills.rows(crate::skills::Tab::Library);
    assert!(
        !rows
            .iter()
            .any(|row| row.title() == "laptop" || row.title() == "devbox"),
        "no switch per machine on the hub's library"
    );
    let switch = rows
        .iter()
        .filter_map(|row| row.clone().downcast::<adw::SwitchRow>().ok())
        .find(|row| {
            row.title() == "Every machine linked to your hub"
                && row
                    .parent()
                    .and_then(|p| p.ancestor(adw::ExpanderRow::static_type()))
                    .and_downcast::<adw::ExpanderRow>()
                    .is_some_and(|e| e.title() == "review-pr")
        })
        .expect("review-pr's switch");
    assert!(switch.is_active());
    switch.set_active(false);
    until("the switch is sent", || !sent.borrow().is_empty());
    settle(Duration::from_millis(50));
    assert_eq!(
        *sent.borrow(),
        [(
            HostId::new("devbox"),
            CommandBody::SetSkillEnabled {
                name: "review-pr".to_owned(),
                enabled: false
            }
        )]
    );

    // New Skill writes a SKILL.md through devbox, which the hub gives laptop.
    let (import, new_skill) = skills.header_buttons();
    assert!(import.is_visible() && new_skill.is_visible());
    new_skill.emit_clicked();
    let editor: adw::Dialog = top_dialog(&window);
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

    // A new skill named as one of the library's replaces it, so it asks first and sends
    // nothing until confirmed.
    new_skill.emit_clicked();
    let editor: adw::Dialog = top_dialog(&window);
    entry(&editor, "Name").set_text("deploy");
    entry(&editor, "Description").set_text("Ship it");
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(editor.upcast_ref(), &mut buttons);
    let replace = buttons
        .into_iter()
        .find(|b| b.label().as_deref() == Some("Replace…"))
        .expect("Replace…");
    sent.borrow_mut().clear();
    replace.emit_clicked();
    let confirmation: adw::Dialog = top_dialog(&window);
    assert_eq!(confirmation.title(), "Replace this skill?");
    // Its red button names where the skill is replaced.
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(confirmation.upcast_ref(), &mut buttons);
    assert!(
        buttons
            .iter()
            .any(|b| b.label().as_deref() == Some("Replace on all your machines")),
        "no Replace on all your machines"
    );
    assert!(sent.borrow().is_empty());
    confirmation.close();
    editor.close();
    settle(Duration::from_millis(50));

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
    // It names the skill and every machine, and, as it reaches all of them, wants the name typed.
    let confirmation: adw::Dialog = top_dialog(&window);
    assert_eq!(confirmation.title(), "Delete this skill?");
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(confirmation.upcast_ref(), &mut buttons);
    let delete = buttons
        .into_iter()
        .find(|b| b.label().as_deref() == Some("Delete from all your machines"))
        .expect("Delete from all your machines");
    assert!(!delete.is_sensitive());
    let mut entries: Vec<adw::EntryRow> = Vec::new();
    crate::window::find_all_for_test(confirmation.upcast_ref(), &mut entries);
    entries
        .first()
        .expect("the name to type")
        .set_text("deploy");
    assert!(delete.is_sensitive());
    sent.borrow_mut().clear();
    delete.emit_clicked();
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
        "MCP servers &amp; skills",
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
fn a_bot_on_a_machine_linked_to_a_hub_sends_each_sender_to_their_personal_agent() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    window.set_sender(Rc::new(move |_: HostId, command: CommandBody| {
        Box::pin(async move {
            Ok(match command {
                CommandBody::ListBots => CommandResult::Bots {
                    bots: vec![trash_can()],
                },
                CommandBody::GetHubLink => CommandResult::HubLink {
                    is_hub: false,
                    hub: Some(herder_protocol::LinkedHub {
                        address: "home.example.net:7447".to_owned(),
                        fingerprint: "ab12".to_owned(),
                        backup: true,
                        secrets: false,
                        cliproxyapi: None,
                    }),
                    volume: None,
                    local_hub: false,
                },
                _ => CommandResult::Applied,
            })
        })
    }));
    window.show_machines(&bot_fleet());
    window.root().present();
    window.pick_for_test(crate::lists::Section::Integrations);
    until("the bots", || {
        has(&window.integrations_texts(), "1 workspace")
    });
    window.open_bot(
        &HostId::new("studio"),
        &herder_protocol::BotId::new("trash-can"),
    );
    until("the hub", || {
        has(&window.integrations_texts(), "personal agent")
    });
    let texts = window.integrations_texts();
    for wanted in [
        "Messages",
        "Each person talks to their own personal agent",
        "Linked to home.example.net:7447.",
        "Reply there to answer its questions; Stop stops it.",
        "People",
        "Remove bot",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    // A bot with a hub starts no sessions of its own, so nothing says what they run on.
    assert!(!has(&texts, "New threads"), "{texts:?}");
}

#[gtk::test]
fn a_bots_person_sheet_changes_their_switches_and_herder_user() {
    let (window, sent) = bot_people_window();
    window.pick_for_test(crate::lists::Section::Integrations);
    until("the bots", || {
        has(&window.integrations_texts(), "1 workspace")
    });
    window.open_bot(
        &HostId::new("studio"),
        &herder_protocol::BotId::new("trash-can"),
    );
    until("the memory", || has(&window.integrations_texts(), "1 fact"));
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
        "Remove…",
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

    // Removing them asks first, naming the bot they are removed from, and only then removes.
    sent.borrow_mut().clear();
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(sheet.upcast_ref(), &mut buttons);
    buttons
        .iter()
        .find(|button| button.label().as_deref() == Some("Remove…"))
        .expect("Remove…")
        .emit_clicked();
    settle(Duration::from_millis(50));
    let ask = top_dialog(&window);
    assert_eq!(ask.title(), "Remove this person?");
    let texts = dialog_texts(&ask);
    for wanted in [
        "Alex",
        "U04ALEX002",
        "Can be undone",
        "Remove from bot trash-can",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    // The page asks for the bots' statuses every few seconds, which changes nothing.
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|command| matches!(command, CommandBody::PutBot { .. })),
        "removed before it was confirmed"
    );
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(ask.upcast_ref(), &mut buttons);
    buttons
        .iter()
        .find(|button| button.label().as_deref() == Some("Remove from bot trash-can"))
        .expect("the confirm button")
        .emit_clicked();
    settle(Duration::from_millis(50));
    assert!(sent.borrow().iter().any(|command| matches!(
        command,
        CommandBody::PutBot { bot } if !bot.allow.iter().any(|u| u.external_user_id == "U04ALEX002")
    )));
}

#[gtk::test]
fn a_bots_instructions_and_memory_open_in_one_sheet() {
    let (window, sent) = bot_people_window();
    window.pick_for_test(crate::lists::Section::Integrations);
    until("the bots", || {
        has(&window.integrations_texts(), "1 workspace")
    });
    window.open_bot(
        &HostId::new("studio"),
        &herder_protocol::BotId::new("trash-can"),
    );
    until("the memory", || has(&window.integrations_texts(), "1 fact"));
    assert!(has(&window.integrations_texts(), "None"));
    window
        .integrations_rows()
        .iter()
        .find(|row| row.title() == "Memory")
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
        "Memory · 1",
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
    until("the new fact", || has(&dialog_texts(&sheet), "Memory · 2"));
    assert!(sent.borrow().iter().any(|command| matches!(
        command,
        CommandBody::SetBotFact { fact_id: None, text, .. } if text == "Releases go out on Tuesdays"
    )));

    // Clearing the memory asks first and says nothing brings the facts back.
    sent.borrow_mut().clear();
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(sheet.upcast_ref(), &mut buttons);
    buttons
        .iter()
        .find(|button| button.label().as_deref() == Some("Clear memory…"))
        .expect("Clear memory…")
        .emit_clicked();
    settle(Duration::from_millis(50));
    let ask = top_dialog(&window);
    assert_eq!(ask.title(), "Delete this memory?");
    let texts = dialog_texts(&ask);
    for wanted in [
        "This can’t be undone",
        "herder keeps no copy. The bot knows these facts again only if someone tells it.",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    // The page asks for the bots' statuses every few seconds, which changes nothing.
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|command| matches!(command, CommandBody::ClearBotMemory { .. })),
        "cleared before it was confirmed"
    );
}

#[gtk::test]
fn bots_list_the_bots_conversations_by_bot() {
    let (window, _) = bot_people_window();
    window.pick_for_test(crate::lists::Section::Bots(None));
    settle(Duration::from_millis(200));
    assert_eq!(window.list_title().0, "Bots");
    let texts = window.list_texts();
    for wanted in ["trash-can", "Title of b1", "Kim · #general"] {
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
    fn log_in_account(
        &self,
        host_id: HostId,
        account_id: herder_protocol::AccountId,
        on_event: Box<dyn Fn(crate::providers::LoginEvent)>,
    ) -> Option<crate::providers::LoginInput> {
        self.0
            .borrow_mut()
            .push(format!("log in {account_id} on {host_id}"));
        on_event(crate::providers::LoginEvent::Output(
            b"\x1b[1mBrowser didn't open? Use the url below to sign in:\x1b[0m\r\n\r\n\
              https://claude.ai/oauth/authorize?code=true&client_id=demo\r\n\r\n\
              Paste code here if prompted > "
                .to_vec(),
        ));
        // What is typed goes nowhere: the fake login never reads it.
        let (input, _) = tokio::sync::mpsc::unbounded_channel();
        Some(input)
    }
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
        _: Box<dyn FnOnce(Result<String, crate::machines::Failed>)>,
    ) {
    }
    /// The link with the hub's sign-in pass, as a hub gives it: it works for 15 minutes.
    fn share(&self, done: Box<dyn FnOnce(Result<herder_client_core::FleetLink, String>)>) {
        let mut link = shared_link();
        let expires_at =
            Timestamp::from_second(Timestamp::now().as_second() + 15 * 60 - 1).expect("a time");
        link.machines[0].pass = Some(herder_protocol::SignInPass {
            wireguard: None,
            relay: Some(herder_protocol::RelayGrant {
                url: "https://relay.example.com".to_owned(),
                token: "t".to_owned(),
                expires_at,
            }),
        });
        done(Ok(link));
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

/// The remote fleet's reach, the Hub row's title and the page's status.
const REACHED: &str =
    "Works from anywhere through the hub’s public address, your router’s VPN and Tailscale";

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
    until("the remote access row", || {
        has(&window.hub_texts(), REACHED)
    });
    window
        .hub_rows()
        .into_iter()
        .find(|row| row.title() == REACHED)
        .expect("the row")
        .emit_activate();
    settle(Duration::from_millis(50));

    // The reach in a sentence, each machine's route, then every way in with its state.
    let summary = REACHED;
    let texts = window.hub_texts();
    for wanted in [
        summary,
        "Machines",
        "Through herder-hub-0 · 12 ms",
        "Tailscale · 38 ms",
        "Local network · 61 ms",
        "Ways in",
        "Public address",
        "hub.example.com",
        "Tailscale",
        "2 machines · 1 answering",
        "VPN app",
        "Your WireGuard",
        "1 config · up now",
        "herder’s VPN",
        "Cloudflare",
        "Browser sign-in",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    // Nothing reaches the fleet only when nothing is set up, so no import leads the page.
    assert!(!has(&texts, "Import WireGuard config…"));
    // The working ways come first, and each opens on its facts, one at a time.
    let ways: Vec<adw::ExpanderRow> = all_in(&window);
    let ways: Vec<adw::ExpanderRow> = ways
        .into_iter()
        .filter(|row| row.has_css_class("way-in"))
        .collect();
    let names: Vec<String> = ways.iter().map(|row| row.title().to_string()).collect();
    assert_eq!(names.first().map(String::as_str), Some("Public address"));
    assert_eq!(names.last().map(String::as_str), Some("Browser sign-in"));
    let public = &ways[0];
    let tailscale = ways
        .iter()
        .find(|row| row.title() == "Tailscale")
        .expect("Tailscale");
    public.set_expanded(true);
    tailscale.set_expanded(true);
    assert!(!public.is_expanded());
    let texts = window.hub_texts();
    for wanted in [
        "Connected through it now",
        "Sends cf-access-client-id, cf-access-client-secret",
        "Open herder-hub-0",
        "Home router",
        "Import another…",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }

    // A route is pinned, disabled or moved through its menu.
    let menus: Vec<gtk::MenuButton> = all_in(&window);
    let menu = menus
        .iter()
        .find(|m| m.tooltip_text().as_deref() == Some("How this route is used"))
        .expect("a route's menu");
    assert_eq!(menu.label().as_deref(), Some("Automatic"));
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
        .find(|b| b.label().as_deref() == Some("Import another…"))
        .expect("Import another…")
        .emit_clicked();
    settle(Duration::from_millis(50));
    let views: Vec<gtk::TextView> = all_in(&window);
    let text = views.last().expect("the config's text");
    text.buffer().set_text("[Interface]");
    entry(&window.root(), "Name").set_text("Office");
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

    // Turning the hub's WireGuard off asks first, naming the hub and what every machine
    // loses, and needs the endpoint typed; then it keeps the rest of the hub's settings.
    let buttons: Vec<gtk::Button> = all_in(&window);
    buttons
        .iter()
        .find(|b| b.label().as_deref() == Some("Turn off on hub…"))
        .expect("Turn off on hub…")
        .emit_clicked();
    settle(Duration::from_millis(50));
    let texts = window.window_texts();
    for wanted in [
        "Turn off this Hub WireGuard?",
        "Every machine on hub herder-hub-0",
        "This can’t be undone",
        "The hub’s WireGuard keys and every device’s pairing are deleted. Turned on again, it has \
         new keys, and each device joins it again on its next connection.",
        "Type home.example.net:51900 to confirm",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    let buttons: Vec<gtk::Button> = all_in(&window);
    let confirm = buttons
        .iter()
        .find(|b| b.label().as_deref() == Some("Turn off on hub herder-hub-0"))
        .expect("the confirmation")
        .clone();
    assert!(!confirm.is_sensitive());
    let entries: Vec<adw::EntryRow> = all_in(&window);
    entries
        .iter()
        .find(|e| e.title() == "Type home.example.net:51900 to confirm")
        .expect("the confirmation's field")
        .set_text("home.example.net:51900");
    assert!(confirm.is_sensitive());
    assert!(!sent.borrow().iter().any(|command| matches!(
        command,
        CommandBody::SetRemoteAccess { settings } if settings.wireguard.is_none()
    )));
    confirm.emit_clicked();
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
        "One per line, as Name: value. Sends cf-access-client-id, cf-access-client-secret now; \
         saving replaces them. Kept on this device only, never sent to the machine.",
        "Remove headers…",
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

/// The commands a window sent, with the machine each went to.
type SentTo = Rc<RefCell<Vec<(HostId, CommandBody)>>>;

/// The api session asking for a secret: `request` an agent's `request_secret`, else its
/// `store_secret`; a window whose machines include `hub-0`, the hub box fetches secrets
/// from, and the commands it sends with the machine each went to.
pub fn secret_asked(request: bool) -> (MainWindow, SentTo) {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&sent);
    window.set_sender(Rc::new(move |host_id, command| {
        log.borrow_mut().push((host_id, command.clone()));
        let reply = match command {
            CommandBody::GetHubLink => serde_json::from_value(serde_json::json!({
                "type": "hub_link",
                "is_hub": false,
                "hub": {
                    "address": "hub-0:7447",
                    "fingerprint": "CD".repeat(32),
                    "backup": true,
                    "secrets": true,
                },
            }))
            .expect("a hub link"),
            CommandBody::ListSecrets => serde_json::from_value(serde_json::json!({
                "type": "secrets",
                "sets": [
                    { "name": "homelab", "hosts": ["h1"] },
                    { "name": "personal", "hosts": [] },
                ],
                "secrets": [{
                    "set": "personal",
                    "name": "CF_HOMELAB_ACCESS_TOKEN",
                    "description": "Old token",
                    "updated_at": "2026-01-01T00:00:00Z",
                }],
            }))
            .expect("the secrets"),
            CommandBody::GetSecretToStore { .. } => CommandResult::SecretToStore {
                value: herder_protocol::SecretValue::new("-----BEGIN KEY-----").expect("a value"),
            },
            _ => CommandResult::Applied,
        };
        Box::pin(async move { Ok(reply) })
    }));
    let (status, mut update) = moment("approval");
    for event in &mut update.events {
        if let EventBody::ItemAdded { item } = &mut event.body
            && let herder_protocol::ItemBody::ToolCall { name, input } = &mut item.body
            && item.id == herder_protocol::ItemId::new("c6")
        {
            let tool = if request {
                "request_secret"
            } else {
                "store_secret"
            };
            *name = format!("mcp__herder__{tool}");
            *input = serde_json::json!({});
        }
        if let EventBody::ApprovalRequested {
            secret,
            secret_request,
            ..
        } = &mut event.body
        {
            if request {
                *secret_request = Some(herder_protocol::SecretRequest {
                    set: "homelab".to_owned(),
                    name: "CF_HOMELAB_ACCESS_TOKEN".to_owned(),
                    description: "Cloudflare API token, Zone DNS edit on homelab.dev. \
                                  dash.cloudflare.com/profile/api-tokens → Create Token → \
                                  Edit zone DNS → homelab.dev"
                        .to_owned(),
                    replaces: false,
                });
            } else {
                *secret = Some(herder_protocol::SecretStoreRequest {
                    path: "~/Downloads/AuthKey_X.p8".to_owned(),
                    bytes: 257,
                    fingerprint: "1a2b3c4d".to_owned(),
                    set: "homelab".to_owned(),
                    name: "ASC_PRIVATE_KEY".to_owned(),
                    description: "App Store Connect API key".to_owned(),
                    delete_file_after: true,
                });
            }
        }
    }
    let mut fleet = machines(status);
    let mut hub = crate::lists::tests::machine("hub", "hub-0", Vec::new());
    hub.fingerprint = "cd".repeat(32);
    fleet.push(hub);
    window.show_machines(&fleet);
    window.apply(&api(), &update);
    window.open(&api());
    (window, sent)
}

/// Whether the secret card says storing replaces a value.
fn warns_of_replacing(view: &crate::session_view::SessionView) -> bool {
    let mut boxes: Vec<gtk::Box> = Vec::new();
    crate::window::find_all_for_test(&view.request_card().expect("the card"), &mut boxes);
    boxes
        .iter()
        .any(|b| b.has_css_class("replaces") && b.get_visible())
}

fn to_hub(sent: &[(HostId, CommandBody)]) -> Vec<CommandBody> {
    sent.iter()
        .filter(|(host, _)| *host == HostId::new("hub"))
        .map(|(_, command)| command.clone())
        .collect()
}

#[gtk::test]
fn a_secret_request_stores_the_value_on_the_hub_in_the_set_picked() {
    let (window, sent) = secret_asked(true);
    let view = window.session_view();
    assert_eq!(view.bottom_child().as_deref(), Some("request"));
    until("the hub's sets", || {
        has(&view.request_texts(), "→ homelab · hub-0")
    });
    let texts = view.request_texts();
    for wanted in [
        "CF_HOMELAB_ACCESS_TOKEN",
        "Decline",
        "Cloudflare API token, Zone DNS edit on homelab.dev.",
        "Create Token",
        "Edit zone DNS",
        "Paste",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    // The Board's card opens the session for the value rather than allowing it blind.
    let buttons = |label: &str| {
        let mut all: Vec<gtk::Button> = Vec::new();
        crate::window::find_all_for_test(window.root().upcast_ref(), &mut all);
        all.iter()
            .filter(|b| b.label().as_deref() == Some(label))
            .count()
    };
    until("the Board's card", || buttons("Open") == 1);
    assert_eq!(buttons("Allow"), 0);
    // homelab holds no such secret; personal does, and says storing there replaces it.
    assert!(!warns_of_replacing(view));
    view.pick_secret_set("personal");
    assert!(has(&view.request_texts(), "→ personal · hub-0"));
    assert!(warns_of_replacing(view));

    view.enter_secret("cf-token-value");
    until("the value is stored", || {
        sent.borrow()
            .iter()
            .any(|(_, c)| matches!(c, CommandBody::ConfirmSecretStored { .. }))
    });
    let hub = to_hub(&sent.borrow());
    assert!(
        hub.iter().any(|c| matches!(c,
            CommandBody::PutSecret { set, name, description, value, .. }
                if set == "personal" && name == "CF_HOMELAB_ACCESS_TOKEN"
                    && description.starts_with("Cloudflare API token")
                    && value.expose() == "cf-token-value")),
        "{hub:?}"
    );
    let confirmed = sent
        .borrow()
        .iter()
        .find(|(_, c)| matches!(c, CommandBody::ConfirmSecretStored { .. }))
        .cloned();
    assert_eq!(
        confirmed,
        Some((
            HostId::new("h1"),
            CommandBody::ConfirmSecretStored {
                session_id: SessionId::new("s-api"),
                approval_id: ApprovalId::new("ap1"),
                set: "personal".to_owned(),
                assertion: None,
            }
        ))
    );

    view.click("Decline");
    settle(Duration::from_millis(50));
    assert_eq!(
        sent.borrow().last().map(|(_, c)| c.clone()),
        Some(CommandBody::AnswerApproval {
            session_id: SessionId::new("s-api"),
            approval_id: ApprovalId::new("ap1"),
            decision: ApprovalDecision::Deny,
        })
    );
}

#[gtk::test]
fn an_empty_secret_is_not_stored() {
    let (window, sent) = secret_asked(true);
    let view = window.session_view();
    until("the hub's sets", || {
        has(&view.request_texts(), "→ homelab · hub-0")
    });
    view.enter_secret("");
    settle(Duration::from_millis(50));
    assert!(
        to_hub(&sent.borrow())
            .iter()
            .all(|c| matches!(c, CommandBody::ListSecrets))
    );
}

#[gtk::test]
fn allowing_a_store_secret_puts_the_machines_value_on_the_hub() {
    let (window, sent) = secret_asked(false);
    let view = window.session_view();
    until("the hub's name", || {
        has(&view.request_texts(), "Store ASC_PRIVATE_KEY on hub-0?")
    });
    let texts = view.request_texts();
    for wanted in [
        "Approval",
        "App Store Connect API key",
        "From",
        "~/Downloads/AuthKey_X.p8 · 257 B",
        "Set",
        "Deleted once stored",
        "Fingerprint",
        "1a2b3c4d",
        "Allow",
        "Deny",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    view.pick_secret_set("personal");
    view.click("Allow");
    until("the value is stored", || {
        sent.borrow()
            .iter()
            .any(|(_, c)| matches!(c, CommandBody::ConfirmSecretStored { .. }))
    });
    let sent = sent.borrow();
    assert!(
        sent.iter().any(|(host, c)| *host == HostId::new("h1")
            && matches!(c, CommandBody::GetSecretToStore { .. }))
    );
    assert!(to_hub(&sent).iter().any(|c| matches!(c,
        CommandBody::PutSecret { set, name, value, .. }
            if set == "personal" && name == "ASC_PRIVATE_KEY"
                && value.expose() == "-----BEGIN KEY-----")));
    // Allow never answers the approval itself: the machine resolves it once confirmed.
    assert!(
        !sent
            .iter()
            .any(|(_, c)| matches!(c, CommandBody::AnswerApproval { .. }))
    );
}

/// A prompt queued on the machine: `by` a user, or another agent's message.
fn queued(id: &str, text: &str, by: &str, agent: bool) -> herder_protocol::QueuedPrompt {
    serde_json::from_value(serde_json::json!({
        "prompt_id": id,
        "text": text,
        "images": if id == "q1" { 2 } else { 0 },
        "files": 0,
        "by": by,
        "agent_message": agent.then(|| serde_json::json!({
            "sender_session_id": "s-docs", "message_id": "m1", "hop_count": 1,
            "permission_ceiling": "ask",
        })),
    }))
    .expect("a queued prompt")
}

#[gtk::test]
fn the_queue_shows_over_the_composer_and_sends_merges_and_moves_its_messages() {
    let (window, sent) = open("chat");
    let (status, _) = moment("chat");
    let mut fleet = machines(status);
    fleet[0].sessions[0].queue = vec![
        queued("q1", "Then add a metrics endpoint", "dev", false),
        queued("q2", "The docs say the port is 8080", "agent", true),
        queued("q3", "And update the changelog", "dev", false),
    ];
    window.show_machines(&fleet);
    let tray = window.session_view().queue_tray();
    let shown = tray.shown().expect("the tray");
    for wanted in [
        "Runs after this turn",
        "3",
        "Merge into one",
        "Then add a metrics endpoint",
        "2",
        // The agent that sent it, by its session's title.
        "Title of s-docs",
        "The docs say the port is 8080",
    ] {
        assert!(has(&shown, wanted), "{wanted} in {shown:?}");
    }
    tray.act("send-now", 1);
    tray.act("up", 2);
    tray.click_merge();
    until("the commands", || sent.borrow().len() >= 3);
    let sent = sent.borrow();
    let ids = |list: &[herder_protocol::PromptId]| {
        list.iter()
            .map(|id| id.as_str().to_owned())
            .collect::<Vec<_>>()
    };
    assert!(sent.iter().any(|c| matches!(
        c,
        CommandBody::SendQueuedNow { prompt_id, .. } if prompt_id.as_str() == "q2"
    )));
    assert!(sent.iter().any(|c| matches!(
        c,
        CommandBody::MoveQueued { prompt_id, before: Some(before), .. }
            if prompt_id.as_str() == "q3" && before.as_str() == "q2"
    )));
    assert!(sent.iter().any(|c| matches!(
        c,
        CommandBody::MergeQueued { prompt_ids, .. } if ids(prompt_ids) == ["q1", "q3"]
    )));
}

/// A window showing the agent's chat up to its event `seq`, with a note in its queue and, if
/// `asked`, a message of the person's.
fn open_agent_chat(seq: u64, asked: bool) -> (MainWindow, SessionKey) {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    window.set_sender(Rc::new(|_, _| {
        Box::pin(async { Ok(CommandResult::Applied) })
    }));
    let (mut fleet, key, mut update) = agent_chat(true);
    fleet[0].sessions[0].queue = vec![
        queued("q1", "[herder] Your helper s-docs asks", "dev", true),
        queued("q2", "And the changelog?", "dev", false),
    ];
    if !asked {
        fleet[0].sessions[0].queue.truncate(1);
        fleet[0].sessions[0].status = SessionStatus::Running;
    }
    update.events.retain(|event| event.seq <= seq);
    window.show_machines(&fleet);
    window.apply(&key, &update);
    window.open(&key);
    (window, key)
}

#[gtk::test]
fn the_agents_chat_leaves_out_its_activity_until_asked() {
    let (window, _) = open_agent_chat(u64::MAX, true);
    let view = window.session_view();
    let shown = [
        "Get it fixed and merged.",
        "A helper is on it.",
        "+ PR 1342 helper finished",
        "The padding fix is merged",
        // A note that came with the person's message.
        "+ Release checklist finished",
        "Does the release still go out today?",
        "it can go out as planned",
    ];
    let left_out = [
        "(quiet)",
        "asked for approval",
        "Fix the settings padding (helper) finished",
        "Checking the merge",
        "ledger",
    ];
    let texts = view.transcript_texts();
    for wanted in shown {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    for hidden in left_out {
        assert!(!has(&texts, hidden), "{hidden} in {texts:?}");
    }
    let prompts = view.checkpoint_rail().prompts();
    assert_eq!(prompts.len(), 2, "{prompts:?}");
    let tray = view.queue_tray().shown().expect("the person's message");
    assert!(has(&tray, "And the changelog?"), "{tray:?}");
    assert!(!has(&tray, "[herder]"), "{tray:?}");

    view.activate("agent-activity");
    let texts = view.transcript_texts();
    for wanted in shown.map(|text| text.trim_start_matches("+ ")) {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    for wanted in left_out {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    let tray = view.queue_tray().shown().expect("the queue");
    assert!(has(&tray, "[herder] Your helper s-docs asks"), "{tray:?}");

    view.activate("agent-activity");
    assert!(!has(&view.transcript_texts(), "(quiet)"));
}

#[gtk::test]
fn a_turn_for_the_agent_alone_shows_nothing_while_it_runs() {
    use herder_client_core::SessionUpdate;
    use herder_protocol::{Item, ItemBody, ItemId, TurnId};
    // The second turn, up to its quiet reply.
    let (_, _, update) = agent_chat(true);
    let ended = update
        .events
        .iter()
        .filter(|event| matches!(event.body, EventBody::TurnCompleted { .. }))
        .map(|event| event.seq)
        .take(2)
        .collect::<Vec<_>>();
    let [first, second] = ended[..] else {
        panic!("two turns: {ended:?}");
    };
    let shown = |window: &MainWindow| {
        let view = window.session_view();
        (
            view.transcript_texts(),
            view.header_for_test(),
            view.stop_for_test(),
        )
    };
    let (window, _) = open_agent_chat(first, false);
    let before = shown(&window);
    assert!(!before.2);
    for seq in first + 1..=second {
        let (window, _) = open_agent_chat(seq, false);
        assert_eq!(shown(&window), before, "at {seq}");
    }

    // Nor does what streams, even half of the reply that says so.
    let (window, key) = open_agent_chat(second - 2, false);
    let streams = |text: &str| SessionUpdate {
        events: Vec::new(),
        streaming: vec![Item {
            agent_message: None,
            follow_up: None,
            parent_call_id: None,
            reply_to: None,
            id: ItemId::new("i6"),
            turn_id: TurnId::new("t2"),
            body: ItemBody::AssistantMessage { text: text.into() },
        }],
    };
    for text in ["(qui", "(quiet)"] {
        window.apply(&key, &streams(text));
        window.flush();
        assert_eq!(shown(&window), before, "streaming {text}");
    }

    // A message of the person's that waits for the turn shows that it runs.
    let (window, _) = open_agent_chat(second - 1, true);
    assert!(shown(&window).2);
}

#[gtk::test]
fn the_agents_latest_events_show_no_quiet_turn_they_cut() {
    let (_, _, update) = agent_chat(true);
    let (window, key) = open_agent_chat(0, false);
    // The second turn, still running, from after its note.
    let cut = update.events[8..10].to_vec();
    assert!(matches!(cut[0].body, EventBody::ItemAdded { .. }));
    window.show_latest(&key, cut);
    window.flush();
    let texts = window.session_view().transcript_texts();
    assert!(!has(&texts, "answer"), "{texts:?}");
    // A later answer is there at once.
    window.show_latest(&key, update.events[20..25].to_vec());
    window.flush();
    let texts = window.session_view().transcript_texts();
    assert!(has(&texts, "The padding fix is merged"), "{texts:?}");
    assert!(!has(&texts, "Checking the merge"), "{texts:?}");
}

#[gtk::test]
fn find_steps_through_the_blocks_that_match_from_the_newest() {
    let (window, _) = open("chat");
    let view = window.session_view();
    view.activate("find");
    let find = view.find_bar();
    find.type_query("router");
    let first = find.current().expect("a match");
    assert!(find.position().ends_with("of 2"), "{}", find.position());
    assert!(find.position().starts_with("2 "), "{}", find.position());
    find.step(-1);
    assert!(find.current() < Some(first));
    assert!(find.position().starts_with("1 "), "{}", find.position());
    find.type_query("no such words");
    assert_eq!(find.position(), "No matches");
    assert_eq!(find.current(), None);
}

#[gtk::test]
fn the_rail_marks_each_message_and_shows_it_with_the_start_of_its_reply() {
    let (window, _) = open("switched");
    let rail = window.session_view().checkpoint_rail();
    let prompts = rail.prompts();
    assert_eq!(
        prompts.first().map(String::as_str),
        Some("Add a health endpoint and test it.")
    );
    let card = rail.hover_at(0);
    assert_eq!(card[0], "Add a health endpoint and test it.");
    assert_eq!(card.len(), 2, "{card:?}");
}

#[gtk::test]
fn spawned_children_are_one_card_with_their_states() {
    let (window, _) = open("chat");
    let texts = window.session_view().transcript_texts();
    for wanted in [
        "Started 1 agent",
        "1 working",
        "Title of s-tests",
        "Working",
        "write the tests",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
}

/// The api session after five reports from four of its agents, with the iOS build's in `ios`.
fn reports(ios: SessionStatus) -> MainWindow {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    window.set_sender(Rc::new(|_, _| {
        Box::pin(async { Ok(CommandResult::Applied) })
    }));
    window.show_machines(&reports_fleet(ios));
    window.apply(&api(), &moment("reports").1);
    window.open(&api());
    window
}

#[gtk::test]
fn plain_reports_are_one_line_that_opens_the_agents_in_the_inspector() {
    let window = reports(SessionStatus::NeedsYou);
    let view = window.session_view();
    let texts = view.transcript_texts();
    // The five reports, the changelog's two among them, are one line; none of their text.
    assert!(has(&texts, "4 agents reported"), "{texts:?}");
    for report in ["Drafted the 0.29 entries", "Bumped 14 crates", "report:"] {
        assert!(!has(&texts, report), "{report} in {texts:?}");
    }
    // The agents that need the owner still show where they stand.
    assert!(has(&texts, "Needs you"), "{texts:?}");

    view.transcript_button("Read the reports").emit_clicked();
    until("the inspector on the agents", || {
        view.open_inspector().page().as_deref() == Some("agents")
    });
    let agents = view.open_inspector().agent_texts();
    for wanted in [
        "Update the changelog",
        "Check the iOS build on a simulator",
        // The last to report is open, on its latest report.
        "The release notes are in docs/releases/0.29.md, ready for review.",
    ] {
        assert!(has(&agents, wanted), "{wanted} in {agents:?}");
    }
    assert!(!has(&agents, "Grouped the fixes by app"), "{agents:?}");
    // The changelog's first report is a row under its latest.
    view.show_agents(&SessionId::new("s-changelog"));
    let agents = view.open_inspector().agent_texts();
    for wanted in [
        "Grouped the fixes by app",
        "Earlier report",
        "Drafted the 0.29 entries from the PRs merged since 0.28.0.",
    ] {
        assert!(has(&agents, wanted), "{wanted} in {agents:?}");
    }
}

#[gtk::test]
fn a_failed_childs_report_stays_in_the_transcript() {
    let window = reports(SessionStatus::Idle);
    let mut machines = reports_fleet(SessionStatus::Idle);
    // The release notes' child failed after its report: the report stands; the rest are a line.
    if let Some(head) = machines[0]
        .sessions
        .iter_mut()
        .find(|head| head.session_id.as_str() == "s-notes")
    {
        head.status = SessionStatus::Error;
    }
    window.show_machines(&machines);
    settle(Duration::from_millis(100));
    let texts = window.session_view().transcript_texts();
    assert!(
        has(
            &texts,
            "report: The release notes are in docs/releases/0.29.md"
        ),
        "{texts:?}"
    );
    assert!(has(&texts, "3 agents reported"), "{texts:?}");
}

#[gtk::test]
fn a_usage_limit_is_a_card_offering_a_retry_and_another_account_until_closed() {
    let (window, sent) = open("failed");
    let view = window.session_view();
    let texts = view.transcript_texts();
    for wanted in [
        "Claude usage limit reached on the Claude (work) account",
        "It resets 5:20pm (Europe/Vilnius). Or continue on Claude (personal) now.",
        "Retry",
        "Switch account",
        "Details",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    view.click_in_transcript("Retry");
    until("the retry", || {
        sent.borrow().iter().any(|c| matches!(
            c,
            CommandBody::SendPrompt { text, .. } if text == "Good. Now document the endpoint in the README."
        ))
    });
    view.click_in_transcript("Switch account");
    until("the switch", || {
        sent.borrow().iter().any(|c| {
            matches!(
                c,
                CommandBody::SwitchAccount { account_id, .. } if account_id.as_str() == "claude-alt"
            )
        })
    });
}

#[gtk::test]
fn the_inspector_lists_each_turns_moments_and_the_sessions_numbers() {
    let (window, _) = open("failed");
    let inspector = window.session_view().open_inspector();
    let events = inspector.event_texts();
    for wanted in [
        "2 turns",
        "Turn 2",
        "Good. Now document the endpoint in the README.",
        "Failed · usage limit reached · resets 5:20pm (Europe/Vilnius)",
        "Turn 1",
        "Add a health endpoint and test it.",
    ] {
        assert!(has(&events, wanted), "{wanted} in {events:?}");
    }
    let stats = inspector.stat_texts();
    for wanted in [
        "Turns",
        "Prompts",
        "1 done · 0 stopped · 1 failed",
        "Machine",
        "box",
    ] {
        assert!(has(&stats, wanted), "{wanted} in {stats:?}");
    }
}

/// A window showing the api session at `moment`, whose machine answers `get_attachment` with
/// the demo artifacts.
fn open_with_artifacts(name: &str) -> (MainWindow, Rc<RefCell<Vec<CommandBody>>>) {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&sent);
    window.set_sender(Rc::new(move |_, command| {
        let reply = match &command {
            CommandBody::GetAttachment { attachment_id, .. } => {
                crate::screenshots::artifact_data(attachment_id)
            }
            _ => Ok(CommandResult::Applied),
        };
        log.borrow_mut().push(command);
        Box::pin(async move { reply })
    }));
    let (status, update) = moment(name);
    window.show_machines(&machines(status));
    window.apply(&api(), &update);
    window.open(&api());
    (window, sent)
}

#[gtk::test]
fn an_artifact_is_a_card_whose_viewer_steps_through_them_and_zooms() {
    let (window, sent) = open_with_artifacts("artifacts");
    window.present();
    let view = window.session_view();
    let texts = view.transcript_texts();
    // One quiet line under each: its title, type and size.
    for wanted in [
        "Inspector stats after the change",
        "· PNG · 96 KB · Public link",
        "Test run",
        "· LOG · 170 B · No public link",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    // Open is each line's button; the rest are in its menu, and the private log has no link
    // to copy.
    assert!(!has(&texts, "Download"), "Download in {texts:?}");
    assert_eq!(
        view.transcript_button("Open in the viewer")
            .label()
            .as_deref(),
        Some("Open")
    );
    assert_eq!(
        view.transcript_menus(),
        [
            vec!["Open in browser", "Download", "Copy link"],
            vec!["Open in browser", "Download"]
        ]
    );
    // Each is fetched once, the log's first lines shown on its card.
    until("the log's lines", || {
        has(&view.transcript_texts(), "test api::health ... ok")
    });
    let fetched = || {
        sent.borrow()
            .iter()
            .filter(|c| matches!(c, CommandBody::GetAttachment { .. }))
            .count()
    };
    assert_eq!(fetched(), 2);

    view.open_artifact(AttachmentId::new(crate::screenshots::ARTIFACT_SHOT));
    until("the viewer", || view.viewer().is_some());
    let viewer = view.viewer().expect("the viewer");
    assert_eq!(viewer.versions_label(), None);
    assert_eq!(
        viewer.title(),
        (
            "Inspector stats after the change".to_owned(),
            "PNG · 96 KB".to_owned()
        )
    );
    // The first of two: it steps on, not back; a picture zooms.
    assert_eq!(viewer.buttons(), (false, true, true));
    viewer.zoom(crate::artifacts::Zoom::Scale(1.0));
    assert_eq!(viewer.percent(), "100%");
    viewer.zoom(crate::artifacts::Zoom::larger(1.0));
    assert_eq!(viewer.percent(), "110%");
    viewer.step(1);
    assert_eq!(
        viewer.title(),
        (
            "Test run".to_owned(),
            format!("LOG · {} B", crate::screenshots::TEST_LOG.len())
        )
    );
    assert_eq!(viewer.buttons(), (true, false, false));
    assert_eq!(fetched(), 2, "the viewer fetches none again");
    // Save As is Shift+Ctrl+S, as GNOME has it; Ctrl+S is Save.
    let keys = viewer.shortcut_keys();
    assert!(keys.iter().any(|k| k == "<Shift><Control>s"), "{keys:?}");
    assert!(!keys.iter().any(|k| k == "<Control>s"), "{keys:?}");
    viewer.dialog().close();
    settle(Duration::from_millis(100));
    assert!(view.viewer().is_none());
}

#[gtk::test]
fn an_artifact_published_again_shows_at_its_newest_and_earlier_ones_as_lines() {
    let (window, _) = open_with_artifacts("artifact-versions");
    window.present();
    let view = window.session_view();
    let texts = view.transcript_texts();
    let screens = "Sign-up screens: desktop, phone and form";
    for wanted in [
        format!("{screens} · Version 1, updated below"),
        format!("{screens} · Version 2, updated below"),
        screens.to_owned(),
        "· PNG · 83 KB · Public link".to_owned(),
        "· Version 3 of 3".to_owned(),
        "p95 latency".to_owned(),
    ] {
        assert!(has(&texts, &wanted), "{wanted} in {texts:?}");
    }
    // The newest's menu offers each version, newest first; one opens in the viewer.
    let menus = view.transcript_menus();
    assert!(
        menus.contains(&vec![
            "Version 3 · latest · PNG · 83 KB".to_owned(),
            "Version 2 · PNG · 83 KB".to_owned(),
            "Version 1 · PNG · 83 KB".to_owned(),
        ]),
        "{menus:?}"
    );
    // Picking version 1 in the line shows it in place of version 3.
    let mut menus: Vec<gtk::MenuButton> = Vec::new();
    crate::window::find_all_for_test(view.transcript_box().upcast_ref(), &mut menus);
    let versions = menus
        .iter()
        .find(|m| m.label().is_some_and(|l| l.starts_with("· Version")))
        .expect("the versions menu");
    versions
        .activate_action(
            "artifact.version",
            Some(&crate::screenshots::SCREENS_V1.to_variant()),
        )
        .expect("the version action");
    until("version 1 in place", || {
        has(&view.transcript_texts(), "· Version 1 of 3")
    });
    view.open_artifact(AttachmentId::new(crate::screenshots::SCREENS_V1));
    until("the viewer", || view.viewer().is_some());
    let viewer = view.viewer().expect("the viewer");
    assert_eq!(viewer.versions_label().as_deref(), Some("Version 1 of 3"));
    assert_eq!(viewer.title().1, "PNG · 83 KB · Version 1 of 3");
    // It steps through the artifacts once each, in the order the thread shows them: the
    // tall and the small picture, the recording, then the screens at their newest.
    assert_eq!(viewer.buttons(), (true, false, true));
    viewer.step(-1);
    assert_eq!(viewer.title().0, "Sign-up walkthrough");
    assert_eq!(viewer.versions_label(), None);
    viewer.step(-1);
    assert_eq!(viewer.title().0, "p95 latency");
    viewer.step(-1);
    assert_eq!(viewer.title().0, "Invoices page, full length");
    assert_eq!(viewer.buttons(), (false, true, true));
    viewer.show_version(AttachmentId::new(crate::screenshots::SCREENS_V2));
    assert_eq!(viewer.versions_label().as_deref(), Some("Version 2 of 3"));
}

#[gtk::test]
fn a_sub_agent_is_a_card_whose_page_shows_its_task_transcript_and_result() {
    let (window, _) = open("subagents");
    let view = window.session_view();
    let texts = view.transcript_texts();
    for wanted in [
        "Find the health route",
        "Completed",
        "Read the load balancer config",
        "Working",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    // Its own items show on its page, not in the conversation.
    assert!(!has(&texts, "Searching for the router."), "{texts:?}");

    view.transcript_button("Open sub-agent: Find the health route")
        .emit_clicked();
    until("the page", || view.agent_page().is_some());
    let page = view.agent_page().expect("the page");
    let texts = page.texts();
    for wanted in [
        "Explore",
        "haiku",
        "Find the health route",
        "Completed",
        "28s",
        "Task",
        "Look through src/ for where the router is built",
        "Transcript",
        "Searching for the router.",
        "\"Router::new\" in src",
        "Result",
        "The router is built in",
        "The parent conversation manages this agent.",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    page.dialog().close();
    settle(Duration::from_millis(100));

    view.transcript_button("Open sub-agent: Read the load balancer config")
        .emit_clicked();
    until("the page", || view.agent_page().is_some());
    let texts = view.agent_page().expect("the page").texts();
    for wanted in [
        "Working",
        "Waiting for the agent’s first message…",
        "Working. The result appears here when the agent finishes.",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
}

/// The api session, which `dev` prompted, on a machine whose people are `people`.
pub fn acted_for(people: &'static [&'static str]) -> MainWindow {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    window.set_sender(Rc::new(move |_, command| {
        let reply = if command == CommandBody::ListPeople {
            let people: Vec<serde_json::Value> = people
                .iter()
                .map(|id| {
                    serde_json::json!({
                        "person_id": id, "name": id, "role": "member",
                        "passkeys": [], "devices": [],
                    })
                })
                .collect();
            serde_json::from_value(serde_json::json!({ "type": "people", "people": people }))
                .expect("the people")
        } else {
            CommandResult::Applied
        };
        Box::pin(async move { Ok(reply) })
    }));
    let (status, update) = moment("chat");
    window.show_machines(&machines(status));
    window.apply(&api(), &update);
    window.open(&api());
    window
}

#[gtk::test]
fn the_acts_for_banner_says_when_the_agents_act_for_someone_gone() {
    let window = acted_for(&["alice"]);
    let view = window.session_view();
    until("the machine's people", || view.acts_for_banner().is_some());
    assert_eq!(
        view.acts_for_banner().as_deref(),
        Some(
            "These agents act for someone who is no longer on box. Send a prompt and they act for \
             you."
        )
    );
    let window = acted_for(&["alice", "dev"]);
    settle(Duration::from_millis(100));
    assert_eq!(window.session_view().acts_for_banner(), None);
}

#[gtk::test]
fn a_dollar_in_the_prompt_offers_the_sessions_skills() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&sent);
    window.set_sender(Rc::new(move |_, command| {
        log.borrow_mut().push(command);
        Box::pin(async { Ok(CommandResult::Applied) })
    }));
    let (status, update) = moment("chat");
    let mut fleet = machines(status);
    let skill = |name: &str| herder_protocol::SessionSkill {
        name: name.to_owned(),
        description: format!("About {name}"),
        source: herder_protocol::SkillSource::Library,
        path: None,
    };
    fleet[0].session_skills.insert(
        SessionId::new("s-api"),
        vec![skill("review-pr"), skill("deploy"), skill("prereview")],
    );
    window.show_machines(&fleet);
    window.apply(&api(), &update);
    window.open(&api());
    let view = window.session_view();
    assert_eq!(view.skills_offered(), None);
    view.append_prompt("Please $rev");
    assert_eq!(
        view.skills_offered(),
        Some(vec!["review-pr".to_owned(), "prereview".to_owned()])
    );
    // Return picks the first rather than sending.
    view.press_in_prompt(gtk::gdk::Key::Return);
    assert_eq!(view.prompt(), "Please $review-pr ");
    assert_eq!(view.skills_offered(), None);
    assert!(
        sent.borrow()
            .iter()
            .all(|c| !matches!(c, CommandBody::SendPrompt { .. }))
    );
    view.append_prompt("$");
    assert_eq!(view.skills_offered().map(|s| s.len()), Some(3));
    view.press_in_prompt(gtk::gdk::Key::Escape);
    assert_eq!(view.skills_offered(), None);
}

/// A window over the demo fleet with the api project on `box`, whose machine creates
/// `s-new` and lists `listing`'s folders; the commands it was sent.
fn drafting() -> (MainWindow, Rc<RefCell<Vec<CommandBody>>>) {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&sent);
    window.set_sender(Rc::new(move |_, command| {
        log.borrow_mut().push(command.clone());
        Box::pin(async move {
            Ok(match command {
                CommandBody::CreateSession { .. } => CommandResult::SessionCreated {
                    session_id: SessionId::new("s-new"),
                },
                CommandBody::ListDirectory { path } => listing(path),
                _ => CommandResult::Applied,
            })
        })
    }));
    let mut fleet = machines(SessionStatus::Idle);
    fleet[0]
        .projects
        .push(crate::lists::tests::project("p-api", "api"));
    window.show_machines(&fleet);
    (window, sent)
}

#[gtk::test]
fn a_draft_starts_its_session_with_the_picked_mode_then_sends_the_first_message() {
    let (window, sent) = drafting();
    window.open_draft(crate::draft::Draft {
        host_id: HostId::new("h1"),
        project_id: Some(herder_protocol::ProjectId::new("p-api")),
    });
    assert!(window.shows_draft());
    let page = window.draft_page();
    let texts = page.texts();
    for wanted in [
        "What should we build in",
        "box/api",
        "Full access",
        "box",
        // The Claude account with the most room left.
        "Claude (personal)",
        "New worktree",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    // Claude's alias for its newest Opus.
    assert!(texts.iter().any(|text| text == "opus"), "{texts:?}");
    page.pick("mode", "ask");
    page.pick("account", "codex-work");
    assert!(has(&page.texts(), "Codex default"), "{:?}", page.texts());
    page.start_with("Add a health endpoint");
    until("the prompt", || sent.borrow().len() == 2);
    let sent = sent.borrow();
    assert!(
        matches!(
            &sent[0],
            CommandBody::CreateSession {
                project_id: Some(project),
                chat: false,
                account_id: Some(account),
                model: None,
                permission_mode: Some(PermissionMode::Ask),
                ..
            } if project.as_str() == "p-api" && account.as_str() == "codex-work"
        ),
        "{:?}",
        sent[0]
    );
    assert!(matches!(
        &sent[1],
        CommandBody::SendPrompt { session_id, text, .. }
            if session_id.as_str() == "s-new" && text == "Add a health endpoint"
    ));
}

#[gtk::test]
fn a_chat_draft_asks_anything_and_a_machine_without_accounts_says_so() {
    let (window, sent) = drafting();
    let mut fleet = machines(SessionStatus::Idle);
    fleet[0].accounts.clear();
    window.show_machines(&fleet);
    window.open_draft(crate::draft::Draft {
        host_id: HostId::new("h1"),
        project_id: None,
    });
    let page = window.draft_page();
    assert!(has(&page.texts(), "Ask anything"));
    assert!(!has(&page.texts(), "New worktree"));
    page.start_with("hello");
    assert!(
        has(&page.texts(), "box has no accounts yet."),
        "{:?}",
        page.texts()
    );
    assert!(sent.borrow().is_empty());
}

#[gtk::test]
fn a_draft_opened_before_its_machines_accounts_come_starts_on_them() {
    let (window, sent) = drafting();
    let mut fleet = machines(SessionStatus::Idle);
    let accounts = std::mem::take(&mut fleet[0].accounts);
    window.show_machines(&fleet);
    window.open_draft(crate::draft::Draft {
        host_id: HostId::new("h1"),
        project_id: None,
    });
    // The hub's logins come once the machine has fetched them.
    fleet[0].accounts = accounts;
    window.show_machines(&fleet);
    let page = window.draft_page();
    let texts = page.texts();
    assert!(texts.iter().any(|text| text == "opus"), "{texts:?}");
    page.start_with("hello");
    until("the session", || !sent.borrow().is_empty());
    assert!(matches!(
        &sent.borrow()[0],
        CommandBody::CreateSession {
            provider: Some(herder_protocol::Provider::Claude),
            ..
        }
    ));
}

/// [`drafting`]'s fleet with a hub, `hub`, over `box`, that the person `p1` is on.
fn with_hub(fleet: &mut Vec<herder_client_core::Machine>) {
    let mut hub = crate::lists::tests::machine("hub", "hub", Vec::new());
    hub.hosts = vec![herder_protocol::FleetHost {
        addresses: Vec::new(),
        fingerprint: None,
        host_id: HostId::new("h1"),
        host_name: "box".into(),
        online: true,
        last_seen: herder_protocol::Timestamp::UNIX_EPOCH,
        usage: None,
        relay: false,
        stats: None,
    }];
    hub.person_id = Some(herder_protocol::PersonId::new("p1"));
    fleet.push(hub);
}

fn placement(state: herder_protocol::PlacementState) -> herder_protocol::Placement {
    herder_protocol::Placement {
        placement_id: herder_protocol::PlacementId::new("pl1"),
        person_id: herder_protocol::PersonId::new("p1"),
        project_id: herder_protocol::ProjectId::new("p-api"),
        provider: herder_protocol::Provider::Claude,
        needs: Vec::new(),
        requested_at: herder_protocol::Timestamp::UNIX_EPOCH,
        state,
    }
}

#[gtk::test]
fn a_draft_on_the_best_machine_waits_with_why_cancels_and_opens_once_placed() {
    use herder_protocol::{PlacementState, WaitReason};
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&sent);
    window.set_sender(Rc::new(move |host, command| {
        // The hub's personal agent is asked for on its own; this test follows the placement.
        if !matches!(
            command,
            CommandBody::GetPersonalAgent | CommandBody::ListLedger
        ) {
            log.borrow_mut().push((host, command.clone()));
        }
        Box::pin(async move {
            Ok(match command {
                CommandBody::PlaceSession { .. } => CommandResult::Placement {
                    placement: placement(PlacementState::Waiting {
                        reason: WaitReason::NotCloned,
                        message: "no online machine has api cloned".into(),
                    }),
                },
                _ => CommandResult::Applied,
            })
        })
    }));
    let mut fleet = machines(SessionStatus::Idle);
    fleet[0]
        .projects
        .push(crate::lists::tests::project("p-api", "api"));
    with_hub(&mut fleet);
    window.show_machines(&fleet);
    window.open_draft(crate::draft::Draft {
        host_id: HostId::new("h1"),
        project_id: Some(herder_protocol::ProjectId::new("p-api")),
    });
    let page = window.draft_page();
    page.pick_best();
    for wanted in ["Best machine", "Any Claude account"] {
        assert!(has(&page.texts(), wanted), "{wanted} in {:?}", page.texts());
    }
    page.start_with("Add a health endpoint");
    until("the request", || !sent.borrow().is_empty());
    assert!(
        matches!(
            &sent.borrow()[0],
            (host, CommandBody::PlaceSession { spec })
                if host.as_str() == "hub"
                    && spec.project_id.as_str() == "p-api"
                    && spec.provider == herder_protocol::Provider::Claude
                    && spec.prompt.as_deref() == Some("Add a health endpoint")
        ),
        "{:?}",
        sent.borrow()[0]
    );
    until("why it waits", || {
        has(&page.texts(), "Waiting: no online machine has api cloned")
    });

    // Cancelled, the prompt comes back to send again.
    page.cancel();
    until("the cancel", || sent.borrow().len() == 2);
    assert!(matches!(
        &sent.borrow()[1],
        (_, CommandBody::CancelPlacement { placement_id }) if placement_id.as_str() == "pl1"
    ));
    until("the prompt back", || {
        has(&page.texts(), "What should we build in")
    });

    // Asked again, the hub's placements carry it to the session, which opens.
    page.start_with("Add a health endpoint");
    until("why it waits", || has(&page.texts(), "Waiting:"));
    fleet[1].placements = vec![placement(PlacementState::Starting {
        host_id: HostId::new("h1"),
    })];
    window.show_machines(&fleet);
    assert!(
        has(&page.texts(), "Starting a session on box…"),
        "{:?}",
        page.texts()
    );
    fleet[1].placements = vec![placement(PlacementState::Placed {
        host_id: HostId::new("h1"),
        session_id: SessionId::new("s-api"),
    })];
    window.show_machines(&fleet);
    assert!(!window.shows_draft());
    assert_eq!(
        window.session_view().key().map(|k| k.session_id),
        Some(SessionId::new("s-api"))
    );
}

#[gtk::test]
fn a_projects_draft_is_on_the_best_machine_while_a_hub_is_connected() {
    adw::init().expect("libadwaita initializes");
    let (window, sent) = drafting();
    let mut fleet = machines(SessionStatus::Idle);
    fleet[0]
        .projects
        .push(crate::lists::tests::project("p-api", "api"));
    with_hub(&mut fleet);
    window.show_machines(&fleet);
    let draft = crate::draft::Draft {
        host_id: HostId::new("h1"),
        project_id: Some(herder_protocol::ProjectId::new("p-api")),
    };
    window.open_draft(draft.clone());
    let page = window.draft_page();
    // Nothing picked: the hub places it, so only the prompt is typed.
    for wanted in ["Best machine", "Any Claude account"] {
        assert!(has(&page.texts(), wanted), "{wanted} in {:?}", page.texts());
    }
    page.start_with("Add a health endpoint");
    let asked = |sent: &[CommandBody], placed: bool| {
        sent.iter().any(|command| match command {
            CommandBody::PlaceSession { .. } => placed,
            CommandBody::CreateSession { .. } => !placed,
            _ => false,
        })
    };
    until("the request", || asked(&sent.borrow(), true));
    assert!(!asked(&sent.borrow(), false), "{:?}", sent.borrow());

    // Picking a machine stays possible, and starts it there.
    sent.borrow_mut().clear();
    window.open_draft(draft);
    let page = window.draft_page();
    page.pick("machine", "h1");
    assert!(!has(&page.texts(), "Best machine"), "{:?}", page.texts());
    page.start_with("Add a health endpoint");
    until("the session", || asked(&sent.borrow(), false));
    assert!(!asked(&sent.borrow(), true), "{:?}", sent.borrow());

    // A chat has no Best machine: placement needs a project.
    sent.borrow_mut().clear();
    window.open_draft(crate::draft::Draft {
        host_id: HostId::new("h1"),
        project_id: None,
    });
    let page = window.draft_page();
    assert!(!has(&page.texts(), "Best machine"), "{:?}", page.texts());
}

#[gtk::test]
fn a_request_still_waiting_shows_again_when_its_draft_opens() {
    adw::init().expect("libadwaita initializes");
    let (window, _) = drafting();
    let mut fleet = machines(SessionStatus::Idle);
    fleet[0]
        .projects
        .push(crate::lists::tests::project("p-api", "api"));
    with_hub(&mut fleet);
    fleet[1].placements = vec![placement(herder_protocol::PlacementState::Waiting {
        reason: herder_protocol::WaitReason::NoRoom,
        message: "every Claude account is at its limit".into(),
    })];
    window.show_machines(&fleet);
    window.open_draft(crate::draft::Draft {
        host_id: HostId::new("h1"),
        project_id: Some(herder_protocol::ProjectId::new("p-api")),
    });
    let texts = window.draft_page().texts();
    assert!(
        has(&texts, "Waiting: every Claude account is at its limit"),
        "{texts:?}"
    );
    assert!(has(&texts, "Best machine"), "{texts:?}");
}

/// A folder of `/home/dev` as its machine lists it: a file, a folder and a repository.
fn listing(path: String) -> CommandResult {
    CommandResult::Directory {
        path: if path == "~" {
            "/home/dev".to_owned()
        } else {
            path
        },
        entries: ["notes.txt", "Archive", "api"]
            .into_iter()
            .map(|name| herder_protocol::DirectoryEntry {
                name: name.to_owned(),
                is_dir: name != "notes.txt",
                is_repo: name == "api",
            })
            .collect(),
    }
}

#[gtk::test]
fn the_folder_browser_lists_repositories_first_opens_folders_and_picks_repositories() {
    adw::init().expect("libadwaita initializes");
    let sent = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&sent);
    let sender: crate::session_view::Sender = Rc::new(move |_, command| {
        log.borrow_mut().push(command.clone());
        Box::pin(async move {
            Ok(match command {
                CommandBody::ListDirectory { path } => listing(path),
                _ => CommandResult::Applied,
            })
        })
    });
    let entry = gtk::Entry::new();
    let browser = crate::folders::FolderBrowser::new(sender, HostId::new("h1"), &entry);
    until("the home folder", || entry.text() == "/home/dev");
    assert_eq!(browser.names(), ["api (repository)", "Archive"]);
    browser.activate("api");
    assert_eq!(entry.text(), "/home/dev/api");
    browser.activate("Archive");
    until("the archive", || entry.text() == "/home/dev/Archive");
    // Typing the start of a name shows the folders it starts.
    entry.set_text("/home/dev/Archive/ap");
    assert_eq!(browser.names(), ["api (repository)"]);
    let listed: Vec<String> = sent
        .borrow()
        .iter()
        .filter_map(|c| match c {
            CommandBody::ListDirectory { path } => Some(path.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(listed, ["~", "/home/dev/Archive"]);
}

#[gtk::test]
fn passage_comments_reach_the_session_composer() {
    fn comment_label(widget: &gtk::Widget) -> Option<gtk::Label> {
        if let Some(label) = widget.downcast_ref::<gtk::Label>()
            && label.extra_menu().is_some()
        {
            return Some(label.clone());
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            if let Some(label) = comment_label(&current) {
                return Some(label);
            }
            child = current.next_sibling();
        }
        None
    }
    let (window, sent) = open("chat");
    crate::theme::load();
    window.present();
    window.set_size(1100, 800);
    settle(Duration::from_millis(250));
    let view = window.session_view();
    view.type_prompt("Please revise.");
    let buffer = view.prompt_buffer();
    buffer.set_enable_undo(true);
    buffer.place_cursor(&buffer.iter_at_offset(6));
    let assistant = view
        .transcript_widget("assistant")
        .expect("assistant reply");
    let label = comment_label(&assistant).expect("commentable text");
    label.select_region(0, 7);
    let quote: String = label.text().chars().take(7).collect();
    crate::passage_comment::open_selection_menu(&label);
    label
        .activate_action("passage.comment", None)
        .expect("comment action");
    settle(Duration::from_millis(250));
    let dialog = window
        .root()
        .visible_dialog()
        .and_downcast::<adw::AlertDialog>()
        .expect("editor");
    let entry = dialog
        .extra_child()
        .and_downcast::<gtk::Entry>()
        .expect("field");
    entry.set_text("Please explain this passage.");
    dialog.emit_by_name::<()>("response", &[&"add"]);
    dialog.close();
    settle(Duration::from_millis(250));
    assert_eq!(
        view.prompt(),
        format!("> {quote}\n\nPlease explain this passage.\n\nPlease revise.")
    );
    assert_eq!(
        buffer.cursor_position(),
        6 + format!("> {quote}\n\nPlease explain this passage.\n\n")
            .chars()
            .count() as i32
    );
    assert!(buffer.can_undo());
    buffer.undo();
    assert_eq!(view.prompt(), "Please revise.");
    buffer.redo();
    assert_eq!(
        view.prompt(),
        format!("> {quote}\n\nPlease explain this passage.\n\nPlease revise.")
    );
    if let Ok(dir) = std::env::var("HERDER_SCREENSHOT_DIR") {
        crate::screenshots::capture(
            &window.root(),
            &std::path::Path::new(&dir).join("passage-comments-linux.png"),
        );
    }
    let a_draft = view.prompt();
    let a_cursor = buffer.cursor_position();
    let other = SessionKey {
        host_id: api().host_id,
        session_id: SessionId::new("s-docs"),
    };
    window.open(&other);
    assert_eq!(view.key(), Some(other.clone()));
    assert_eq!(view.prompt(), "");
    assert!(!buffer.can_undo());
    view.append_prompt("Only for B");
    view.press_in_prompt(gdk::Key::Return);
    assert!(sent.borrow().iter().any(|command| matches!(command,
        CommandBody::SendPrompt { session_id, text, .. } if session_id == &other.session_id && text == "Only for B"
    )));
    window.open(&api());
    assert_eq!(view.prompt(), a_draft);
    assert_eq!(buffer.cursor_position(), a_cursor);
    window.root().close();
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
/// on both machines, and a teammate.
pub fn hub_people(host_id: &HostId) -> CommandResult {
    let device = |id: &str, client: &str| serde_json::json!({ "device_id": format!("{id}-{host_id}"), "client": client, "paired_at": "2026-11-01T00:00:00Z", "online": true });
    CommandResult::People {
        people: serde_json::from_value(serde_json::json!([
            { "person_id": "me", "name": "Robin", "role": "owner",
              "passkeys": [{ "credential_id": "cHJvYmU", "public_key": "k",
                             "aaguid": "bada5566-a7aa-401f-bd96-45619a55120d",
                             "added_at": "2026-11-01T00:00:00Z" }],
              "devices": [device("gtk", "herder-gtk/0.27.4"), device("ios", "herder-ios/0.27.4")] },
            { "person_id": "sam", "name": "Sam", "role": "member", "passkeys": [],
              "devices": [device("sam-mac", "herder-macos/0.27.4")] },
        ]))
        .expect("people"),
    }
}

#[gtk::test]
fn people_lists_you_first_then_teammates_with_their_roles_and_devices() {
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
    window.hub_section_for_test(crate::hub::Section::People);
    until("the people", || {
        settle(Duration::from_millis(10));
        has(&window.hub_texts(), "Sam")
    });
    let texts = window.hub_texts();
    let at = |wanted: &str| {
        texts
            .iter()
            .position(|t| t == wanted)
            .unwrap_or_else(|| panic!("{wanted} in {texts:?}"))
    };
    let order = [
        at(&crate::providers::counted("People", 2)),
        at(crate::people::LEGEND),
        at("Robin"),
        at("You · Owner"),
        at("Sam"),
        at("1 device"),
        at("Invite a teammate…"),
    ];
    assert!(order.is_sorted(), "{texts:?}");
    // Invite says it is made with the passkey, on a Mac or iPhone.
    window
        .hub_row_for_test("Invite a teammate…")
        .expect("Invite")
        .emit_activate();
    settle(Duration::from_millis(20));
    let dialog = window.root().visible_dialog().expect("Invite's sheet");
    assert_eq!(dialog.title(), "Invite a teammate");
    dialog.force_close();
    settle(Duration::from_millis(20));
    // A teammate's sheet: their role on each machine, their devices, each signed out.
    window.hub_row_for_test("Sam").expect("Sam").emit_activate();
    settle(Duration::from_millis(20));
    let sheet = window.root().visible_dialog().expect("Sam's sheet");
    assert_eq!(sheet.title(), "Sam");
    let mut labels = Vec::new();
    crate::window::collect_labels_for_test(sheet.upcast_ref(), &mut labels);
    for wanted in [
        "Member on all your machines · 1 device",
        crate::people::PASSKEY,
        "Same person?",
        "Mac",
        "On 3 machines",
    ] {
        assert!(labels.iter().any(|l| l == wanted), "{wanted} in {labels:?}");
    }
    // What takes a passkey stays in sight, and can't be used here.
    let mut combos: Vec<adw::ComboRow> = Vec::new();
    crate::window::find_all_for_test(sheet.upcast_ref(), &mut combos);
    assert!(!combos.is_empty() && combos.iter().all(|c| !c.is_sensitive()));
    let mut found: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(sheet.upcast_ref(), &mut found);
    for label in ["Remove…", "This is me…"] {
        let button = found
            .iter()
            .find(|b| b.label().as_deref() == Some(label))
            .unwrap_or_else(|| panic!("{label}"));
        assert!(!button.is_sensitive(), "{label}");
    }
    let asked = |sent: &[(HostId, CommandBody)]| {
        sent.iter()
            .filter(|(_, c)| *c == CommandBody::ListPeople)
            .count()
    };
    let before = asked(&sent.borrow());
    found
        .into_iter()
        .find(|b| b.label().as_deref() == Some("Sign out of 3 machines…"))
        .expect("Sign out")
        .emit_clicked();
    let confirm = window
        .root()
        .visible_dialog()
        .and_downcast::<adw::AlertDialog>()
        .expect("the confirmation");
    confirm.emit_by_name::<()>("response", &[&crate::destructive::CONFIRM]);
    confirm.force_close();
    settle(Duration::from_millis(20));
    let revoked: Vec<String> = sent
        .borrow()
        .iter()
        .filter_map(|(host, command)| match command {
            CommandBody::RevokeDevice {
                device_id,
                assertion: None,
            } => Some(format!("{device_id} on {host}")),
            _ => None,
        })
        .collect();
    assert_eq!(revoked.len(), 3, "{revoked:?}");
    assert!(
        revoked.iter().all(|r| r.starts_with("sam-mac-")),
        "{revoked:?}"
    );
    // The sheet closes, and each machine is asked who is on it again.
    assert!(window.root().visible_dialog().is_none());
    assert_eq!(asked(&sent.borrow()) - before, 3);
}

/// What the machines of [`hub_fleet`] answer: their people; the hub's secrets, a set granted
/// to trash-can-01 and an empty one, and their latest fetch.
pub fn hub_answers(host_id: &HostId, command: &CommandBody) -> Result<CommandResult, String> {
    Ok(match command {
        CommandBody::ListPeople => hub_people(host_id),
        CommandBody::RevokeDevice { .. } => CommandResult::Applied,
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
        other => remote_answers(other)?,
    })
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
    // Pages come and go at once: without a frame clock a popped page stays mid-animation,
    // and opening the next machine page would clash with its tag.
    // Tests may share the process: animations come back on when this one ends.
    struct Still(Option<gtk::Settings>);
    impl Drop for Still {
        fn drop(&mut self) {
            if let Some(settings) = &self.0 {
                settings.set_gtk_enable_animations(true);
            }
        }
    }
    let still = Still(gtk::Settings::default());
    if let Some(settings) = &still.0 {
        settings.set_gtk_enable_animations(false);
    }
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
    until("the updates", || {
        settle(Duration::from_millis(10));
        has(&window.hub_texts(), "Updates")
    });
    let in_order = |order: &[&str]| {
        let texts = window.hub_texts();
        let at = |wanted: &str| {
            texts
                .iter()
                .position(|text| text == wanted)
                .unwrap_or_else(|| panic!("{wanted} in {texts:?}"))
        };
        let places: Vec<usize> = order.iter().map(|wanted| at(wanted)).collect();
        assert!(places.is_sorted(), "{order:?} in order in {texts:?}");
    };
    // Overview: what needs you first, then the hub, what Hub holds, remote access and the
    // updates.
    assert!(
        has(&window.hub_texts(), "1 needs you"),
        "the header's count in {:?}",
        window.hub_texts()
    );
    in_order(&[
        "Needs you",
        "Claude · ops is signed out on trash-can-01",
        "Sessions there can’t use it until it signs in again.",
        "Sign in…",
        "This hub",
        "herder-hub-0",
        "In this hub",
        "Devices",
        "Machines",
        "Providers",
        "Remote access",
        "Updates",
        "herder 0.21.0 is out",
        "trash-can-01 runs 0.20.0.",
        "Claude and Codex have updates",
        "On trash-can-01.",
        "Update all",
    ]);
    // Machines, Devices and Providers each have a section; Overview's rows open them.
    let open_section = |title: &str| {
        window
            .hub_rows()
            .into_iter()
            .find(|row| row.title() == title)
            .unwrap_or_else(|| panic!("Overview's {title} row"))
            .emit_activate();
        settle(Duration::from_millis(20));
    };
    open_section("Machines");
    in_order(&[
        "Hub and machines",
        "herder-hub-0",
        "Other machines",
        "draugelis",
    ]);
    assert!(!has(&window.hub_texts(), "Updates"));
    window.hub_section_for_test(crate::hub::Section::Overview);
    settle(Duration::from_millis(20));
    open_section("Devices");
    in_order(&[
        "Your devices",
        "Linux",
        "On 3 machines",
        "This device",
        "iPhone",
        "Add a device…",
    ]);
    // The switcher's own buttons switch too, and follow Overview's rows.
    let mut toggles: Vec<gtk::ToggleButton> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut toggles);
    let toggle = |label: &str| {
        toggles
            .iter()
            .find(|toggle| toggle.label().as_deref() == Some(label) && toggle.is_mapped())
            .unwrap_or_else(|| panic!("the switcher's {label}"))
            .clone()
    };
    assert!(toggle("Devices").is_active());
    toggle("Overview").set_active(true);
    settle(Duration::from_millis(20));
    open_section("Providers");
    assert!(toggle("Providers").is_active() && !toggle("Overview").is_active());
    // Providers: what is signed out under Needs you, then each provider's logins.
    let counted = crate::providers::counted;
    in_order(&[
        "Needs you",
        "Claude · ops is signed out on trash-can-01",
        "Sign in again",
        &counted("Claude", 1),
        "ops",
        "Machine login · trash-can-01",
        "Signed out",
    ]);
    toggle("Overview").set_active(true);
    settle(Duration::from_millis(20));

    // Update updates herder when the machine is idle; Update all each CLI that can be.
    buttons(&window, "Update")[0].emit_clicked();
    buttons(&window, "Update all")[0].emit_clicked();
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
    // Sign in… opens Providers, whose Sign in again runs the provider's login on the machine.
    buttons(&window, "Sign in…")[0].emit_clicked();
    settle(Duration::from_millis(50));
    assert!(toggle("Providers").is_active());
    buttons(&window, "Sign in again")[0].emit_clicked();
    settle(Duration::from_millis(50));
    assert_eq!(
        ops.borrow().last().map(String::as_str),
        Some("log in claude-ops on trash-can-01")
    );
    // A login's row opens its page: its limits and the machines it is on, each with its state.
    window
        .hub_row_for_test("ops")
        .expect("the login's row")
        .emit_activate();
    settle(Duration::from_millis(50));
    in_order(&[
        "ops",
        "Claude · on 1 machine · primary",
        "Limits",
        "No limits reported yet",
        &counted("Machines", 1),
        "trash-can-01",
        "Rotation",
        "Remove account",
    ]);
    assert!(
        window
            .hub_texts()
            .iter()
            .any(|t| t.starts_with("Signed out · ")),
        "{:?}",
        window.hub_texts()
    );
    // Rotation makes it fallback-only, keeping its label and login dir.
    let rotation: adw::ComboRow = all_in::<adw::ComboRow>(&window)
        .into_iter()
        .find(|row| row.title() == "Rotation" && row.is_mapped())
        .expect("Rotation");
    rotation.set_selected(1);
    settle(Duration::from_millis(20));
    assert!(sent.borrow().iter().any(|(host, command)| {
        *host == HostId::new("trash-can-01")
            && *command
                == CommandBody::SetAccountSettings {
                    account_id: herder_protocol::AccountId::new("claude-ops"),
                    label: "ops".to_owned(),
                    config_dir: None,
                    fallback: Some(true),
                    endpoint: None,
                    key: None,
                    key_secret: None,
                }
    }));
    // Remove… asks, then removes it from its machine.
    buttons(&window, "Remove…")[0].emit_clicked();
    let dialog = window
        .root()
        .visible_dialog()
        .and_downcast::<adw::AlertDialog>()
        .expect("the confirmation");
    dialog.emit_by_name::<()>("response", &[&crate::destructive::CONFIRM]);
    dialog.force_close();
    settle(Duration::from_millis(20));
    assert!(sent.borrow().iter().any(|(host, command)| {
        *host == HostId::new("trash-can-01")
            && *command
                == CommandBody::RemoveAccount {
                    account_id: herder_protocol::AccountId::new("claude-ops"),
                }
    }));
    window.hub_pop_to_root_for_test();
    settle(Duration::from_millis(20));
    assert!(has(&window.hub_texts(), &counted("Claude", 1)));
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
        "Hosts",
        "trash-can-01",
        "Caught up",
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
fn a_refused_grant_puts_its_switch_back_each_time() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let refused = Rc::new(Cell::new(0));
    let count = Rc::clone(&refused);
    window.set_sender(Rc::new(move |host_id: HostId, command| {
        let answer = if matches!(command, CommandBody::GrantSecretSet { .. }) {
            count.set(count.get() + 1);
            Err("the hub never grants this set".to_owned())
        } else {
            hub_answers(&host_id, &command)
        };
        Box::pin(async move { answer })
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
    buttons(&window, "Secrets")[0].emit_clicked();
    until("the secrets", || {
        settle(Duration::from_millis(10));
        has(&window.hub_texts(), "STRIPE_KEY")
    });
    let switch = || {
        window
            .hub_rows()
            .into_iter()
            .find_map(|row| {
                row.downcast::<adw::SwitchRow>()
                    .ok()
                    .filter(|row| row.title() == "work-mbp")
            })
            .expect("work-mbp's switch")
    };
    for time in 1..=3 {
        switch().set_active(true);
        settle(Duration::from_millis(50));
        assert_eq!(refused.get(), time);
        assert!(has(&window.hub_texts(), "the hub never grants this set"));
        assert!(!switch().is_active(), "off after refusal {time}");
        assert!(switch().is_sensitive(), "works after refusal {time}");
    }
}

/// The link the fakes share: two machines of Robin's.
fn shared_link() -> herder_client_core::FleetLink {
    let machine = |name: &str, host: &str| herder_client_core::FleetMachine {
        hosts: vec![host.to_owned()],
        fingerprint: "ab".repeat(32),
        name: Some(name.to_owned()),
        host_id: None,
        pass: None,
    };
    herder_client_core::FleetLink {
        person: herder_client_core::FleetPerson {
            name: "Robin".to_owned(),
            passkeys: vec!["cHJvYmU".to_owned()],
        },
        machines: vec![
            machine("herder-hub-0", "10.0.4.17:7878"),
            machine("trash-can-01", "10.0.4.18:7878"),
        ],
    }
}

/// Texts name the web app as its address without the scheme and the last slash.
#[test]
fn the_web_apps_name_is_its_address_shown() {
    assert_eq!(format!("https://{}/", crate::WEB_APP), crate::WEB_APP_URL);
    assert!(!crate::WEB_APP.contains("://") && !crate::WEB_APP.ends_with('/'));
}

/// Hub's one Add, as the header holds it: a button, no menu.
fn hubs_add(window: &MainWindow) -> gtk::Button {
    let mut menus: Vec<gtk::MenuButton> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut menus);
    assert!(
        !menus.iter().any(
            |menu| menu.tooltip_text().as_deref() == Some("Add a device of yours or a machine")
        ),
        "Add is a menu no more"
    );
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut buttons);
    buttons
        .into_iter()
        .find(|button| {
            button.tooltip_text().as_deref() == Some("Add a phone, a browser or a computer")
        })
        .expect("Hub's Add")
}

/// The open Add to herder, and the title of the page it shows.
fn add_sheet(window: &MainWindow) -> (adw::Dialog, adw::NavigationView) {
    let mut dialogs: Vec<adw::Dialog> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut dialogs);
    let dialog = dialogs
        .into_iter()
        .rfind(|dialog| dialog.title() == crate::add_device::TITLE)
        .expect("Add to herder");
    let nav = dialog
        .child()
        .and_downcast::<adw::NavigationView>()
        .expect("its pages");
    (dialog, nav)
}

fn shown_title(nav: &adw::NavigationView) -> String {
    nav.visible_page()
        .map(|page| page.title().to_string())
        .unwrap_or_default()
}

fn hub_window() -> MainWindow {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    window.set_sender(Rc::new(move |host_id: HostId, command| {
        Box::pin(async move { hub_answers(&host_id, &command) })
    }));
    window.set_ops(Rc::new(FakeOps(Rc::default(), Rc::default())));
    window
}

#[gtk::test]
fn hubs_one_add_asks_what_is_added_and_shows_each_ones_step() {
    let window = hub_window();
    // Signed in as no person, this device has nothing to share with a phone or a browser.
    let mut strangers = hub_fleet();
    for machine in &mut strangers {
        machine.person_id = None;
    }
    window.show_machines(&strangers);
    window.pick_for_test(crate::lists::Section::Hub);
    window.root().present();
    settle(Duration::from_millis(50));
    hubs_add(&window).emit_clicked();
    settle(Duration::from_millis(100));
    let (dialog, nav) = add_sheet(&window);
    assert_eq!(shown_title(&nav), "Add to herder");
    let mut texts = Vec::new();
    crate::window::collect_labels_for_test(dialog.upcast_ref(), &mut texts);
    assert!(has(&texts, "What are you adding?"), "{texts:?}");
    let row = |title: &str| {
        let mut rows: Vec<adw::ActionRow> = Vec::new();
        crate::window::find_all_for_test(dialog.upcast_ref(), &mut rows);
        rows.into_iter()
            .find(|row| row.title() == title)
            .unwrap_or_else(|| panic!("a row {title}"))
    };
    assert!(!row("Your iPhone or iPad").is_sensitive());
    assert!(!row("A web browser").is_sensitive());
    assert_eq!(
        row("A web browser").subtitle().as_deref(),
        Some(format!("Use herder at {} on any computer", crate::WEB_APP).as_str())
    );
    assert!(row("A computer to run agents").is_sensitive());
    dialog.force_close();

    window.show_machines(&hub_fleet());
    hubs_add(&window).emit_clicked();
    settle(Duration::from_millis(100));
    let (dialog, nav) = add_sheet(&window);
    let rows = || {
        let mut rows: Vec<adw::ActionRow> = Vec::new();
        crate::window::find_all_for_test(dialog.upcast_ref(), &mut rows);
        rows
    };
    let pick = |title: &str| {
        rows()
            .into_iter()
            .find(|row| row.title() == title)
            .unwrap_or_else(|| panic!("a row {title}"))
            .emit_activate();
        settle(Duration::from_millis(50));
    };
    let shown = |nav: &adw::NavigationView| {
        let mut texts = Vec::new();
        let page = nav.visible_page().expect("a page");
        crate::window::collect_labels_for_test(page.upcast_ref(), &mut texts);
        texts
    };

    // The phone scans the link's code, with its one instruction; Copy link copies the link.
    pick("Your iPhone or iPad");
    assert_eq!(shown_title(&nav), "Add your iPhone or iPad");
    let texts = shown(&nav);
    assert!(has(&texts, crate::add_device::PHONE_STEP), "{texts:?}");
    // The link carries no pass, so how long it works is not made up.
    assert!(!has(&texts, "Works for"), "{texts:?}");
    let page = nav.visible_page().expect("the phone's step");
    let mut images: Vec<gtk::Image> = Vec::new();
    crate::window::find_all_for_test(page.upcast_ref(), &mut images);
    let code = images
        .iter()
        .find(|image| image.storage_type() == gtk::ImageType::Paintable)
        .expect("the QR code");
    let texture = crate::add_device::qr_texture(&shared_link().to_string()).expect("a code");
    assert_eq!(
        code.paintable().expect("drawn").intrinsic_width(),
        texture.width()
    );
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(page.upcast_ref(), &mut buttons);
    let copy = buttons
        .iter()
        .find(|button| button.label().as_deref() == Some("Copy link"))
        .expect("Copy link");
    copy.emit_clicked();
    assert_eq!(copy.label().as_deref(), Some("Copied"));
    let copied = glib::MainContext::default()
        .block_on(dialog.clipboard().read_text_future())
        .expect("the clipboard")
        .map(|text| text.to_string());
    assert_eq!(copied, Some(shared_link().to_string()));
    nav.pop();
    settle(Duration::from_millis(50));
    assert_eq!(shown_title(&nav), "Add to herder");

    // The browser signs in at the web app, which a Mac or iPhone approves; the line under it
    // names the computers whose browsers reach the hub.
    pick("A web browser");
    assert_eq!(shown_title(&nav), "Add a web browser");
    let texts = shown(&nav);
    assert!(has(&texts, &crate::add_device::browser_step()), "{texts:?}");
    assert!(
        has(
            &texts,
            "Browsers on trash-can-01 and work-mbp reach herder-hub-0: they run herder."
        ),
        "{texts:?}"
    );
    let page = nav.visible_page().expect("the browser's step");
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(page.upcast_ref(), &mut buttons);
    buttons
        .iter()
        .find(|button| button.label().as_deref() == Some("No herder on that computer?"))
        .expect("No herder on that computer?")
        .emit_clicked();
    settle(Duration::from_millis(50));
    assert_eq!(shown_title(&nav), "No herder on that computer");
    let texts = shown(&nav);
    assert!(
        has(
            &texts,
            "herder-hub-0 is on your home network only, so a browser reaches it only through herder on its own computer."
        ),
        "{texts:?}"
    );
    // The hub has no public wss:// address, so no sign-in link is offered.
    let page = nav.visible_page().expect("no herder");
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(page.upcast_ref(), &mut buttons);
    assert!(
        !buttons
            .iter()
            .any(|button| button.label().as_deref() == Some("Copy link"))
    );
    nav.pop_to_tag("choices");
    settle(Duration::from_millis(50));

    // A computer runs the install, and is told first whether it will reach the hub: by the
    // hub's remote access, as it answered.
    pick("A computer to run agents");
    assert_eq!(shown_title(&nav), "Add a computer to run agents");
    let texts = shown(&nav);
    assert!(has(&texts, crate::add_device::INSTALL), "{texts:?}");
    assert!(has(&texts, crate::add_device::OWN_STEP), "{texts:?}");
    assert!(
        has(
            &texts,
            "herder-hub-0 has Remote access on, so a computer on any network reaches it."
        ),
        "{texts:?}"
    );
    dialog.force_close();
}

#[gtk::test]
fn add_on_machines_opens_on_a_computer_and_paste_opens_add_machine() {
    let window = hub_window();
    window.show_machines(&hub_fleet());
    window.pick_for_test(crate::lists::Section::Hub);
    window.hub_section_for_test(crate::hub::Section::Machines);
    window.root().present();
    settle(Duration::from_millis(50));
    hubs_add(&window).emit_clicked();
    settle(Duration::from_millis(100));
    let (dialog, nav) = add_sheet(&window);
    assert_eq!(shown_title(&nav), "Add a computer to run agents");
    // Back goes to the choices.
    nav.pop();
    settle(Duration::from_millis(50));
    assert_eq!(shown_title(&nav), "Add to herder");
    let mut rows: Vec<adw::ActionRow> = Vec::new();
    crate::window::find_all_for_test(dialog.upcast_ref(), &mut rows);
    rows.into_iter()
        .find(|row| row.title() == "A computer to run agents")
        .expect("a computer")
        .emit_activate();
    settle(Duration::from_millis(50));
    let page = nav.visible_page().expect("the computer's step");
    let mut expanders: Vec<gtk::Expander> = Vec::new();
    crate::window::find_all_for_test(page.upcast_ref(), &mut expanders);
    expanders
        .iter()
        .find(|expander| expander.label().as_deref() == Some("Other ways"))
        .expect("Other ways")
        .set_expanded(true);
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(page.upcast_ref(), &mut buttons);
    buttons
        .iter()
        .find(|button| button.label().as_deref() == Some("Paste a link…"))
        .expect("Paste a link…")
        .emit_clicked();
    settle(Duration::from_millis(100));
    let mut dialogs: Vec<adw::AlertDialog> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut dialogs);
    assert!(
        dialogs
            .iter()
            .any(|dialog| dialog.heading().as_deref() == Some("Sign in")),
        "Paste a link opens Sign in"
    );
}

#[test]
fn add_names_the_computers_whose_browsers_reach_the_hub_and_whether_it_is_public() {
    use crate::add_device::Fleet;
    let mut fleet = hub_fleet();
    let here = HostId::new("work-mbp");
    let said = Fleet::new(&fleet, None, Some(&here));
    assert_eq!(said.hub.as_deref(), Some("herder-hub-0"));
    // draugelis syncs to no hub, so a browser there doesn't reach this one.
    assert_eq!(said.runs_herder, ["this computer", "trash-can-01"]);
    // herder here, syncing to no hub, isn't named either.
    let elsewhere = HostId::new("draugelis");
    assert_eq!(
        Fleet::new(&fleet, None, Some(&elsewhere)).runs_herder,
        ["trash-can-01", "work-mbp"]
    );
    assert_eq!(
        said.reach_line(),
        "Browsers on this computer and trash-can-01 reach herder-hub-0: they run herder. On \
         any other computer, install herder first."
    );
    assert!(!said.remote && !said.browser);
    assert_eq!(
        said.computer_note(),
        Some((
            "herder-hub-0 is on your home network only. Put that computer on the same network, \
             or turn on Remote access for herder-hub-0."
                .to_owned(),
            true
        ))
    );
    // The hub's relay reaches it from any network, but a browser only at a public wss://.
    let relay = |state: &str| -> herder_protocol::RemoteAccess {
        serde_json::from_value(serde_json::json!({
            "relay": { "url": "https://relay.example.workers.dev", "state": state },
        }))
        .expect("remote access")
    };
    // A relay still being set up reaches nothing yet.
    assert!(!Fleet::new(&fleet, Some(&relay("setting_up")), None).remote);
    let said = Fleet::new(&fleet, Some(&relay("up")), None);
    assert!(said.remote && !said.browser);
    assert_eq!(said.computer_note().map(|(_, warns)| warns), Some(false));
    fleet[0].addresses = vec!["wss://hub.example.com".to_owned()];
    let said = Fleet::new(&fleet, None, None);
    assert!(said.remote && said.browser);
    assert_eq!(
        said.no_herder(),
        [
            "Open this link in the browser on that computer. It signs in with your passkey; \
          nothing to paste."
        ]
    );
    // One computer runs it.
    let said = Fleet {
        hub: Some("home-hub".to_owned()),
        runs_herder: vec!["this computer".to_owned()],
        ..Fleet::default()
    };
    assert_eq!(
        said.reach_line(),
        "Browsers on this computer reach home-hub: it runs herder. On any other computer, \
         install herder first."
    );
}

#[test]
fn a_sign_in_link_carries_the_fleet_link_in_its_fragment() {
    let link = shared_link();
    let join = crate::add_device::join_link(&link);
    let (page, fleet) = join.split_once("#join=").expect("a fragment");
    assert_eq!(page, crate::WEB_APP_URL);
    assert!(!fleet.contains(['?', '&', '=', ':', '/']), "{fleet}");
    assert_eq!(
        glib::Uri::unescape_string(fleet, None).as_deref(),
        Some(link.to_string().as_str())
    );
}

#[test]
fn a_shared_link_says_how_long_it_works_only_when_its_pass_does() {
    let now = herder_protocol::Timestamp::from_second(1_800_000_000).expect("a time");
    let mut link = shared_link();
    assert_eq!(crate::add_device::lasts(&link, now), None);
    link.machines[0].pass = Some(herder_protocol::SignInPass::default());
    assert_eq!(crate::add_device::lasts(&link, now), None);
    let at = |second| herder_protocol::Timestamp::from_second(second).expect("a time");
    let relay = |second| herder_protocol::SignInPass {
        wireguard: None,
        relay: Some(herder_protocol::RelayGrant {
            url: "https://relay.example.com".to_owned(),
            token: "t".to_owned(),
            expires_at: at(second),
        }),
    };
    link.machines[0].pass = Some(relay(1_800_000_000 + 1800));
    link.machines[1].pass = Some(relay(1_800_000_000 + 899));
    assert_eq!(
        crate::add_device::lasts(&link, now).as_deref(),
        Some("Works for the next 15 minutes.")
    );
}

/// A hub's web artifacts as a fake hub answers for them: `settings` until set, managed by its
/// config file when `deployment`, a check that finds the storage's keys refused, and two
/// published artifacts.
pub(crate) fn web_artifacts_sender(
    sent: Rc<RefCell<Vec<(HostId, CommandBody)>>>,
    settings: herder_protocol::WebArtifactSettings,
    deployment: bool,
) -> crate::session_view::Sender {
    let settings = Rc::new(RefCell::new(settings));
    Rc::new(move |host_id: HostId, command: CommandBody| {
        sent.borrow_mut().push((host_id, command.clone()));
        let settings = Rc::clone(&settings);
        Box::pin(async move {
            if let CommandBody::SetWebArtifacts { settings: set } = &command {
                *settings.borrow_mut() = (**set).clone();
            }
            let web = || CommandResult::WebArtifacts {
                web_artifacts: Box::new(herder_protocol::WebArtifacts {
                    settings: settings.borrow().clone(),
                    deployment,
                    storage_keys: false,
                }),
            };
            Ok(match command {
                CommandBody::GetWebArtifacts | CommandBody::SetWebArtifacts { .. } => web(),
                CommandBody::CheckWebArtifacts { .. } => CommandResult::WebArtifactsCheck {
                    check: serde_json::from_value(serde_json::json!({
                        "https": { "ok": true,
                                   "message": "https://artifacts.example.com reaches this hub over HTTPS" },
                        "storage": { "ok": false,
                                     "message": "storage refused the hub's keys: they need to read, write and delete" },
                    }))
                    .expect("a check"),
                },
                CommandBody::ListPublishedArtifacts => CommandResult::PublishedArtifacts {
                    artifacts: vec![
                        serde_json::from_value(serde_json::json!({
                            "artifact_id": "art-plan", "title": "Quarterly plan",
                            "url": "https://artifacts.example.com/a/art-plan",
                            "latest_version_id": "ver-3", "versions": 3,
                            "updated_at": "2026-10-29T10:00:00Z",
                        }))
                        .expect("an artifact"),
                        serde_json::from_value(serde_json::json!({
                            "artifact_id": "art-latency", "title": "Latency by region",
                            "url": "https://artifacts.example.com/a/art-latency",
                            "latest_version_id": "ver-1", "versions": 1,
                            "updated_at": "2026-10-27T10:00:00Z",
                        }))
                        .expect("an artifact"),
                    ],
                },
                CommandBody::ListBots => CommandResult::Bots { bots: Vec::new() },
                _ => CommandResult::Applied,
            })
        })
    })
}

#[gtk::test]
fn integrations_lists_web_artifacts_and_sets_them_up() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent = Rc::new(RefCell::new(Vec::new()));
    window.set_sender(web_artifacts_sender(
        Rc::clone(&sent),
        herder_protocol::WebArtifactSettings {
            enabled: false,
            listen: None,
            public_url: None,
            retention_days: None,
            storage: herder_protocol::WebArtifactStorage::Disk,
        },
        false,
    ));
    // home-hub is the user's; office-hub, where they are a member, is not listed.
    window.show_machines(&two_hubs());
    window.pick_for_test(crate::lists::Section::Integrations);
    window.root().present();
    // Off on the one hub of the user's: Set up opens its settings.
    let set_up = || {
        let row = window.integrations_row("Web artifacts")?;
        let mut buttons: Vec<gtk::Button> = Vec::new();
        crate::window::find_all_for_test(row.upcast_ref(), &mut buttons);
        buttons
            .into_iter()
            .find(|b| b.label().as_deref() == Some("Set up"))
    };
    until("the web artifacts row's Set up", || set_up().is_some());
    set_up().expect("Set up").emit_clicked();
    until("the published artifact", || {
        has(&window.integrations_texts(), "Quarterly plan")
    });
    let texts = window.integrations_texts();
    for wanted in ["Links", "Storage", "Published", "3 versions · updated"] {
        assert!(
            texts.iter().any(|text| text.starts_with(wanted)),
            "{wanted} in {texts:?}"
        );
    }
    let page = window
        .integrations_page_for_test()
        .expect("the web artifacts page");
    entry(&page, "Public URL").set_text("https://artifacts.example.com");
    let mut switches: Vec<adw::SwitchRow> = Vec::new();
    crate::window::find_all_for_test(page.upcast_ref(), &mut switches);
    switches
        .iter()
        .find(|row| row.title() == "Artifact links")
        .expect("the links switch")
        .set_active(true);
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(page.upcast_ref(), &mut buttons);
    let apply = buttons
        .iter()
        .find(|b| b.label().as_deref() == Some("Apply"))
        .expect("Apply");
    assert!(apply.is_sensitive());
    apply.emit_clicked();
    settle(Duration::from_millis(50));
    let set = sent
        .borrow()
        .iter()
        .find_map(|(host, command)| match command {
            CommandBody::SetWebArtifacts { settings } if host == &HostId::new("home-hub") => {
                Some(settings.clone())
            }
            _ => None,
        })
        .expect("the settings set");
    assert!(set.enabled);
    assert_eq!(
        set.public_url.as_deref(),
        Some("https://artifacts.example.com")
    );
    // Back on Integrations, the row says they are on and where.
    window.integrations_pop_for_test();
    until("the row on", || {
        has(&window.integrations_texts(), "On · artifacts.example.com")
    });
}

/// Web artifacts are one row whatever number of hubs. A hub whose herder is too old to answer
/// is not counted: with one other hub left, the row opens its settings at once.
#[gtk::test]
fn integrations_lists_web_artifacts_once_without_too_old_hubs() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent = Rc::new(RefCell::new(Vec::new()));
    let serves = web_artifacts_sender(
        Rc::clone(&sent),
        herder_protocol::WebArtifactSettings {
            enabled: true,
            listen: None,
            public_url: Some("https://artifacts.example.com".to_owned()),
            retention_days: None,
            storage: herder_protocol::WebArtifactStorage::Disk,
        },
        false,
    );
    window.set_sender(Rc::new(move |host_id: HostId, command: CommandBody| {
        if host_id == HostId::new("office-hub") && matches!(command, CommandBody::GetWebArtifacts) {
            return Box::pin(async { Err(crate::app::NEWER_HERDER.to_owned()) });
        }
        serves(host_id, command)
    }));
    // Both hubs are the user's; office-hub's herder is too old.
    let mut machines = two_hubs();
    machines[1].role = Some(herder_protocol::Role::Owner);
    window.show_machines(&machines);
    window.pick_for_test(crate::lists::Section::Integrations);
    window.root().present();
    until("both hubs answered", || {
        let asked = |hub: &str| {
            sent.borrow().iter().any(|(host, c)| {
                host == &HostId::new(hub) && matches!(c, CommandBody::GetWebArtifacts)
            })
        };
        asked("home-hub") && has(&window.integrations_texts(), "On · artifacts.example.com")
    });
    settle(Duration::from_millis(50));
    let texts = window.integrations_texts();
    assert_eq!(
        texts.iter().filter(|t| *t == "Web artifacts").count(),
        1,
        "{texts:?}"
    );
    assert!(!has(&texts, crate::app::NEWER_HERDER), "{texts:?}");
    window
        .integrations_row("Web artifacts")
        .expect("the web artifacts row")
        .emit_activate();
    until("home-hub's settings", || {
        has(&window.integrations_texts(), "Quarterly plan")
    });
}

/// With several hubs of the user's, web artifacts open one row per hub. A hub with no hosts
/// says it is a hub only through a live connection, which goes with each drop and comes back
/// with each reconnect: its row stays, saying it can't be reached, rather than leave and come
/// back as the connection retries.
#[gtk::test]
fn a_hub_that_cannot_be_reached_stays_listed_steadily() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    window.set_sender(web_artifacts_sender(
        Rc::default(),
        herder_protocol::WebArtifactSettings {
            enabled: true,
            listen: None,
            public_url: Some("https://artifacts.example.com".to_owned()),
            retention_days: None,
            storage: herder_protocol::WebArtifactStorage::Disk,
        },
        false,
    ));
    let mut machines = two_hubs();
    // draugelis keeps no machine's sessions: only its live status says it is a hub.
    let mut draugelis = crate::lists::tests::machine("draugelis", "draugelis", Vec::new());
    draugelis.hub = Some(
        serde_json::from_value(serde_json::json!({
            "sessions": 0, "events": 0, "storage_bytes": 0, "hosts": [],
        }))
        .expect("a hub status"),
    );
    let connected = draugelis.clone();
    draugelis.hub = None;
    draugelis.connection = herder_client_core::ConnectionState::Disconnected {
        error: "timed out".to_owned(),
    };
    let dropped = draugelis.clone();
    draugelis.connection = herder_client_core::ConnectionState::Connecting;
    let retrying = draugelis;
    machines.push(connected.clone());
    window.show_machines(&machines);
    window.pick_for_test(crate::lists::Section::Integrations);
    window.root().present();
    until("the web artifacts row", || {
        has(&window.integrations_texts(), "On for 2 hubs")
    });
    for draugelis in [&dropped, &retrying, &dropped, &connected, &dropped] {
        *machines.last_mut().expect("draugelis") = draugelis.clone();
        window.show_machines(&machines);
        settle(Duration::from_millis(20));
        assert!(
            window.integrations_row("Web artifacts").is_some(),
            "the row stays"
        );
    }
    until("one hub on", || {
        has(&window.integrations_texts(), "On · artifacts.example.com")
    });
    window
        .integrations_row("Web artifacts")
        .expect("the web artifacts row")
        .emit_activate();
    settle(Duration::from_millis(50));
    let texts = window.integrations_texts();
    for wanted in ["home-hub", "draugelis", "Can’t reach"] {
        assert!(
            texts.iter().any(|text| text == wanted),
            "{wanted} in {texts:?}"
        );
    }
    window
        .integrations_row("draugelis")
        .expect("draugelis's row");
    window
        .integrations_row("home-hub")
        .expect("home-hub's row")
        .emit_activate();
    until("home-hub's settings", || {
        has(&window.integrations_texts(), "Quarterly plan")
    });
}

/// Every page Integrations and Hub open has a back button at the top, in its header bar.
#[gtk::test]
fn sub_pages_show_a_back_button() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent = Rc::new(RefCell::new(Vec::new()));
    window.set_sender(web_artifacts_sender(
        Rc::clone(&sent),
        herder_protocol::WebArtifactSettings {
            enabled: false,
            listen: None,
            public_url: None,
            retention_days: None,
            storage: herder_protocol::WebArtifactStorage::Disk,
        },
        false,
    ));
    window.show_machines(&two_hubs());
    window.root().present();
    let shows_back = |page: Option<adw::NavigationPage>| {
        let page = page.expect("a page");
        let mut headers: Vec<adw::HeaderBar> = Vec::new();
        crate::window::find_all_for_test(page.upcast_ref(), &mut headers);
        let mut buttons: Vec<gtk::Button> = Vec::new();
        for header in &headers {
            crate::window::find_all_for_test(header.upcast_ref(), &mut buttons);
        }
        buttons
            .iter()
            .any(|b| b.icon_name().as_deref() == Some("go-previous-symbolic") && b.is_mapped())
    };
    window.pick_for_test(crate::lists::Section::Integrations);
    settle(Duration::from_millis(50));
    assert!(
        !shows_back(window.integrations_page_for_test()),
        "none on Integrations itself"
    );
    window.open_bot(
        &HostId::new("devbox"),
        &herder_protocol::BotId::new("trash-can"),
    );
    settle(Duration::from_millis(50));
    assert!(
        shows_back(window.integrations_page_for_test()),
        "a bot's page"
    );
    window.pick_for_test(crate::lists::Section::Hub);
    window.open_machine(&HostId::new("devbox"));
    settle(Duration::from_millis(50));
    assert!(shows_back(window.hub_page_for_test()), "a machine's page");
}

#[gtk::test]
fn web_artifacts_from_the_config_file_show_read_only_and_say_how_to_set_them_here() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    window.set_sender(web_artifacts_sender(
        Rc::default(),
        herder_protocol::WebArtifactSettings {
            enabled: true,
            listen: Some("127.0.0.1:8080".to_owned()),
            public_url: Some("https://artifacts.example.com".to_owned()),
            retention_days: Some(365),
            storage: herder_protocol::WebArtifactStorage::Disk,
        },
        true,
    ));
    window.show_machines(&two_hubs());
    window.pick_for_test(crate::lists::Section::Integrations);
    window.root().present();
    until("the web artifacts row", || {
        has(&window.integrations_texts(), "On · artifacts.example.com")
    });
    window
        .integrations_row("Web artifacts")
        .expect("the web artifacts row")
        .emit_activate();
    until("the published artifact", || {
        has(&window.integrations_texts(), "Quarterly plan")
    });
    let page = window
        .integrations_page_for_test()
        .expect("the web artifacts page");
    let mut groups: Vec<adw::PreferencesGroup> = Vec::new();
    crate::window::find_all_for_test(page.upcast_ref(), &mut groups);
    let links = groups
        .iter()
        .find(|group| group.title() == "Links")
        .expect("the links group");
    let said = links
        .description()
        .map(|d| d.to_string())
        .unwrap_or_default();
    assert!(
        said.starts_with("Managed by the hub’s config file")
            && said.contains("remove the [hub.web] section"),
        "{said}"
    );
    // The settings still show, with their values, but read-only; nothing applies them.
    let url = entry(&page, "Public URL");
    assert_eq!(url.text(), "https://artifacts.example.com");
    assert!(url.is_visible() && !url.is_sensitive());
    let listener = entry(&page, "Listener · ip:port");
    assert_eq!(listener.text(), "127.0.0.1:8080");
    assert!(!listener.is_sensitive());
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(page.upcast_ref(), &mut buttons);
    assert!(
        buttons
            .iter()
            .any(|b| b.label().as_deref() == Some("Check"))
    );
    assert!(
        !buttons
            .iter()
            .any(|b| b.label().as_deref() == Some("Apply"))
    );
}

/// `two_hubs` with the jobs' project on devbox and the nightly job's running run's session
/// on it.
fn jobs_fleet() -> Vec<herder_client_core::Machine> {
    let mut machines = two_hubs();
    for machine in &mut machines {
        if machine.name == "devbox" {
            machine.projects = vec![
                serde_json::from_value(serde_json::json!({
                    "project_id": crate::jobs::fixtures::PROJECT, "name": "herder",
                    "paths": ["/home/me/herder"],
                }))
                .expect("a project"),
            ];
            machine.sessions = vec![crate::lists::tests::head(
                "s-r5",
                Some(crate::jobs::fixtures::PROJECT),
            )];
        }
    }
    machines
}

/// The window over `jobs_fleet` on Integrations, answering the hubs' job commands from the
/// fixtures with Scheduled jobs on, and the commands it sent.
pub(crate) fn jobs_window() -> (MainWindow, Sent) {
    jobs_window_with(true)
}

/// `jobs_window` with Scheduled jobs on or off at first; turning it on or off changes what the
/// hubs answer after.
pub(crate) fn jobs_window_with(enabled: bool) -> (MainWindow, Sent) {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&sent);
    let integration = Rc::new(RefCell::new(crate::jobs::fixtures::integration(enabled)));
    window.set_sender(Rc::new(move |host_id: HostId, command| {
        let answer = match &command {
            CommandBody::GetScheduledJobs => Some(CommandResult::ScheduledJobs {
                integration: integration.borrow().clone(),
            }),
            CommandBody::SetScheduledJobs { enabled } => {
                let set = crate::jobs::fixtures::integration(*enabled);
                *integration.borrow_mut() = set.clone();
                Some(CommandResult::ScheduledJobs { integration: set })
            }
            _ => crate::jobs::fixtures::answer(&command),
        };
        // The rest of Integrations: no bots, and hubs too old for web artifacts, not listed.
        let rest = match &command {
            CommandBody::ListBots => Some(Ok(CommandResult::Bots { bots: Vec::new() })),
            CommandBody::GetBotStatus => Some(Ok(CommandResult::BotStatus { bots: Vec::new() })),
            CommandBody::GetWebArtifacts => Some(Err(crate::app::NEWER_HERDER.to_owned())),
            // devbox is marked 24/7.
            CommandBody::GetHubWork => Some(Ok(CommandResult::HubWork {
                settings: herder_protocol::HubWorkSettings {
                    max_permission: PermissionMode::FullAccess,
                    always_on: host_id.as_str() == "devbox",
                },
            })),
            _ => None,
        };
        if let Some(rest) = rest {
            return Box::pin(async move { rest });
        }
        if answer.is_some() {
            log.borrow_mut().push((host_id, command));
        }
        Box::pin(async move { answer.ok_or_else(|| "unsupported".to_owned()) })
    }));
    window.set_ops(Rc::new(FakeOps(Rc::default(), Rc::default())));
    window.show_machines(&jobs_fleet());
    window.pick_for_test(crate::lists::Section::Integrations);
    window.root().present();
    (window, sent)
}

/// Activates the row of Integrations' open page that is named `name`, by the first text it
/// draws.
pub(crate) fn activate_jobs_row(window: &MainWindow, name: &str) {
    window
        .integrations_rows()
        .into_iter()
        .find(|row| {
            let mut texts = Vec::new();
            crate::window::collect_labels_for_test(row.upcast_ref(), &mut texts);
            row.title() == name || texts.first().is_some_and(|first| first == name)
        })
        .unwrap_or_else(|| panic!("the row {name}"))
        .emit_by_name::<()>("activated", &[]);
}

/// Presses the button labelled `label` on Integrations' open page.
pub(crate) fn press(window: &MainWindow, label: &str) {
    let page = window
        .integrations_page_for_test()
        .expect("Integrations' open page");
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(page.upcast_ref(), &mut buttons);
    buttons
        .iter()
        .find(|button| button.label().as_deref() == Some(label))
        .unwrap_or_else(|| panic!("a {label} button"))
        .emit_clicked();
}

/// Presses Set up on Integrations' Scheduled jobs row.
pub(crate) fn press_set_up(window: &MainWindow) {
    press_set_up_on(window, "Scheduled jobs");
}

/// Presses Set up on Integrations' row `name`.
fn press_set_up_on(window: &MainWindow, name: &str) {
    let row = window
        .integrations_row(name)
        .unwrap_or_else(|| panic!("the {name} row"));
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(row.upcast_ref(), &mut buttons);
    buttons
        .iter()
        .find(|button| button.label().as_deref() == Some("Set up"))
        .unwrap_or_else(|| panic!("Set up on the {name} row"))
        .emit_clicked();
}

#[gtk::test]
fn scheduled_jobs_is_a_row_of_integrations_turned_on_and_off() {
    let (window, sent) = jobs_window_with(false);
    window.root().set_visible(true);
    until("the row", || {
        settle(Duration::from_millis(10));
        window.integrations_row("Scheduled jobs").is_some()
    });
    // Two hubs, one owned: the row offers Set up, and opens the list of hubs.
    until("how it stands", || {
        settle(Duration::from_millis(10));
        has(&window.integrations_texts(), "Off")
    });
    press_set_up(&window);
    until("the hubs", || {
        settle(Duration::from_millis(10));
        window.integrations_row("office-hub").is_some()
    });
    activate_jobs_row(&window, "home-hub");
    until("the setup", || {
        settle(Duration::from_millis(10));
        has(&window.integrations_texts(), "Turn on")
    });
    let texts = window.integrations_texts();
    assert!(has(&texts, "Off on home-hub"), "{texts:?}");
    assert!(!has(&texts, "New job…"), "{texts:?}");
    // Its runs go to machines marked 24/7, not to machines ticked here.
    assert!(
        texts.iter().any(|text| text.contains("marked 24/7")),
        "{texts:?}"
    );
    assert!(no_checkboxes(&window));
    press(&window, "Turn on");
    until("the jobs", || {
        settle(Duration::from_millis(10));
        has(&window.integrations_texts(), "Nightly fixes")
    });
    assert!(
        sent.borrow()
            .iter()
            .any(|(hub, command)| hub.as_str() == "home-hub"
                && *command == CommandBody::SetScheduledJobs { enabled: true })
    );
    // On: the jobs, then Turn off.
    let texts = window.integrations_texts();
    assert!(has(&texts, "Turn off"), "{texts:?}");
    assert!(no_checkboxes(&window));
    press(&window, "Turn off");
    until("off again", || {
        settle(Duration::from_millis(10));
        has(&window.integrations_texts(), "Turn on")
    });
    assert!(
        sent.borrow()
            .iter()
            .any(|(_, command)| *command == CommandBody::SetScheduledJobs { enabled: false })
    );
}

/// Goes back from Integrations' open page, and waits for its buttons to be freed, whose
/// handlers hold the page: the timer that asks the hub again ends once they are.
fn back_frees_the_page(window: &MainWindow) {
    let held: Vec<glib::WeakRef<gtk::Button>> = {
        let page = window
            .integrations_page_for_test()
            .expect("Integrations' open page");
        let mut buttons: Vec<gtk::Button> = Vec::new();
        crate::window::find_all_for_test(page.upcast_ref(), &mut buttons);
        buttons.iter().map(|button| button.downgrade()).collect()
    };
    // The header's Reload and at least one in the column.
    assert!(held.len() > 1, "the page's buttons: {}", held.len());
    window.integrations_back_for_test();
    until("the page's buttons to be freed", || {
        held.iter().all(|button| button.upgrade().is_none())
    });
}

#[gtk::test]
fn a_jobs_page_and_the_jobs_list_are_freed_on_going_back() {
    let (window, _) = jobs_window();
    window.open_jobs_for_test(&HostId::new("home-hub"));
    until("the 24/7 machines", || {
        has(&window.integrations_texts(), "Nightly fixes")
            && window.integrations_row("devbox").is_some()
    });
    activate_jobs_row(&window, "Nightly fixes");
    until("the job", || has(&window.integrations_texts(), "Run now"));
    back_frees_the_page(&window);
    // The list is still there, and still redraws.
    press(&window, "Turn off");
    until("the setup", || {
        has(&window.integrations_texts(), "Off on home-hub")
    });
    press(&window, "Turn on");
    until("the jobs again", || {
        has(&window.integrations_texts(), "Nightly fixes")
    });
    back_frees_the_page(&window);
}

#[gtk::test]
fn a_trackers_page_is_freed_on_going_back() {
    let (window, _, _) = trackers_window();
    window.open_tracker_for_test(&HostId::new("home-hub"), herder_protocol::Tracker::Basecamp);
    until("the page", || {
        has(&window.integrations_texts(), "Ada Admin")
    });
    back_frees_the_page(&window);
}

/// Whether Integrations' open page has no checkbox: Scheduled jobs ticks no machine.
fn no_checkboxes(window: &MainWindow) -> bool {
    window.integrations_rows().into_iter().all(|row| {
        let mut checks: Vec<gtk::CheckButton> = Vec::new();
        crate::window::find_all_for_test(row.upcast_ref(), &mut checks);
        checks.is_empty()
    })
}

#[gtk::test]
fn a_member_is_told_scheduled_jobs_is_off() {
    let (window, _) = jobs_window_with(false);
    window.open_jobs_for_test(&HostId::new("office-hub"));
    until("the page", || {
        settle(Duration::from_millis(10));
        has(
            &window.integrations_texts(),
            "Scheduled jobs is off on office-hub",
        )
    });
    let texts = window.integrations_texts();
    assert!(!has(&texts, "Turn on"), "{texts:?}");
    assert!(no_checkboxes(&window));
}

#[gtk::test]
fn a_hubs_page_has_no_jobs_row() {
    let (window, _) = jobs_window();
    window.pick_for_test(crate::lists::Section::Hub);
    window
        .hub_rows()
        .into_iter()
        .find(|row| row.title() == "home-hub")
        .expect("the hub's row")
        .emit_activate();
    settle(Duration::from_millis(100));
    let texts = window.hub_texts();
    assert!(
        !has(
            &texts,
            "Prompts the hub runs on a schedule, on your machines"
        ),
        "{texts:?}"
    );
}

#[gtk::test]
fn an_owner_sees_the_hubs_jobs_opens_one_and_runs_pauses_and_opens_its_runs() {
    let (window, sent) = jobs_window();
    let hub = HostId::new("home-hub");
    window.open_jobs_for_test(&hub);
    until("the jobs", || {
        settle(Duration::from_millis(10));
        has(&window.integrations_texts(), "Nightly fixes")
    });
    let texts = window.integrations_texts();
    for wanted in [
        "3 jobs · 1 paused · on home-hub",
        "Every day at 03:00 · Europe/Vilnius · herder · Next",
        "Every Monday at 09:00 · Europe/Vilnius · herder · Paused",
        "Once, 16 Dec 2026, 10:00 · Europe/Vilnius",
        "Working",
        "New job…",
        "Turn off",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    // The 24/7 machines it runs on, in place of machines to tick: devbox, not laptop, which
    // is asleep, nor studio, another hub's.
    until("the 24/7 machines", || {
        settle(Duration::from_millis(10));
        window.integrations_row("devbox").is_some()
    });
    let texts = window.integrations_texts();
    assert!(has(&texts, crate::always_on::TITLE), "{texts:?}");
    assert!(window.integrations_row("laptop").is_none(), "{texts:?}");
    assert!(no_checkboxes(&window));
    activate_jobs_row(&window, "Nightly fixes");
    until("the job's runs", || {
        settle(Duration::from_millis(10));
        has(&window.integrations_texts(), "cargo test failed")
    });
    let texts = window.integrations_texts();
    for wanted in [
        "Done · on work-mbp · took 42 min",
        "Failed · on devbox · took 5 min · cargo test failed in herder-daemon",
        "Missed: no machine took it in time",
        "Skipped: the previous run was still going",
        "Claude",
        "macOS",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    press(&window, "Pause");
    press(&window, "Run now");
    until("the changes", || {
        settle(Duration::from_millis(10));
        sent.borrow().len() >= 4
    });
    let id = herder_protocol::ScheduleId::new("j-nightly");
    let sent: Vec<CommandBody> = sent.borrow().iter().map(|(_, c)| c.clone()).collect();
    assert!(sent.contains(&CommandBody::PauseSchedule {
        schedule_id: id.clone(),
        paused: true
    }));
    assert!(sent.contains(&CommandBody::RunSchedule { schedule_id: id }));
    // The running run opens its session on devbox.
    activate_jobs_row(&window, "17 Dec 2026, 03:00");
    settle(Duration::from_millis(50));
    assert!(window.shows_session());
}

#[gtk::test]
fn a_member_sees_the_jobs_without_changing_them() {
    let (window, _) = jobs_window();
    window.open_jobs_for_test(&HostId::new("office-hub"));
    until("the jobs", || {
        settle(Duration::from_millis(10));
        has(&window.integrations_texts(), "Nightly fixes")
    });
    let texts = window.integrations_texts();
    assert!(has(&texts, "Only the hub's owners create and change jobs"));
    assert!(!has(&texts, "New job…"), "{texts:?}");
    activate_jobs_row(&window, "Nightly fixes");
    until("the job's runs", || {
        settle(Duration::from_millis(10));
        has(&window.integrations_texts(), "cargo test failed")
    });
    let texts = window.integrations_texts();
    for absent in ["Run now", "Pause", "Edit…", "Delete…"] {
        assert!(!texts.iter().any(|t| t == absent), "{absent} in {texts:?}");
    }
}

/// Why no agent runs while the Personal agent is off, as the hub says.
const AGENT_OFF: &str = "the personal agent is off on this hub: an owner turns it on in the herder app, under Integrations";

/// The window over [`crate::screenshots::agent_fleet`], the hub answering
/// `get_personal_agent` with Juniper, and every command it sends.
fn agent_window(owner: bool) -> (MainWindow, Sent) {
    agent_window_with(owner, false)
}

/// The same, with the integration `on` or not; the agent then follows two sessions.
fn agent_window_with(owner: bool, on: bool) -> (MainWindow, Sent) {
    use herder_protocol::{PersonalAgent, Role};
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent: Sent = Rc::default();
    let log = Rc::clone(&sent);
    let enabled = Rc::new(std::cell::Cell::new(on));
    window.set_sender(Rc::new(move |host_id: HostId, command| {
        log.borrow_mut().push((host_id.clone(), command.clone()));
        if let CommandBody::SetPersonalAgentEnabled { enabled: on } = command {
            enabled.set(on);
        }
        let on = enabled.get();
        Box::pin(async move {
            Ok(match command {
                CommandBody::GetPersonalAgent
                | CommandBody::SetPersonalAgentName { .. }
                | CommandBody::SetPersonalAgentDefaults { .. }
                | CommandBody::SetPersonalAgentEnabled { .. } => CommandResult::PersonalAgent {
                    agent: PersonalAgent {
                        enabled: on,
                        name: "Juniper".into(),
                        named: true,
                        default_name: "Collie".into(),
                        prompt: "Merge once CI is green.".into(),
                        session: None,
                        waiting: (!on).then(|| AGENT_OFF.to_owned()),
                    },
                },
                CommandBody::ListLedger => CommandResult::Ledger {
                    entries: crate::screenshots::agent_ledger(),
                },
                // box is marked 24/7.
                CommandBody::GetHubWork => CommandResult::HubWork {
                    settings: herder_protocol::HubWorkSettings {
                        max_permission: PermissionMode::FullAccess,
                        always_on: host_id.as_str() == "h1",
                    },
                },
                _ => CommandResult::Applied,
            })
        })
    }));
    let (mut fleet, updates) = crate::screenshots::agent_fleet();
    if !owner {
        for machine in &mut fleet {
            machine.role = Some(Role::Member);
        }
    }
    window.show_machines(&fleet);
    for (key, update) in &updates {
        window.apply(key, update);
    }
    window.present();
    settle(Duration::from_millis(200));
    window.flush();
    (window, sent)
}

fn agent_key() -> SessionKey {
    SessionKey {
        host_id: HostId::new("h1"),
        session_id: SessionId::new("s-agent"),
    }
}

/// Folds `bodies` into the session `id` of box, after what [`agent_chat`] recorded.
fn agent_events(window: &MainWindow, id: &str, seq: u64, bodies: Vec<EventBody>) {
    let mut update = crate::lists::tests::update(id, bodies);
    for event in &mut update.events {
        event.seq += seq;
    }
    let key = SessionKey {
        session_id: SessionId::new(id),
        ..agent_key()
    };
    window.apply(&key, &update);
    window.flush();
}

fn agent_question(id: &str, choices: &[&str]) -> EventBody {
    EventBody::QuestionAsked {
        question_id: QuestionId::new(id),
        turn_id: herder_protocol::TurnId::new("t9"),
        text: "Publish the notes **now**?".into(),
        choices: choices.iter().map(|c| (*c).to_owned()).collect(),
        multi_select: false,
        routed_to: herder_protocol::Route::User,
        reason: None,
    }
}

/// An approval that waits, or a request for a secret.
fn agent_approval(secret: bool) -> EventBody {
    let mut body = serde_json::json!({
        "type": "approval_requested", "approval_id": "a1", "turn_id": "t9",
        "tool_call_id": "c9", "summary": "Run the tests", "routed_to": "user",
    });
    if secret {
        body["approval_id"] = "a2".into();
        body["secret_request"] = serde_json::json!({
            "set": "app", "name": "API_TOKEN", "description": "", "replaces": false,
        });
    }
    serde_json::from_value(body).expect("an approval")
}

/// The agent's window with the integration on and its recorded chat, not seen yet.
fn agent_line_window() -> (MainWindow, Sent) {
    let (window, sent) = agent_window_with(true, true);
    let (_, key, chat) = agent_chat(true);
    window.apply(&key, &chat);
    window.flush();
    (window, sent)
}

#[gtk::test]
fn the_agents_line_is_on_every_page_and_its_row_is_gone() {
    use crate::lists::Section;
    use herder_agent_line::Tone;
    let (window, sent) = agent_line_window();
    assert!(
        sent.borrow()
            .contains(&(HostId::new("hub"), CommandBody::GetPersonalAgent))
    );
    let news = [
        "J",
        "Juniper",
        "Yes. Its checklist passed a minute ago, so it can go out as planned.",
    ];
    for section in [
        Section::Board,
        Section::Chats,
        Section::Hub,
        Section::Tasks,
        Section::Skills,
        Section::Integrations,
        Section::Bots(None),
        Section::Project(herder_protocol::ProjectId::new("github.com/acme/app")),
    ] {
        window.pick_for_test(section.clone());
        window.flush();
        assert_eq!(window.agent_line().texts(), news, "{section:?}");
        assert!(window.agent_line().widget().is_mapped(), "{section:?}");
        assert!(!has(&window.list_texts(), "Juniper"), "{section:?}");
    }
    assert_eq!(window.agent_line().looks(), Some((Tone::Primary, None)));
    // The helper is in no list; the person's own session is.
    window.pick_for_test(Section::Board);
    window.flush();
    let texts = window.list_texts();
    assert!(!has(&texts, "Fix the settings padding"), "{texts:?}");
    assert!(has(&texts, "Dark theme for settings"), "{texts:?}");
    // The line keeps what it last knew while the hub is away.
    let (mut fleet, _) = crate::screenshots::agent_fleet();
    fleet[1].connection = herder_client_core::ConnectionState::Connecting;
    window.show_machines(&fleet);
    window.flush();
    assert_eq!(window.agent_line().texts(), news);
}

#[gtk::test]
fn the_line_follows_the_integration_alone() {
    let (window, _) = agent_window(true);
    // Off, an agent that still runs keeps its line: its requests stay in reach.
    assert_eq!(window.agent_line().texts()[..2], ["J", "Juniper"]);
    let (mut fleet, _) = crate::screenshots::agent_fleet();
    for machine in &mut fleet {
        machine
            .sessions
            .retain(|head| head.session_id.as_str() == "s-theme");
    }
    window.show_machines(&fleet);
    window.flush();
    assert!(window.agent_line().texts().is_empty());
    window.act("win.agent-chat");
    assert!(!window.agent_chat().is_open(), "nothing opens without it");
    let agent = |enabled, waiting: Option<&str>| herder_protocol::PersonalAgent {
        enabled,
        name: "Juniper".into(),
        named: true,
        default_name: "Collie".into(),
        prompt: String::new(),
        session: None,
        waiting: waiting.map(Into::into),
    };
    window.took_agent(Some(agent(true, None)));
    window.flush();
    window.act("win.agent-chat");
    assert!(window.agent_chat().is_open());
    // Turned off again, both go.
    window.took_agent(Some(agent(false, None)));
    window.flush();
    assert!(window.agent_line().texts().is_empty());
    assert!(!window.agent_chat().is_open());
}

#[gtk::test]
fn the_line_says_what_the_agent_follows_and_asks_again_as_its_turn_ends() {
    let (window, sent) = agent_line_window();
    let asks = || {
        let sent = sent.borrow();
        let asked = sent
            .iter()
            .filter(|(_, command)| matches!(command, CommandBody::ListLedger));
        asked.count()
    };
    settle(Duration::from_millis(100));
    let before = asks();
    window.flush();
    assert_eq!(asks(), before, "no turn ended");
    let turn_id = herder_protocol::TurnId::new("t9");
    agent_events(
        &window,
        "s-agent",
        30,
        vec![
            EventBody::TurnStarted {
                turn_id: turn_id.clone(),
            },
            EventBody::TurnCompleted {
                turn_id,
                usage: None,
            },
        ],
    );
    until("one more ask", || asks() == before + 1);
    // Opened and closed, the chat is seen: no news stands before it.
    window.act("win.agent-chat");
    window.act("win.agent-chat");
    settle(Duration::from_millis(50));
    assert_eq!(
        window.agent_line().texts(),
        ["J", "Juniper", "Following 2 sessions"]
    );
}

#[gtk::test]
fn a_question_is_answered_in_the_line() {
    use herder_agent_line::{Badge, Tone};
    let (window, sent) = agent_line_window();
    // A helper's that reached the person, which goes back to the helper.
    agent_events(
        &window,
        "s-helper",
        1,
        vec![agent_question("q1", &["Publish", "Wait"])],
    );
    assert_eq!(
        window.agent_line().texts(),
        [
            "J",
            "!",
            "Juniper",
            "Publish the notes now?",
            "Publish",
            "Wait"
        ]
    );
    assert_eq!(
        window.agent_line().looks(),
        Some((Tone::Attention, Some(Badge::NeedsYou)))
    );
    // The badge sits on the mark's corner, and leaves the mark to be seen.
    crate::theme::load();
    settle(Duration::from_millis(100));
    let mut labels: Vec<gtk::Label> = Vec::new();
    crate::window::find_all_for_test(window.agent_line().widget().upcast_ref(), &mut labels);
    let badge = labels
        .iter()
        .find(|label| label.text() == "!")
        .expect("the badge");
    let least = badge.measure(gtk::Orientation::Horizontal, -1).0;
    assert!(least <= 14, "the badge is {least} wide");
    window.agent_line().click(Some("Wait"));
    assert!(!window.agent_chat().is_open());
    let answer = CommandBody::AnswerQuestion {
        session_id: SessionId::new("s-helper"),
        question_id: QuestionId::new("q1"),
        answer: Answer::Choice { index: 1 },
        images: Vec::new(),
        files: Vec::new(),
    };
    assert!(sent.borrow().contains(&(HostId::new("h1"), answer)));
    // Its own goes first, and opens the chat when it takes more than a choice of two.
    agent_events(
        &window,
        "s-agent",
        30,
        vec![agent_question("q2", &["Yes", "No", "Later"])],
    );
    assert_eq!(
        window.agent_line().texts().last().map(String::as_str),
        Some("Answer")
    );
    window.agent_line().click(Some("Answer"));
    assert!(window.agent_chat().is_open());
    assert_eq!(
        window.agent_chat().view().bottom_child().as_deref(),
        Some("request")
    );
}

#[gtk::test]
fn the_chat_opens_and_closes_with_the_line_the_shortcut_and_escape() {
    let (window, _) = agent_line_window();
    let chat = window.agent_chat();
    window.agent_line().click(None);
    settle(Duration::from_millis(200));
    assert!(chat.is_open() && chat.has_focus());
    assert!(has(
        &chat.view().transcript_texts(),
        "The padding fix is merged"
    ));
    let (texts, agent) = chat.view().header_for_test();
    assert!(agent);
    assert_eq!(
        texts[..3],
        ["J", "Juniper", "Your agent · All machines"].map(str::to_owned)
    );
    // At the window's right, at its size.
    let root = window.root();
    let place = || chat.widget().compute_bounds(&root).expect("its place");
    until("the chat's place", || {
        chat.widget().queue_draw();
        place().width() > 2.0
    });
    let bounds = place();
    let right = root.width() as f32 - bounds.x() - bounds.width();
    assert_eq!((bounds.width(), right), (356.0, 8.0));
    assert!(bounds.height() <= 580.0 && bounds.y() >= 0.0, "{bounds:?}");
    window.agent_line().click(None);
    assert!(!chat.is_open());
    window.act("win.agent-chat");
    assert!(chat.is_open());
    window.press_escape();
    assert!(!chat.is_open());
    window.act("win.agent-chat");
    chat.click("Close");
    assert!(!chat.is_open());
    // Unsent words are the session's own, in full and back.
    window.act("win.agent-chat");
    chat.view().type_prompt("Is it");
    chat.click("Open in full");
    assert!(!chat.is_open() && window.shows_session());
    assert_eq!(window.session_view().key(), Some(agent_key()));
    assert_eq!(window.session_view().composer_for_test().0, "Is it");
    window.act("win.agent-chat");
    window.agent_line().click(None);
    assert!(!chat.is_open(), "it is open in full already");
    window.pick_for_test(crate::lists::Section::Hub);
    window.act("win.agent-chat");
    assert_eq!(chat.view().composer_for_test().0, "Is it");
    assert_eq!(window.session_view().composer_for_test().0, "");
    window.press_escape();
    assert_eq!(window.session_view().composer_for_test().0, "Is it");
}

#[gtk::test]
fn the_chat_opens_at_its_latest_message() {
    let (window, _) = agent_line_window();
    window.set_size(1200, 440);
    window.pick_for_test(crate::lists::Section::Hub);
    settle(Duration::from_millis(300));
    for time in ["first", "second"] {
        window.act("win.agent-chat");
        let chat = window.agent_chat();
        until(&format!("the chat's end, the {time} time"), || {
            chat.widget().queue_draw();
            chat.view().below_end() == Some(0.0)
        });
        window.act("win.agent-chat");
    }
}

#[gtk::test]
fn in_a_narrow_window_the_line_is_the_mark_and_text_and_the_chat_a_sheet() {
    let (window, _) = agent_line_window();
    agent_events(
        &window,
        "s-agent",
        30,
        vec![agent_question("q1", &["Publish", "Wait"])],
    );
    let wide = window.agent_line().texts();
    assert_eq!(wide[4..], ["Publish", "Wait"]);
    window.set_size(700, 760);
    let narrow = ["J", "!", "Publish the notes now?"];
    until("the narrow line", || {
        window.agent_line().widget().queue_draw();
        window.agent_line().texts() == narrow
    });
    window.agent_line().click(None);
    let chat = window.agent_chat();
    let root = window.root();
    // Nearly the full height, and wider than over a list.
    until("the sheet", || {
        chat.widget().queue_draw();
        let place = chat.widget().compute_bounds(&root).expect("its place");
        place.height() > 640.0 && place.width() > 500.0 && place.x() >= 8.0
    });
    // Neither keeps the window from being as narrow as it may be.
    let parts: [&gtk::Widget; 2] = [
        window.agent_line().widget().upcast_ref(),
        chat.widget().upcast_ref(),
    ];
    for part in parts {
        let least = part.measure(gtk::Orientation::Horizontal, -1).0;
        assert!(least <= 360, "{} needs {least}", part.type_());
    }
    window.set_size(1200, 760);
    until("the wide line", || {
        window.agent_line().widget().queue_draw();
        window.agent_line().texts() == wide
    });
}

/// The widgets under `widget` that need more than `width`, to name what does not fit.
fn too_wide(widget: &gtk::Widget, width: i32, out: &mut Vec<String>) {
    let mut child = widget.first_child();
    while let Some(widget) = child {
        let least = widget.measure(gtk::Orientation::Horizontal, -1).0;
        if widget.get_visible() && least > width {
            let classes = widget.css_classes();
            out.push(format!("{} {classes:?} {least}", widget.type_()));
            too_wide(&widget, width, out);
        }
        child = widget.next_sibling();
    }
}

#[gtk::test]
fn the_chat_fits_its_width_whatever_it_shows() {
    let (window, _) = agent_line_window();
    crate::theme::load();
    window.act("win.agent-chat");
    settle(Duration::from_millis(100));
    let fits = |what: &str| {
        let mut wide = Vec::new();
        too_wide(window.agent_chat().widget().upcast_ref(), 354, &mut wide);
        assert!(wide.is_empty(), "{what}: {wide:#?}");
    };
    fits("the composer");
    agent_events(
        &window,
        "s-agent",
        30,
        vec![agent_question("q", &["Publish", "Wait"])],
    );
    fits("a question");
}

/// The texts of the prompts `sent`.
fn prompts_in(sent: &Sent) -> Vec<String> {
    let sent = sent.borrow();
    let texts = sent.iter().filter_map(|(_, command)| match command {
        CommandBody::SendPrompt { text, .. } => Some(text.clone()),
        _ => None,
    });
    texts.collect()
}

#[gtk::test]
fn the_attach_menu_offers_the_page_behind_the_chat() {
    use crate::lists::Section;
    let (window, sent) = agent_line_window();
    let (mut fleet, _) = crate::screenshots::agent_fleet();
    let project = crate::lists::tests::project("github.com/acme/app", "my_app");
    fleet[0].projects.push(project);
    window.show_machines(&fleet);
    let view = window.agent_chat().view().clone();
    window.act("win.agent-chat");
    assert_eq!(view.composer_for_test().1, "Message Juniper");
    let offers = |page: Option<&str>, on: &str| {
        let mut items = vec!["Images…".to_owned()];
        items.extend(page.map(|page| format!("This page: {page}")));
        assert_eq!(view.attach_offers(), items, "{on}");
        assert_eq!(view.composer_for_test().2, None, "nothing is added: {on}");
    };
    offers(None, "the Board");
    window.pick_for_test(Section::Chats);
    offers(None, "Chats");
    window.pick_for_test(Section::Hub);
    offers(Some("Hub"), "Hub");
    window.open_machine(&HostId::new("h1"));
    settle(Duration::from_millis(400));
    offers(Some("box"), "a machine");
    window.pick_for_test(Section::Project(herder_protocol::ProjectId::new(
        "github.com/acme/app",
    )));
    // A menu takes a single underscore as the mark of an item's key.
    offers(Some("my__app"), "a project");
    window.open(&SessionKey {
        session_id: SessionId::new("s-theme"),
        ..agent_key()
    });
    window.show_session_for_test();
    offers(Some("Dark theme for settings"), "a session");
    view.submit("Is it nearly done?");
    assert_eq!(prompts_in(&sent), ["Is it nearly done?"]);
    window.open(&agent_key());
    offers(None, "the agent's own session");
}

#[gtk::test]
fn a_page_added_to_the_agents_chat_goes_with_one_message() {
    use crate::lists::Section;
    let (window, sent) = agent_line_window();
    window.pick_for_test(Section::Hub);
    window.act("win.agent-chat");
    let view = window.agent_chat().view().clone();
    let about = || view.composer_for_test().2;
    view.activate("add-page");
    assert_eq!(about().as_deref(), Some("About: Hub"));
    assert_eq!(view.attach_offers(), ["Images…"], "it is added already");
    // It is the page that was chosen, whatever shows since.
    window.pick_for_test(Section::Skills);
    window.flush();
    assert_eq!(about().as_deref(), Some("About: Hub"));
    assert_eq!(view.attach_offers()[1], "This page: Skills");
    // A command carries no page, which waits for the next message.
    view.submit("/compact");
    assert_eq!(about().as_deref(), Some("About: Hub"));
    view.submit("What is on?");
    assert_eq!(about(), None);
    view.submit("And then?");
    let one = "What is on?\n\n(On screen in herder: Hub)";
    assert_eq!(prompts_in(&sent), ["/compact", one, "And then?"]);
    // Taken off, it is not sent.
    view.activate("add-page");
    assert_eq!(about().as_deref(), Some("About: Skills"));
    view.remove_about();
    assert_eq!(about(), None);
    // Neither once the chat closed.
    view.activate("add-page");
    window.act("win.agent-chat");
    window.act("win.agent-chat");
    assert_eq!(about(), None);
    view.submit("Later.");
    assert_eq!(prompts_in(&sent)[3], "Later.");
}

#[gtk::test]
fn a_refused_message_to_the_agent_keeps_its_page() {
    let (window, _) = agent_line_window();
    window.pick_for_test(crate::lists::Section::Hub);
    window.act("win.agent-chat");
    let view = window.agent_chat().view().clone();
    let (sender, held) = holding_sender();
    window.set_sender(sender);
    view.activate("add-page");
    view.submit("What is on?");
    until("the prompt sent", || held.borrow().len() == 1);
    assert_eq!(view.composer_for_test().2, None);
    let refusal = Err("the machine is away".to_owned());
    held.borrow()[0].reply.answer(refusal);
    until("the prompt back", || view.prompt() == "What is on?");
    assert_eq!(view.composer_for_test().2.as_deref(), Some("About: Hub"));
    view.press_in_prompt(gdk::Key::Return);
    until("the prompt sent again", || held.borrow().len() == 2);
    assert_eq!(held.borrow()[1].text, held.borrow()[0].text);
}

/// Where the agent's chat is in its window: left, top, width, height, and the room to the
/// right of it.
fn chat_place(window: &MainWindow) -> [i32; 5] {
    let root = window.root();
    let place = window.agent_chat().widget().compute_bounds(&root);
    let place = place.expect("its place");
    let right = root.width() as f32 - place.x() - place.width();
    [place.x(), place.y(), place.width(), place.height(), right].map(|n| n.round() as i32)
}

#[gtk::test]
fn the_agents_chat_opens_at_the_right_and_moves_by_its_header() {
    use crate::agent_line::Place;
    let (window, _) = agent_line_window();
    window.act("win.agent-chat");
    let chat = window.agent_chat();
    let settled = |what: &str, holds: &dyn Fn([i32; 5]) -> bool| {
        until(what, || {
            chat.widget().queue_draw();
            holds(chat_place(&window))
        });
    };
    settled("the chat at the right", &|[_, _, width, _, right]| {
        width == 356 && right == 8
    });
    let [left, top, _, height, _] = chat_place(&window);
    let line = window.agent_line().widget().compute_bounds(&window.root());
    let line = line.expect("the line").y().round() as i32;
    assert_eq!(top + height, line - 8, "it rises from the line");
    // By its header, between the title and the buttons.
    let header = (60.0, 20.0);
    chat.drag(header, (-300.0, -40.0));
    settled("the chat moved", &|[now, up, ..]| {
        (now, up) == (left - 300, top - 40)
    });
    let kept = Place {
        right: 300,
        bottom: 40,
    };
    assert_eq!(window.kept_place(), kept);
    // Not by what is under the header, nor as a button of it is clicked, only as one is dragged.
    chat.drag((60.0, 200.0), (50.0, 50.0));
    chat.drag(chat.centre_of("Close"), (3.0, 3.0));
    assert_eq!(window.kept_place(), kept);
    chat.drag(chat.centre_of("Close"), (50.0, 30.0));
    let nearer = Place {
        right: 250,
        bottom: 10,
    };
    assert_eq!(window.kept_place(), nearer);
    settled("the chat nearer", &|[now, ..]| now == left - 250);
    chat.drag(header, (-50.0, -30.0));
    assert!(chat.is_open());
    // It opens where it was left, and its buttons still work.
    chat.click("Close");
    assert!(!chat.is_open());
    window.act("win.agent-chat");
    settled("the chat where it was", &|[now, up, ..]| {
        (now, up) == (left - 300, top - 40)
    });
    // Never past the window's edges.
    chat.drag(header, (-5000.0, -5000.0));
    settled("the chat at the top left", &|[now, up, ..]| {
        (now, up) == (8, 8)
    });
    // Whole in a smaller window, still wide enough for no sheet: X makes it 10 pixels less.
    window.set_size(1020, 500);
    settled("the chat in a small window", &|[
        now,
        up,
        width,
        _,
        right,
    ]| {
        window.root().height() <= 500 && now >= 8 && up >= 8 && width == 356 && right >= 8
    });
    chat.drag(header, (5000.0, 5000.0));
    settled("the chat at the bottom right", &|[.., right]| right == 8);
    assert_eq!(window.kept_place(), Place::default());
    // A sheet stays where it is.
    window.set_size(700, 760);
    settled("the sheet", &|[_, _, width, ..]| width == 560);
    chat.drag(header, (-90.0, -90.0));
    assert_eq!(window.kept_place(), Place::default());
}

#[gtk::test]
fn images_pasted_dropped_and_picked_go_with_a_message_to_the_agent() {
    let (window, _) = agent_line_window();
    window.act("win.agent-chat");
    let chat = window.agent_chat();
    let view = chat.view();
    let (sender, held) = holding_sender();
    window.set_sender(sender);
    let dir = tempfile::tempdir().expect("a directory");
    let file = |name: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, png(8, 8, 0xff00_00ff)).expect("a file");
        path
    };
    let data = glib::Bytes::from_owned(png(20, 10, 0x00ff_00ff));
    let texture = gdk::Texture::from_bytes(&data).expect("a picture");

    // Text stays the editor's to paste.
    let clipboard = view.page().clipboard();
    clipboard.set_text("words");
    assert!(!view.press_paste());
    clipboard.set_texture(&texture);
    assert!(view.press_paste());
    until("the pasted image", || view.attached().len() == 1);
    let files = [file("a.png"), file("b.png")].map(gtk::gio::File::for_path);
    clipboard
        .set_content(Some(&gdk::ContentProvider::for_value(
            &gdk::FileList::from_array(&files).to_value(),
        )))
        .expect("the clipboard");
    assert!(view.press_paste());
    until("the pasted files", || view.attached().len() == 3);

    // All of the chat takes a drop, its header too.
    let on = view.drop_on(gdk::FileList::from_array(&files).to_value());
    assert_eq!(on, *view.page().upcast_ref::<gtk::Widget>());
    until("the dropped files", || view.attached().len() == 5);
    view.drop_on(texture.to_value());
    until("the dropped image", || view.attached().len() == 6);
    let picked = file("c.png");
    view.pick(async move { vec![picked] });
    until("the picked image", || view.attached().len() == 7);

    view.remove_attached(6);
    assert_eq!(view.attached().len(), 6);
    view.submit("Look at these.");
    until("the message", || held.borrow().len() == 1);
    assert_eq!(held.borrow()[0].images.len(), 6);
    assert_eq!(held.borrow()[0].text, "Look at these.");
    assert!(view.attached().is_empty());
}

#[gtk::test]
fn images_picked_as_the_chat_closes_are_in_the_agents_next_message() {
    for full in [false, true] {
        let (window, _) = agent_line_window();
        window.act("win.agent-chat");
        let chat = window.agent_chat();
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("a.png");
        std::fs::write(&path, png(8, 8, 0xff00_00ff)).expect("a file");
        let closed = Rc::new(std::cell::Cell::new(false));
        let picks = Rc::clone(&closed);
        chat.view().pick(async move {
            while !picks.get() {
                glib::timeout_future(Duration::from_millis(5)).await;
            }
            vec![path]
        });
        settle(Duration::from_millis(20));
        chat.click(if full { "Open in full" } else { "Close" });
        closed.set(true);
        settle(Duration::from_millis(300));
        if !full {
            window.act("win.agent-chat");
        }
        let view = if full {
            window.session_view()
        } else {
            chat.view()
        };
        assert_eq!(view.attached().len(), 1, "in full: {full}");
        let (sender, held) = holding_sender();
        window.set_sender(sender);
        view.submit("Look.");
        until("the message", || held.borrow().len() == 1);
        assert_eq!(held.borrow()[0].images.len(), 1);
    }
}

#[gtk::test]
fn words_written_while_no_agent_runs_wait_in_the_next_ones_composer() {
    let (window, sent) = agent_window_with(true, true);
    let (fleet, _) = crate::screenshots::agent_fleet();
    let without = |waiting: Option<&str>| {
        let mut fleet = fleet.clone();
        for machine in &mut fleet {
            machine
                .sessions
                .retain(|head| head.session_id.as_str() == "s-theme");
        }
        window.show_machines(&fleet);
        settle(Duration::from_millis(200));
        window.took_agent(Some(herder_protocol::PersonalAgent {
            enabled: true,
            name: "Juniper".into(),
            named: true,
            default_name: "Collie".into(),
            prompt: String::new(),
            session: None,
            waiting: waiting.map(Into::into),
        }));
        window.flush();
    };
    window.act("win.agent-chat");
    window.agent_chat().view().type_prompt("First,");
    // Its session goes while the chat is open: the words stay before the person.
    without(None);
    assert_eq!(window.agent_line().texts(), ["J", "Juniper", "Starting…"]);
    without(Some("no machine marked 24/7 is online"));
    let chat = window.agent_chat();
    assert!(chat.is_open());
    let texts = chat.texts();
    assert!(
        has(&texts, "Waiting: no machine marked 24/7 is online"),
        "{texts:?}"
    );
    assert!(
        has(&texts, "What you write is kept until Juniper runs."),
        "{texts:?}"
    );
    assert_eq!(chat.words(), "First,");
    chat.set_words("First, look at the tests.");
    let prompts = sent.borrow().len();
    window.show_machines(&fleet);
    window.flush();
    assert_eq!(
        chat.view().composer_for_test().0,
        "First, look at the tests."
    );
    assert_eq!(chat.words(), "");
    settle(Duration::from_millis(50));
    assert_eq!(window.kept_words(), "First, look at the tests.");
    // The same with the session open in full, whose page closes; an image waits too.
    window.act("win.agent-chat");
    window.open(&agent_key());
    let view = window.session_view();
    view.attach_image(crate::images::tests::png(8, 8, 0xff00_00ff));
    until("the image", || view.attached().len() == 1);
    without(None);
    assert!(!chat.is_open());
    assert_eq!(chat.words(), "First, look at the tests.");
    window.show_machines(&fleet);
    window.flush();
    window.open(&agent_key());
    assert_eq!(view.composer_for_test().0, "First, look at the tests.");
    assert_eq!(view.attached().len(), 1);
    let sent = sent.borrow();
    assert!(
        !sent[prompts..]
            .iter()
            .any(|(_, command)| matches!(command, CommandBody::SendPrompt { .. })),
        "the person sends them"
    );
}

/// Shows the agent's chat over the session `s-theme` open in full.
fn chat_over_another_session() -> (MainWindow, Sent, SessionKey) {
    let (window, sent) = agent_line_window();
    let theme = SessionKey {
        session_id: SessionId::new("s-theme"),
        ..agent_key()
    };
    window.open(&theme);
    window.show_session_for_test();
    window.act("win.agent-chat");
    settle(Duration::from_millis(200));
    (window, sent, theme)
}

#[gtk::test]
fn a_request_takes_no_keyboard_across_the_agents_chat() {
    let (window, _, _) = chat_over_another_session();
    let chat = window.agent_chat();
    chat.focus();
    assert!(chat.has_focus());
    // The session behind asks: the next letters still go to the agent.
    for (id, body) in [
        ("s-theme", agent_approval(false)),
        ("s-theme", agent_approval(true)),
        ("s-theme", agent_question("q1", &["Yes", "No"])),
    ] {
        agent_events(&window, id, 60, vec![body]);
        settle(Duration::from_millis(100));
        assert!(chat.has_focus(), "{id}");
    }
    // The other way, the agent's does not take it from a session written to.
    let (window, _, _) = chat_over_another_session();
    window.session_view().focus();
    agent_events(&window, "s-agent", 30, vec![agent_approval(true)]);
    settle(Duration::from_millis(100));
    let chat = window.agent_chat();
    assert_eq!(chat.view().bottom_child().as_deref(), Some("request"));
    assert!(!chat.has_focus());
}

#[gtk::test]
fn an_approval_is_reviewed_in_the_chat() {
    let (window, _) = agent_line_window();
    agent_events(&window, "s-agent", 30, vec![agent_approval(false)]);
    assert_eq!(
        window.agent_line().texts(),
        ["J", "!", "Juniper", "Needs your approval", "Review"]
    );
    window.agent_line().click(Some("Review"));
    assert!(window.agent_chat().is_open());
    let view = window.agent_chat().view();
    assert_eq!(view.bottom_child().as_deref(), Some("request"));
}

#[gtk::test]
fn an_answer_refused_in_the_line_can_be_given_again() {
    let (window, _) = agent_line_window();
    let answers = Rc::new(std::cell::Cell::new(0));
    let count = Rc::clone(&answers);
    window.set_sender(Rc::new(move |_, command| {
        let answer = matches!(command, CommandBody::AnswerQuestion { .. });
        if answer {
            count.set(count.get() + 1);
        }
        Box::pin(async move {
            match answer {
                true => Err("the machine is away".to_owned()),
                false => Ok(CommandResult::Applied),
            }
        })
    }));
    agent_events(
        &window,
        "s-agent",
        30,
        vec![agent_question("q1", &["Publish", "Wait"])],
    );
    window.agent_line().click(Some("Publish"));
    settle(Duration::from_millis(100));
    assert!(has(&window.window_texts(), "the machine is away"));
    window.agent_line().click(Some("Publish"));
    settle(Duration::from_millis(50));
    assert_eq!(answers.get(), 2);
}

#[gtk::test]
fn a_prompt_to_the_agent_goes_with_the_person_from_its_chat_to_full() {
    let (window, _) = agent_line_window();
    window.pick_for_test(crate::lists::Section::Hub);
    window.act("win.agent-chat");
    let chat = window.agent_chat();
    let full = window.session_view();
    // An image that still loads arrives where the words went, and is waited for there.
    let arrives = Rc::new(std::cell::Cell::new(false));
    let arrived = Rc::clone(&arrives);
    chat.view().type_prompt("Look");
    chat.view().attach_loading(async move {
        while !arrived.get() {
            glib::timeout_future(Duration::from_millis(5)).await;
        }
        crate::images::tests::png(8, 8, 0xff00_00ff)
    });
    let (sender, held) = holding_sender();
    window.set_sender(sender);
    chat.click("Open in full");
    assert_eq!(full.prompt(), "Look");
    full.press_in_prompt(gdk::Key::Return);
    assert!(held.borrow().is_empty(), "it waits for its image");
    arrives.set(true);
    until("the prompt with its image", || held.borrow().len() == 1);
    assert_eq!(held.borrow()[0].images.len(), 1);
    assert!(chat.view().attached().is_empty());

    // Two sent from the chat and refused once it is closed come back in full, as typed.
    window.pick_for_test(crate::lists::Section::Hub);
    window.act("win.agent-chat");
    chat.view().activate("add-page");
    chat.view().submit("One.");
    chat.view().submit("Two.");
    until("both sent", || held.borrow().len() == 3);
    assert_eq!(held.borrow()[1].text, "One.\n\n(On screen in herder: Hub)");
    chat.click("Open in full");
    full.type_prompt("Since.");
    // The later one first: they still come back as they were sent, before what is new.
    for at in [2, 1] {
        let refusal = Err("the session is archived".to_owned());
        held.borrow()[at].reply.answer(refusal);
    }
    until("both back", || full.prompt() == "One.\n\nTwo.\n\nSince.");
    assert!(has(&window.window_texts(), "the session is archived"));
    // The page went with the chat, which closed.
    window.pick_for_test(crate::lists::Section::Hub);
    window.act("win.agent-chat");
    assert_eq!(chat.view().composer_for_test().2, None);
}

#[gtk::test]
fn a_prompt_goes_after_its_image_loaded_for_an_agent_that_moved() {
    let (window, _) = agent_line_window();
    window.act("win.agent-chat");
    let view = window.agent_chat().view().clone();
    view.type_prompt("Look");
    view.attach_loading(std::future::pending());
    // The agent carries on in another session: that image does not come there.
    let (mut fleet, _) = crate::screenshots::agent_fleet();
    for head in fleet.iter_mut().flat_map(|machine| &mut machine.sessions) {
        if head.personal_agent.is_some() {
            head.session_id = SessionId::new("s-agent-2");
        }
    }
    window.show_machines(&fleet);
    window.flush();
    let key = view.key().expect("the new session");
    assert_eq!(key.session_id.as_str(), "s-agent-2");
    assert_eq!(view.prompt(), "Look");
    let (sender, held) = holding_sender();
    window.set_sender(sender);
    view.press_in_prompt(gdk::Key::Return);
    until("the prompt sent", || held.borrow().len() == 1);
}

#[gtk::test]
fn the_next_request_in_the_chat_takes_the_keyboard_from_the_one_answered() {
    let (window, _, _) = chat_over_another_session();
    let both = ["q1", "q2"].map(|id| agent_question(id, &["Yes", "No"]));
    agent_events(&window, "s-agent", 30, both.to_vec());
    let chat = window.agent_chat();
    chat.focus();
    settle(Duration::from_millis(100));
    assert!(chat.has_focus());
    let answered = EventBody::QuestionAnswered {
        question_id: QuestionId::new("q1"),
        answer: Answer::Choice { index: 0 },
        answered_by: herder_protocol::Answerer::User,
    };
    agent_events(&window, "s-agent", 32, vec![answered]);
    settle(Duration::from_millis(100));
    assert_eq!(chat.view().bottom_child().as_deref(), Some("request"));
    assert!(chat.has_focus());
}

#[gtk::test]
fn the_agents_unsent_words_are_kept_until_they_go() {
    let (window, _) = agent_line_window();
    window.act("win.agent-chat");
    let chat = window.agent_chat();
    chat.view().type_prompt("Not yet");
    settle(Duration::from_millis(50));
    assert_eq!(window.kept_words(), "Not yet");
    window.press_escape();
    settle(Duration::from_millis(50));
    assert_eq!(window.kept_words(), "Not yet", "the chat closed");
    window.open(&agent_key());
    window.session_view().submit("Now");
    settle(Duration::from_millis(50));
    assert_eq!(window.kept_words(), "");
}

#[gtk::test]
fn what_the_device_keeps_of_the_agent_survives_a_launch() {
    use crate::agent_line::{Kept, Place};
    let dir = tempfile::tempdir().expect("a directory");
    let file = dir.path().join("herder-gtk").join("agent.ini");
    let mut kept = Kept::load(file.clone());
    assert!(kept.seen.is_none() && kept.words.is_empty());
    kept.seen = Some(herder_agent_line::Seen::met(SessionId::new("s"), 7));
    kept.words = "Two\nlines; = and signs".into();
    assert_eq!(kept.place, Place::default());
    kept.place = Place {
        right: 120,
        bottom: 34,
    };
    kept.save();
    let again = Kept::load(file);
    assert_eq!((again.seen, again.words), (kept.seen, kept.words));
    assert_eq!(again.place, kept.place);
}

#[gtk::test]
fn the_agents_chat_is_headed_by_its_name_and_all_machines() {
    let (window, _) = agent_window(true);
    let (_, key, update) = crate::screenshots::agent_chat(true);
    window.apply(&key, &update);
    window.open(&key);
    settle(Duration::from_millis(200));
    // A tiling desktop may have made the window narrow, where the header says its state instead.
    window.session_view().set_compact(false);
    let (texts, agent) = window.session_view().header_for_test();
    assert_eq!(
        texts[..3],
        ["J", "Juniper", "Your agent · All machines"].map(str::to_owned)
    );
    assert!(agent);
    // An ordinary session has neither.
    window.open(&SessionKey {
        host_id: HostId::new("h1"),
        session_id: SessionId::new("s-theme"),
    });
    settle(Duration::from_millis(200));
    let (texts, agent) = window.session_view().header_for_test();
    // Its state in words, then its machine: no chip.
    assert!(!agent && texts[1] == "Idle · box", "{texts:?}");
}

#[gtk::test]
fn someone_elses_agent_is_not_headed_as_ones_own() {
    let (window, _) = agent_window(true);
    let (mut fleet, key, update) = crate::screenshots::agent_chat(true);
    let head = &mut fleet[0].sessions[0];
    assert_eq!(head.session_id, key.session_id);
    head.personal_agent = Some(herder_protocol::PersonId::new("someone-else"));
    head.title = Some("Heron".into());
    window.show_machines(&fleet);
    window.apply(&key, &update);
    window.open(&key);
    settle(Duration::from_millis(200));
    let (texts, agent) = window.session_view().header_for_test();
    assert!(!agent, "{texts:?}");
    assert!(has(&texts, "Heron"), "{texts:?}");
    assert!(!has(&texts, "Your agent"), "{texts:?}");
}

#[gtk::test]
fn a_rename_on_another_device_asks_the_hub_again() {
    let (window, sent) = agent_window(true);
    let asks = || {
        let sent = sent.borrow();
        let asked = sent
            .iter()
            .filter(|(_, c)| matches!(c, CommandBody::GetPersonalAgent));
        asked.count()
    };
    let (mut fleet, key, _) = crate::screenshots::agent_chat(true);
    let before = asks();
    window.show_machines(&fleet);
    assert_eq!(asks(), before, "nothing changed");
    let head = fleet[0]
        .sessions
        .iter_mut()
        .find(|head| head.session_id == key.session_id);
    head.expect("the agent").title = Some("Heron".into());
    window.show_machines(&fleet);
    assert_eq!(asks(), before + 1);
}

#[gtk::test]
fn a_helper_is_a_card_in_its_agents_transcript_that_promotes_it() {
    let (window, sent) = agent_window(true);
    window.open(&SessionKey {
        host_id: HostId::new("h1"),
        session_id: SessionId::new("s-agent"),
    });
    settle(Duration::from_millis(200));
    let view = window.session_view();
    let texts = view.transcript_texts();
    assert!(has(&texts, "Fix the settings padding"), "{texts:?}");
    assert!(
        has(&texts, "Fixes the settings page's padding"),
        "{texts:?}"
    );
    sent.borrow_mut().clear();
    view.click_in_transcript("Promote");
    settle(Duration::from_millis(100));
    assert_eq!(
        *sent.borrow(),
        [(
            HostId::new("h1"),
            CommandBody::PromoteSession {
                session_id: SessionId::new("s-helper")
            }
        )]
    );
    view.click_in_transcript("Open");
    settle(Duration::from_millis(100));
    assert_eq!(
        window.session_view().key().map(|key| key.session_id),
        Some(SessionId::new("s-helper"))
    );
}

#[gtk::test]
fn the_hubs_page_names_the_agent() {
    let (window, sent) = agent_window(true);
    window.open_hub_for_test(&HostId::new("hub"));
    settle(Duration::from_millis(200));
    let texts = window.hub_page_texts();
    assert!(
        has(&texts, "Your agent's name (default: Collie)"),
        "{texts:?}"
    );
    assert!(texts.iter().any(|text| text == "Juniper"), "{texts:?}");
    // What every agent shares is on the Personal agent integration's page.
    assert!(!has(&texts, "Agent prompt"), "{texts:?}");
    sent.borrow_mut().clear();
    let page = window.hub_page_for_test().expect("the hub's page");
    let mut entries: Vec<adw::EntryRow> = Vec::new();
    crate::window::find_all_for_test(page.upcast_ref(), &mut entries);
    let name = entries
        .iter()
        .find(|entry| entry.title().starts_with("Your agent's name"))
        .expect("the name");
    // An empty name goes back to the hub's default.
    name.set_text("  ");
    name.emit_by_name::<()>("apply", &[]);
    settle(Duration::from_millis(100));
    assert!(
        sent.borrow().contains(&(
            HostId::new("hub"),
            CommandBody::SetPersonalAgentName { name: None }
        )),
        "{:?}",
        sent.borrow()
    );
}

/// The Personal agent's page, opened from its row of Integrations.
fn open_agent_page(window: &MainWindow) {
    window.pick_for_test(crate::lists::Section::Integrations);
    window.open_personal_agent_for_test();
    until("the page", || {
        settle(Duration::from_millis(10));
        has(
            &window.integrations_texts(),
            crate::personal_agent::MACHINES_CAPTION,
        )
    });
}

/// The switch of the Personal agent's page.
fn agent_switch(window: &MainWindow) -> adw::SwitchRow {
    window
        .integrations_row("Personal agent")
        .expect("the switch")
        .downcast()
        .expect("a switch")
}

#[gtk::test]
fn the_personal_agent_is_an_integration_owners_turn_on_with_its_247_machines() {
    let (window, sent) = agent_window(true);
    window.pick_for_test(crate::lists::Section::Integrations);
    until("the row", || {
        settle(Duration::from_millis(10));
        window
            .integrations_row("Personal agent")
            .is_some_and(|row| {
                let mut texts = Vec::new();
                crate::window::collect_labels_for_test(row.upcast_ref(), &mut texts);
                has(&texts, "Off") && has(&texts, "Set up")
            })
    });
    open_agent_page(&window);
    until("the hub's answer", || {
        settle(Duration::from_millis(10));
        window.integrations_row("box").is_some() && has(&window.integrations_texts(), AGENT_OFF)
    });
    let texts = window.integrations_texts();
    for wanted in [
        "Waiting",
        AGENT_OFF,
        "Agent prompt",
        crate::always_on::TITLE,
        crate::personal_agent::MACHINES_CAPTION,
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    let switch = agent_switch(&window);
    assert!(!switch.is_active() && switch.is_sensitive());

    sent.borrow_mut().clear();
    switch.set_active(true);
    until("on", || {
        settle(Duration::from_millis(10));
        !has(&window.integrations_texts(), AGENT_OFF)
    });
    assert!(sent.borrow().contains(&(
        HostId::new("hub"),
        CommandBody::SetPersonalAgentEnabled { enabled: true }
    )));
    assert!(agent_switch(&window).is_active());

    // The defaults are saved together.
    press(&window, "Save");
    until("the defaults", || {
        sent.borrow().iter().any(|(_, command)| {
            matches!(command, CommandBody::SetPersonalAgentDefaults { default_name, prompt }
                if default_name == "Collie" && prompt == "Merge once CI is green.")
        })
    });

    // A 24/7 machine opens its page.
    activate_jobs_row(&window, "box");
    settle(Duration::from_millis(50));
    assert_eq!(window.section_for_test(), crate::lists::Section::Hub);
}

#[gtk::test]
fn a_member_sees_the_personal_agent_without_changing_it() {
    let (window, sent) = agent_window(false);
    open_agent_page(&window);
    settle(Duration::from_millis(100));
    let page = window
        .integrations_page_for_test()
        .expect("the agent's page");
    let mut groups: Vec<adw::PreferencesGroup> = Vec::new();
    crate::window::find_all_for_test(page.upcast_ref(), &mut groups);
    let defaults = groups
        .iter()
        .find(|group| group.title() == "Every agent on this hub")
        .expect("the defaults");
    assert!(!defaults.is_visible());
    assert!(!agent_switch(&window).is_sensitive());
    // A machine tells only its owners whether it is marked 24/7.
    assert!(has(
        &window.integrations_texts(),
        crate::always_on::MEMBERS_ONLY
    ));
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|(_, command)| *command == CommandBody::GetHubWork)
    );
}

/// The addresses the app opened in the browser.
pub(crate) type Opened = Rc<RefCell<Vec<String>>>;

/// The window over `jobs_fleet` on Integrations, answering the hubs' tracker commands from the
/// fake trackers (`trackers::fixtures`), with both on at first: Basecamp connected, Jira with
/// a failed check and no project connection. Returns the commands it sent and the addresses it
/// opened.
pub(crate) fn trackers_window() -> (MainWindow, Sent, Opened) {
    use herder_protocol::{ConnectionMethod, ConnectionScope, Tracker, TrackerAuth};
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent: Sent = Rc::new(RefCell::new(Vec::new()));
    let opened: Opened = Rc::default();
    let log = Rc::clone(&sent);
    let trackers = Rc::new(RefCell::new(
        crate::trackers::TRACKERS.map(|t| crate::trackers::fixtures::integration(t, true)),
    ));
    let settings = Rc::new(RefCell::new(crate::trackers::fixtures::settings(
        &herder_protocol::ProjectId::new(crate::jobs::fixtures::PROJECT),
    )));
    window.set_sender(Rc::new(move |host_id: HostId, command| {
        let index = |tracker: Tracker| usize::from(tracker == Tracker::Jira);
        let integration = |tracker: Tracker| CommandResult::TrackerIntegration {
            integration: trackers.borrow()[index(tracker)].clone(),
        };
        let answer: Result<CommandResult, String> = match &command {
            CommandBody::GetTrackerIntegration { tracker } => Ok(integration(*tracker)),
            CommandBody::SetTrackerIntegration { tracker, enabled } => {
                trackers.borrow_mut()[index(*tracker)].enabled = *enabled;
                Ok(integration(*tracker))
            }
            CommandBody::ConnectTracker {
                tracker,
                auth: TrackerAuth::Oauth,
                ..
            } => Ok(CommandResult::TrackerAuthorize {
                url: format!(
                    "https://{}.example.com/authorize?state=s1",
                    tracker.as_str()
                ),
            }),
            CommandBody::ConnectTracker {
                tracker,
                scope: ConnectionScope::Project,
                auth: TrackerAuth::ApiToken { site, .. },
            } => {
                trackers.borrow_mut()[index(*tracker)].project_connection =
                    Some(crate::trackers::fixtures::connection(
                        "herder",
                        site,
                        ConnectionMethod::ApiToken,
                    ));
                Ok(integration(*tracker))
            }
            CommandBody::DisconnectTracker { tracker, scope } => {
                let mut all = trackers.borrow_mut();
                let one = &mut all[index(*tracker)];
                match scope {
                    ConnectionScope::Yours => one.your_connection = None,
                    ConnectionScope::Project => one.project_connection = None,
                }
                drop(all);
                Ok(integration(*tracker))
            }
            CommandBody::ListTrackerProjects { tracker } => Ok(CommandResult::TrackerProjects {
                projects: crate::trackers::fixtures::projects(*tracker),
            }),
            CommandBody::GetTaskSettings { .. } => Ok(CommandResult::TaskSettings {
                settings: settings.borrow().clone(),
            }),
            CommandBody::SetTaskSettings { settings: set } => {
                *settings.borrow_mut() = set.clone();
                Ok(CommandResult::TaskSettings {
                    settings: set.clone(),
                })
            }
            CommandBody::ListSecrets => Ok(CommandResult::Secrets {
                sets: Vec::new(),
                secrets: Vec::new(),
            }),
            CommandBody::CreateSecretSet { .. } | CommandBody::PutSecret { .. } => {
                Ok(CommandResult::Applied)
            }
            CommandBody::GetWebArtifacts => Ok(CommandResult::WebArtifacts {
                web_artifacts: Box::new(herder_protocol::WebArtifacts {
                    settings: herder_protocol::WebArtifactSettings {
                        enabled: true,
                        public_url: Some("https://hub.example.com".to_owned()),
                        ..Default::default()
                    },
                    deployment: false,
                    storage_keys: true,
                }),
            }),
            CommandBody::ListBots => Ok(CommandResult::Bots { bots: Vec::new() }),
            CommandBody::GetBotStatus => Ok(CommandResult::BotStatus { bots: Vec::new() }),
            _ => crate::jobs::fixtures::answer(&command).ok_or_else(|| "unsupported".to_owned()),
        };
        if !matches!(
            command,
            CommandBody::GetTrackerIntegration { .. }
                | CommandBody::ListBots
                | CommandBody::GetBotStatus
                | CommandBody::GetWebArtifacts
                | CommandBody::GetScheduledJobs
        ) {
            log.borrow_mut().push((host_id, command));
        }
        Box::pin(async move { answer })
    }));
    let urls = Rc::clone(&opened);
    window.set_open_url_for_test(Rc::new(move |url: &str| {
        urls.borrow_mut().push(url.to_owned());
    }));
    window.set_ops(Rc::new(FakeOps(Rc::default(), Rc::default())));
    window.show_machines(&jobs_fleet());
    window.pick_for_test(crate::lists::Section::Integrations);
    window.root().present();
    (window, sent, opened)
}

/// The commands `sent` holds, without their hosts.
fn commands(sent: &Sent) -> Vec<CommandBody> {
    sent.borrow().iter().map(|(_, c)| c.clone()).collect()
}

#[gtk::test]
fn basecamp_and_jira_are_rows_of_integrations_each_opening_its_hubs() {
    let (window, _, _) = trackers_window();
    until("the rows", || {
        settle(Duration::from_millis(10));
        window.integrations_row("Basecamp").is_some() && window.integrations_row("Jira").is_some()
    });
    until("how they stand", || {
        settle(Duration::from_millis(10));
        has(&window.integrations_texts(), "On for 2 hubs")
    });
    // Jira is no longer coming soon.
    let texts = window.integrations_texts();
    let soon = texts
        .iter()
        .skip_while(|t| *t != "Coming soon")
        .nth(1)
        .cloned()
        .unwrap_or_default();
    assert!(!soon.contains("Jira"), "{soon}");
    window
        .integrations_row("Basecamp")
        .expect("Basecamp's row")
        .emit_by_name::<()>("activated", &[]);
    until("the hubs", || {
        settle(Duration::from_millis(10));
        window.integrations_row("office-hub").is_some()
    });
    activate_jobs_row(&window, "home-hub");
    until("the page", || {
        settle(Duration::from_millis(10));
        has(&window.integrations_texts(), "Ada Admin")
    });
    let texts = window.integrations_texts();
    for wanted in [
        "On · on home-hub",
        "Your connection",
        "Project connection",
        "herder",
        "Acme · OAuth · since",
        "Disconnect",
        "OAuth app",
        "https://hub.example.com/trackers/callback",
        "Turn off",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
}

#[gtk::test]
fn an_owner_turns_a_tracker_off_and_on_and_disconnects() {
    use herder_protocol::{ConnectionScope, Tracker};
    let (window, sent, _) = trackers_window();
    window.open_tracker_for_test(&HostId::new("home-hub"), Tracker::Basecamp);
    until("the page", || {
        settle(Duration::from_millis(10));
        has(&window.integrations_texts(), "Ada Admin")
    });
    press(&window, "Turn off");
    until("the setup", || {
        settle(Duration::from_millis(10));
        has(&window.integrations_texts(), "Off on home-hub")
    });
    press(&window, "Turn on");
    until("the page again", || {
        settle(Duration::from_millis(10));
        has(&window.integrations_texts(), "Your connection")
    });
    // Your connection's Disconnect comes first.
    press(&window, "Disconnect");
    until("the connection gone", || {
        settle(Duration::from_millis(10));
        has(&window.integrations_texts(), "Not connected")
    });
    let sent = commands(&sent);
    assert!(sent.contains(&CommandBody::SetTrackerIntegration {
        tracker: Tracker::Basecamp,
        enabled: false
    }));
    assert!(sent.contains(&CommandBody::SetTrackerIntegration {
        tracker: Tracker::Basecamp,
        enabled: true
    }));
    assert!(sent.contains(&CommandBody::DisconnectTracker {
        tracker: Tracker::Basecamp,
        scope: ConnectionScope::Yours
    }));
}

#[gtk::test]
fn a_member_sees_a_tracker_but_connects_only_their_own_account() {
    use herder_protocol::Tracker;
    let (window, _, _) = trackers_window();
    window.open_tracker_for_test(&HostId::new("office-hub"), Tracker::Jira);
    until("the page", || {
        settle(Duration::from_millis(10));
        has(&window.integrations_texts(), "Project connection")
    });
    let texts = window.integrations_texts();
    assert!(has(&texts, "Only the hub’s owners connect it"), "{texts:?}");
    for hidden in ["Turn off", "Use an API token…", "OAuth app"] {
        assert!(!has(&texts, hidden), "{hidden} in {texts:?}");
    }
    assert!(has(&texts, "Connect…"), "{texts:?}");
}

#[gtk::test]
fn jira_shows_its_last_error_and_connects_with_oauth_in_the_browser() {
    use herder_protocol::{ConnectionScope, Tracker, TrackerAuth};
    let (window, sent, opened) = trackers_window();
    window.open_tracker_for_test(&HostId::new("home-hub"), Tracker::Jira);
    until("the page", || {
        settle(Duration::from_millis(10));
        has(&window.integrations_texts(), "Project connection")
    });
    let texts = window.integrations_texts();
    for wanted in [
        "On · No project connection · on home-hub",
        "The hub’s last check of Jira failed",
        "Jira answered 503 Service Unavailable",
        "read:jira-work",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    // Your connection's Connect comes first.
    press(&window, "Connect…");
    until("the browser", || {
        settle(Duration::from_millis(10));
        !opened.borrow().is_empty()
    });
    assert_eq!(
        opened.borrow().as_slice(),
        ["https://jira.example.com/authorize?state=s1"]
    );
    until("the note", || {
        settle(Duration::from_millis(10));
        has(&window.integrations_texts(), "Finish in your browser")
    });
    assert!(commands(&sent).contains(&CommandBody::ConnectTracker {
        tracker: Tracker::Jira,
        scope: ConnectionScope::Yours,
        auth: TrackerAuth::Oauth,
    }));
}

/// Clicks `dialog`'s own button for a response: libadwaita closes a dialog that can close
/// before it says which response it was, which emitting `response` skips.
fn click_response(dialog: &adw::AlertDialog, label: &str) {
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(dialog.upcast_ref(), &mut buttons);
    buttons
        .iter()
        .find(|button| button.label().as_deref() == Some(label))
        .unwrap_or_else(|| panic!("a {label} button"))
        .emit_clicked();
}

/// Set once `dialog` closes.
fn closes(dialog: &adw::AlertDialog) -> Rc<std::cell::Cell<bool>> {
    let closed = Rc::new(std::cell::Cell::new(false));
    let told = Rc::clone(&closed);
    dialog.connect_closed(move |_| told.set(true));
    closed
}

/// A bot whose tokens can't be saved keeps the Add bot dialog open with the reason (#1535);
/// one that is saved closes it.
#[gtk::test]
fn add_bot_stays_open_until_the_bot_is_saved() {
    use herder_protocol::LinkedHub;
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent: Sent = Rc::default();
    let log = Rc::clone(&sent);
    let linked = Rc::new(std::cell::Cell::new(false));
    let is_linked = Rc::clone(&linked);
    let stuck = Rc::new(std::cell::Cell::new(true));
    let is_stuck = Rc::clone(&stuck);
    // One more for each command still waiting for its answer.
    let waiting = Rc::new(());
    let waits = Rc::clone(&waiting);
    window.set_sender(Rc::new(move |host_id: HostId, command: CommandBody| {
        log.borrow_mut().push((host_id, command.clone()));
        let (linked, stuck) = (is_linked.get(), Rc::clone(&is_stuck));
        let wait = Rc::clone(&waits);
        Box::pin(async move {
            Ok(match command {
                CommandBody::ListBots => CommandResult::Bots { bots: Vec::new() },
                CommandBody::GetHubLink => CommandResult::HubLink {
                    is_hub: false,
                    hub: linked.then(|| {
                        serde_json::from_value::<LinkedHub>(serde_json::json!({
                            "address": "hub:7447", "fingerprint": "cd".repeat(32),
                            "backup": true, "secrets": true,
                        }))
                        .expect("a hub link")
                    }),
                    volume: None,
                    local_hub: false,
                },
                CommandBody::ListSecrets => CommandResult::Secrets {
                    sets: Vec::new(),
                    secrets: Vec::new(),
                },
                // The hub went away: its answer comes whenever it is back.
                CommandBody::GrantSecretSet { .. } => {
                    let _wait = wait;
                    while stuck.get() {
                        glib::timeout_future(Duration::from_millis(5)).await;
                    }
                    CommandResult::Applied
                }
                _ => CommandResult::Applied,
            })
        })
    }));
    let studio = crate::lists::tests::machine("studio", "studio", Vec::new());
    let mut hub = crate::lists::tests::machine("hub", "hub", Vec::new());
    hub.fingerprint = "cd".repeat(32);
    window.show_machines(&[studio, hub]);
    window.pick_for_test(crate::lists::Section::Integrations);
    window.root().present();
    settle(Duration::from_millis(50));
    let open = || {
        press_set_up_on(&window, "Telegram");
        settle(Duration::from_millis(50));
        let dialog = window.dialog();
        entry(&dialog, "Name, as the chat shows it").set_text("ops");
        entry(&dialog, "Bot token").set_text("123:abc");
        let closed = closes(&dialog);
        (dialog, closed)
    };

    let (dialog, closed) = open();
    click_response(&dialog, "Add bot");
    until("why not", || {
        has(
            &dialog_texts(dialog.upcast_ref()),
            "The machine is linked to no hub",
        )
    });
    assert!(!closed.get(), "closed over its error");
    click_response(&dialog, "Cancel");
    until("the dialog closed", || closed.get());

    // Escape closes it too.
    let (dialog, closed) = open();
    settle(Duration::from_millis(50));
    dialog.close();
    until("the dialog closed", || closed.get());

    // So does Cancel while a save waits for a hub that went away.
    linked.set(true);
    let (dialog, closed) = open();
    click_response(&dialog, "Add bot");
    until("the save under way", || {
        sent.borrow()
            .iter()
            .any(|(_, command)| matches!(command, CommandBody::GrantSecretSet { .. }))
    });
    click_response(&dialog, "Cancel");
    until("the dialog closed", || closed.get());

    until("the command waiting dropped", || {
        Rc::strong_count(&waiting) == 2
    });
    stuck.set(false);
    settle(Duration::from_millis(100));
    let put = |(host, command): &(HostId, CommandBody)| {
        host.as_str() == "studio"
            && matches!(command, CommandBody::PutBot { bot } if bot.name == "ops")
    };
    assert!(!sent.borrow().iter().any(put), "saved after Cancel");
    let (dialog, closed) = open();
    click_response(&dialog, "Add bot");
    until("the dialog closed", || closed.get());
    assert!(sent.borrow().iter().any(put));
}

/// An API token Jira's form can't send keeps the dialog open, to fill in what is missing.
#[gtk::test]
fn the_api_token_dialog_stays_open_while_a_field_is_missing() {
    let (window, sent, _) = trackers_window();
    window.open_tracker_for_test(&HostId::new("home-hub"), herder_protocol::Tracker::Jira);
    until("the page", || {
        has(&window.integrations_texts(), "Use an API token…")
    });
    press(&window, "Use an API token…");
    settle(Duration::from_millis(100));
    let dialog = window.dialog();
    let closed = closes(&dialog);
    entry(&dialog, "API token").set_text("ATATT-secret");
    click_response(&dialog, "Connect");
    settle(Duration::from_millis(50));
    assert!(!closed.get(), "closed over its error");
    assert!(has(
        &dialog_texts(dialog.upcast_ref()),
        "Give the site, the email and the token."
    ));
    entry(&dialog, "Site, such as example.atlassian.net").set_text("acme.atlassian.net");
    entry(&dialog, "The herder account’s email").set_text("herder@acme.example");
    click_response(&dialog, "Connect");
    until("the dialog closed", || closed.get());
    assert!(
        commands(&sent)
            .iter()
            .any(|command| matches!(command, CommandBody::ConnectTracker { .. }))
    );
}

#[gtk::test]
fn a_jira_api_token_goes_to_the_hub_as_a_secret_then_is_named() {
    use herder_protocol::{ConnectionScope, SecretRef, Tracker, TrackerAuth};
    let (window, sent, _) = trackers_window();
    window.open_tracker_for_test(&HostId::new("home-hub"), Tracker::Jira);
    until("the page", || {
        settle(Duration::from_millis(10));
        has(&window.integrations_texts(), "Use an API token…")
    });
    press(&window, "Use an API token…");
    settle(Duration::from_millis(100));
    let dialog = window.dialog();
    let mut entries: Vec<adw::EntryRow> = Vec::new();
    crate::window::find_all_for_test(dialog.upcast_ref(), &mut entries);
    for (title, text) in [
        ("Site, such as example.atlassian.net", "acme.atlassian.net"),
        ("The herder account’s email", "herder@acme.example"),
        ("API token", "ATATT-secret"),
    ] {
        entries
            .iter()
            .find(|row| row.title() == title)
            .unwrap_or_else(|| panic!("the {title} row"))
            .set_text(text);
    }
    dialog.emit_by_name_with_details::<()>(
        "response",
        glib::Quark::from_str("connect"),
        &[&"connect"],
    );
    until("the connection", || {
        settle(Duration::from_millis(10));
        has(
            &window.integrations_texts(),
            "acme.atlassian.net · API token",
        )
    });
    let sent = commands(&sent);
    let put = sent
        .iter()
        .position(|c| {
            matches!(c, CommandBody::PutSecret { set, name, value, .. }
                if set == "trackers" && name == "JIRA_API_TOKEN" && value.expose() == "ATATT-secret")
        })
        .expect("the token put on the hub");
    let connect = sent
        .iter()
        .position(|c| {
            c == &CommandBody::ConnectTracker {
                tracker: Tracker::Jira,
                scope: ConnectionScope::Project,
                auth: TrackerAuth::ApiToken {
                    site: "acme.atlassian.net".to_owned(),
                    email: "herder@acme.example".to_owned(),
                    secret: SecretRef {
                        set: Some("trackers".to_owned()),
                        name: "JIRA_API_TOKEN".to_owned(),
                    },
                },
            }
        })
        .expect("the token named");
    assert!(put < connect);
    // The token itself never travels in a tracker command.
    assert!(!format!("{sent:?}").contains("ATATT-secret\" }"));
}

#[gtk::test]
fn the_oauth_apps_id_and_secret_go_to_the_trackers_set() {
    use herder_protocol::Tracker;
    let (window, sent, _) = trackers_window();
    window.open_tracker_for_test(&HostId::new("home-hub"), Tracker::Basecamp);
    until("the guide", || {
        settle(Duration::from_millis(10));
        has(&window.integrations_texts(), "launchpad.37signals.com")
    });
    let page = window.integrations_page_for_test().expect("the page");
    let mut entries: Vec<adw::EntryRow> = Vec::new();
    crate::window::find_all_for_test(page.upcast_ref(), &mut entries);
    for (title, text) in [("Client id", "abc123"), ("Client secret", "s3cret")] {
        entries
            .iter()
            .find(|row| row.title() == title)
            .unwrap_or_else(|| panic!("the {title} row"))
            .set_text(text);
    }
    press(&window, "Save");
    until("both saved", || {
        settle(Duration::from_millis(10));
        commands(&sent)
            .iter()
            .filter(|c| matches!(c, CommandBody::PutSecret { .. }))
            .count()
            == 2
    });
    let sent = commands(&sent);
    assert!(sent.contains(&CommandBody::CreateSecretSet {
        set: "trackers".to_owned(),
        assertion: None
    }));
    for (wanted, value) in [
        ("BASECAMP_CLIENT_ID", "abc123"),
        ("BASECAMP_CLIENT_SECRET", "s3cret"),
    ] {
        assert!(
            sent.iter().any(
                |c| matches!(c, CommandBody::PutSecret { set, name, value: v, .. }
                if set == "trackers" && name == wanted && v.expose() == value)
            ),
            "{wanted}"
        );
    }
}

/// The project `herder`'s settings, then its tasks on `home-hub`, as their rows open them.
fn open_project_tasks(window: &MainWindow) {
    window.pick_for_test(crate::lists::Section::Project(
        herder_protocol::ProjectId::new(crate::jobs::fixtures::PROJECT),
    ));
    let settings = window.open_project_settings_for_test();
    let row = settings
        .rows()
        .into_iter()
        .filter_map(|row| row.downcast::<adw::ActionRow>().ok())
        .find(|row| {
            row.title() == "Sources, prompt and how they run"
                && row.subtitle().as_deref() == Some("On home-hub")
        })
        .expect("the tasks row on home-hub");
    row.emit_by_name::<()>("activated", &[]);
}

/// Presses the button `label` of the open tasks.
fn press_in_tasks(window: &MainWindow, label: &str) {
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut buttons);
    buttons
        .iter()
        .rfind(|b| b.label().as_deref() == Some(label))
        .unwrap_or_else(|| panic!("a {label} button"))
        .emit_clicked();
}

#[gtk::test]
fn a_projects_tasks_show_its_sources_and_send_each_change() {
    let (window, sent, _) = trackers_window();
    open_project_tasks(&window);
    until("the sources", || {
        settle(Duration::from_millis(10));
        has(&window.window_texts(), "Basecamp · Website")
    });
    let texts = window.window_texts();
    for wanted in [
        "Tasks · herder",
        "To-dos assigned to herder in Bugs",
        "Jira · Web platform",
        "labels = agent",
        "At once",
        "Permission",
        "Start tasks on their own",
        "opens a pull request, for every task",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    // Automatic pickup starts off, and turning it on is sent.
    let mut switches: Vec<adw::SwitchRow> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut switches);
    let pickup = switches
        .iter()
        .find(|row| row.title() == "Start tasks on their own")
        .expect("the automatic pickup switch");
    assert!(!pickup.is_active());
    pickup.set_active(true);
    until("pickup turned on", || {
        settle(Duration::from_millis(10));
        commands(&sent)
            .iter()
            .any(|c| matches!(c, CommandBody::SetTaskSettings { settings } if settings.auto_pickup))
    });
    // The page is drawn again from the hub's answer.
    until("the page drawn again", || {
        settle(Duration::from_millis(10));
        let mut switches: Vec<adw::SwitchRow> = Vec::new();
        crate::window::find_all_for_test(window.root().upcast_ref(), &mut switches);
        switches
            .iter()
            .any(|row| row.title() == "Start tasks on their own" && row.is_active())
    });
    // The prompt starts as the hub's default.
    let mut views: Vec<gtk::TextView> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut views);
    assert!(views.iter().any(|view| {
        let buffer = view.buffer();
        buffer.text(&buffer.start_iter(), &buffer.end_iter(), false)
            == herder_protocol::DEFAULT_TASK_TEMPLATE
    }));
    let mut spins: Vec<adw::SpinRow> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut spins);
    spins.last().expect("At once").set_value(4.0);
    until("the change", || {
        settle(Duration::from_millis(10));
        commands(&sent).iter().any(
            |c| matches!(c, CommandBody::SetTaskSettings { settings } if settings.at_once == 4),
        )
    });
}

/// The text view of the open tasks' prompt.
fn task_prompt(window: &MainWindow) -> gtk::TextBuffer {
    let mut views: Vec<gtk::TextView> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut views);
    views.last().expect("the prompt").buffer()
}

fn buffer_text(buffer: &gtk::TextBuffer) -> String {
    buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), false)
        .to_string()
}

/// The Model row of the open tasks.
fn task_model(window: &MainWindow) -> adw::EntryRow {
    let mut rows: Vec<adw::EntryRow> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut rows);
    rows.into_iter()
        .find(|row| row.title().starts_with("Model"))
        .expect("the Model row")
}

/// Applies the Model row, as Enter in it does when it has an Apply button.
fn apply_model(window: &MainWindow) {
    task_model(window)
        .delegate()
        .and_downcast::<gtk::Text>()
        .expect("the row's text")
        .emit_activate();
}

/// Changes At once on the open tasks, and waits for the page drawn from the hub's answer.
fn change_at_once(window: &MainWindow, value: f64) {
    let shown = task_prompt(window);
    let mut spins: Vec<adw::SpinRow> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut spins);
    spins.last().expect("At once").set_value(value);
    until("the page drawn again", || {
        settle(Duration::from_millis(10));
        task_prompt(window) != shown
    });
}

#[gtk::test]
fn a_projects_tasks_keep_typed_text_until_it_is_saved() {
    let (window, sent, _) = trackers_window();
    open_project_tasks(&window);
    until("the sources", || {
        settle(Duration::from_millis(10));
        has(&window.window_texts(), "Basecamp · Website")
    });
    task_prompt(&window).set_text("Fix {title}");
    task_model(&window).set_text("opus");
    change_at_once(&window, 4.0);
    assert_eq!(buffer_text(&task_prompt(&window)), "Fix {title}");
    assert_eq!(task_model(&window).text(), "opus");

    // Each is still there to save, and saving one keeps the other.
    let shown = task_prompt(&window);
    apply_model(&window);
    until("the model saved", || {
        settle(Duration::from_millis(10));
        task_prompt(&window) != shown
    });
    let saved = |sent: &Sent| {
        commands(sent)
            .into_iter()
            .rev()
            .find_map(|c| match c {
                CommandBody::SetTaskSettings { settings } => Some(settings),
                _ => None,
            })
            .expect("a change sent")
    };
    assert_eq!(saved(&sent).model.as_deref(), Some("opus"));
    assert_eq!(saved(&sent).template, None);
    assert_eq!(buffer_text(&task_prompt(&window)), "Fix {title}");
    press_in_tasks(&window, "Save");
    until("the prompt saved", || {
        settle(Duration::from_millis(10));
        has(&window.window_texts(), "Use the default")
    });
    assert_eq!(saved(&sent).template.as_deref(), Some("Fix {title}"));

    // The default drops what is typed over it.
    task_prompt(&window).set_text("Never mind");
    press_in_tasks(&window, "Use the default");
    until("the default", || {
        settle(Duration::from_millis(10));
        buffer_text(&task_prompt(&window)) == herder_protocol::DEFAULT_TASK_TEMPLATE
    });
}

#[gtk::test]
fn a_projects_tasks_keep_typed_text_the_hub_refuses() {
    let (window, _, _) = trackers_window();
    let gone = Rc::new(Cell::new(false));
    let unread = Rc::clone(&gone);
    window.set_sender(Rc::new(move |_, command| {
        let answer = match command {
            CommandBody::GetTaskSettings { .. } if unread.get() => Err("no connection".to_owned()),
            CommandBody::GetTaskSettings { project_id } => Ok(CommandResult::TaskSettings {
                settings: herder_protocol::ProjectTaskSettings {
                    template: Some("The saved one".to_owned()),
                    ..crate::trackers::fixtures::settings(&project_id)
                },
            }),
            CommandBody::SetTaskSettings { .. } => Err("the hub is read-only".to_owned()),
            _ => Err("unsupported".to_owned()),
        };
        Box::pin(async move { answer })
    }));
    open_project_tasks(&window);
    until("the sources", || {
        settle(Duration::from_millis(10));
        has(&window.window_texts(), "Basecamp · Website")
    });
    task_prompt(&window).set_text("Fix {title}");
    task_model(&window).set_text("opus");
    let refuse = |change: &dyn Fn()| {
        let shown = task_prompt(&window);
        change();
        until("the refusal", || {
            settle(Duration::from_millis(10));
            task_prompt(&window) != shown && has(&window.window_texts(), "the hub is read-only")
        });
        // Past the settings read again after it.
        settle(Duration::from_millis(50));
        assert_eq!(buffer_text(&task_prompt(&window)), "Fix {title}");
        assert_eq!(task_model(&window).text(), "opus");
    };
    refuse(&|| press_in_tasks(&window, "Save"));
    refuse(&|| apply_model(&window));
    refuse(&|| press_in_tasks(&window, "Use the default"));
    // Nor is it lost when the settings cannot be read again either.
    gone.set(true);
    refuse(&|| press_in_tasks(&window, "Save"));
}

#[gtk::test]
fn a_projects_tasks_keep_a_prompt_saved_just_before_another_change() {
    let (window, _, _) = trackers_window();
    let held: Rc<RefCell<Vec<(herder_protocol::ProjectTaskSettings, DeferredReply)>>> =
        Rc::default();
    let log = Rc::clone(&held);
    window.set_sender(Rc::new(move |_, command| -> crate::session_view::Reply {
        let answer = match command {
            CommandBody::GetTaskSettings { project_id } => Ok(CommandResult::TaskSettings {
                settings: crate::trackers::fixtures::settings(&project_id),
            }),
            CommandBody::SetTaskSettings { settings } => {
                let reply = DeferredReply::new();
                log.borrow_mut().push((settings, reply.clone()));
                return Box::pin(reply);
            }
            _ => Err("unsupported".to_owned()),
        };
        Box::pin(async move { answer })
    }));
    open_project_tasks(&window);
    until("the sources", || {
        settle(Duration::from_millis(10));
        has(&window.window_texts(), "Basecamp · Website")
    });
    task_prompt(&window).set_text("Fix {title}");
    press_in_tasks(&window, "Save");
    let mut spins: Vec<adw::SpinRow> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut spins);
    spins.last().expect("At once").set_value(4.0);
    until("both sent", || {
        settle(Duration::from_millis(10));
        held.borrow().len() == 2
    });
    assert_eq!(held.borrow()[1].0.template.as_deref(), Some("Fix {title}"));
    // Typed since, so the save's answer does not take it.
    task_prompt(&window).set_text("Fix {title} well");
    let answer = |index: usize| {
        let (settings, reply) = held.borrow()[index].clone();
        reply.answer(Ok(CommandResult::TaskSettings { settings }));
        settle(Duration::from_millis(50));
    };
    answer(0);
    assert_eq!(buffer_text(&task_prompt(&window)), "Fix {title} well");
    // The first answer is older than the second change: a third one keeps that.
    task_model(&window).emit_by_name::<()>("apply", &[]);
    settle(Duration::from_millis(50));
    assert_eq!(held.borrow()[2].0.at_once, 4);
    answer(1);
    answer(2);
    assert_eq!(buffer_text(&task_prompt(&window)), "Fix {title} well");
}

#[gtk::test]
fn a_projects_tasks_build_on_the_latest_change_sent() {
    let (window, _, _) = trackers_window();
    let mut fleet = jobs_fleet();
    fleet[0].accounts = serde_json::from_value(serde_json::json!([
        { "account_id": "acc-1", "provider": "claude", "label": "Work", "usage": [] },
    ]))
    .expect("an account");
    window.show_machines(&fleet);
    let held: Rc<RefCell<Vec<(CommandBody, DeferredReply)>>> = Rc::default();
    let log = Rc::clone(&held);
    window.set_sender(Rc::new(move |_, command| -> crate::session_view::Reply {
        let reply = DeferredReply::new();
        if matches!(
            command,
            CommandBody::GetTaskSettings { .. } | CommandBody::SetTaskSettings { .. }
        ) {
            log.borrow_mut().push((command, reply.clone()));
        } else {
            reply.answer(Err("unsupported".to_owned()));
        }
        Box::pin(reply)
    }));
    open_project_tasks(&window);
    settle(Duration::from_millis(50));
    let answer = |index: usize, why: Option<&str>| {
        let (command, reply) = held.borrow()[index].clone();
        let settings = match command {
            CommandBody::GetTaskSettings { project_id } => {
                crate::trackers::fixtures::settings(&project_id)
            }
            CommandBody::SetTaskSettings { settings } => settings,
            other => panic!("held {other:?}"),
        };
        reply.answer(match why {
            Some(why) => Err(why.to_owned()),
            None => Ok(CommandResult::TaskSettings { settings }),
        });
        settle(Duration::from_millis(50));
    };
    let sent = |index: usize| match &held.borrow()[index].0 {
        CommandBody::SetTaskSettings { settings } => settings.clone(),
        other => panic!("sent {other:?}"),
    };
    let at_once = |value: f64| {
        let mut spins: Vec<adw::SpinRow> = Vec::new();
        crate::window::find_all_for_test(window.root().upcast_ref(), &mut spins);
        spins.last().expect("At once").set_value(value);
        settle(Duration::from_millis(50));
    };
    let pick = |title: &str, index: u32| {
        let mut rows: Vec<adw::ComboRow> = Vec::new();
        crate::window::find_all_for_test(window.root().upcast_ref(), &mut rows);
        rows.iter()
            .rfind(|row| row.title() == title)
            .unwrap_or_else(|| panic!("the {title} row"))
            .set_selected(index);
        settle(Duration::from_millis(50));
    };
    answer(0, None);

    // A refusal reads the settings again; a change sent before they come is newer.
    at_once(4.0);
    answer(1, Some("the hub is read-only"));
    assert!(matches!(
        held.borrow()[2].0,
        CommandBody::GetTaskSettings { .. }
    ));
    at_once(5.0);
    answer(2, None);
    pick("Permission", 0);
    assert_eq!(sent(4).at_once, 5);
    answer(3, None);
    answer(4, None);

    // An account picked before the page lists the new provider's keeps its own.
    pick("Provider", 2);
    pick("Account", 1);
    assert_eq!(sent(5).provider, Some(herder_protocol::Provider::Codex));
    assert_eq!(sent(6).account_id, Some(AccountId::new("acc-1")));
    assert_eq!(sent(6).provider, None);
}

#[gtk::test]
fn a_source_is_picked_from_the_trackers_projects() {
    let (window, sent, _) = trackers_window();
    open_project_tasks(&window);
    until("the sources", || {
        settle(Duration::from_millis(10));
        has(&window.window_texts(), "Add source…")
    });
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut buttons);
    buttons
        .iter()
        .rfind(|b| b.label().as_deref() == Some("Add source…"))
        .expect("Add source")
        .emit_clicked();
    settle(Duration::from_millis(100));
    // Website is taken already: only Mobile app is offered.
    let dialog = window.dialog();
    until("the projects", || {
        settle(Duration::from_millis(10));
        let mut combos: Vec<adw::ComboRow> = Vec::new();
        crate::window::find_all_for_test(dialog.upcast_ref(), &mut combos);
        combos
            .iter()
            .find(|row| row.title() == "Project")
            .and_then(|row| row.model())
            .is_some_and(|model| model.n_items() == 1)
    });
    dialog.emit_by_name_with_details::<()>("response", glib::Quark::from_str("add"), &[&"add"]);
    until("the source sent", || {
        settle(Duration::from_millis(10));
        commands(&sent).iter().any(|c| {
            matches!(c, CommandBody::SetTaskSettings { settings }
            if settings.sources.len() == 3
                && settings.sources[2].tracker_project == "2085958500"
                && settings.sources[2].filter.is_none())
        })
    });
    assert!(commands(&sent).contains(&CommandBody::ListTrackerProjects {
        tracker: herder_protocol::Tracker::Basecamp
    }));
}

#[gtk::test]
fn add_source_takes_only_the_selected_trackers_projects() {
    use herder_protocol::Tracker;
    let (window, _, _) = trackers_window();
    let asked: Rc<RefCell<Vec<(Tracker, DeferredReply)>>> = Rc::default();
    let log = Rc::clone(&asked);
    window.set_sender(Rc::new(move |_, command| -> crate::session_view::Reply {
        let answer = match command {
            CommandBody::ListTrackerProjects { tracker } => {
                let reply = DeferredReply::new();
                log.borrow_mut().push((tracker, reply.clone()));
                return Box::pin(reply);
            }
            CommandBody::GetTaskSettings { project_id } => Ok(CommandResult::TaskSettings {
                settings: herder_protocol::ProjectTaskSettings::new(project_id),
            }),
            _ => Err("unsupported".to_owned()),
        };
        Box::pin(async move { answer })
    }));
    open_project_tasks(&window);
    until("the sources", || {
        settle(Duration::from_millis(10));
        has(&window.window_texts(), "Add source…")
    });
    press_in_tasks(&window, "Add source…");
    settle(Duration::from_millis(100));
    let dialog = window.dialog();
    let combo = |title: &str| {
        let mut combos: Vec<adw::ComboRow> = Vec::new();
        crate::window::find_all_for_test(dialog.upcast_ref(), &mut combos);
        combos
            .into_iter()
            .find(|row| row.title() == title)
            .unwrap_or_else(|| panic!("the {title} row"))
    };
    let offered = || combo("Project").model().map_or(0, |model| model.n_items());
    let answer = |index: usize, reply: Result<Tracker, &str>| {
        asked.borrow()[index].1.answer(
            reply
                .map(|tracker| CommandResult::TrackerProjects {
                    projects: crate::trackers::fixtures::projects(tracker),
                })
                .map_err(str::to_owned),
        );
        settle(Duration::from_millis(50));
    };

    // Jira is picked before Basecamp answers: that answer is not Jira's.
    combo("Tracker").set_selected(1);
    until("both asked", || {
        settle(Duration::from_millis(10));
        asked.borrow().len() == 2
    });
    assert_eq!(asked.borrow()[1].0, Tracker::Jira);
    answer(0, Ok(Tracker::Basecamp));
    assert_eq!(offered(), 0);
    assert!(!dialog.is_response_enabled("add"));
    // Jira's own listing fails: there is nothing to add.
    answer(1, Err("Jira did not answer"));
    assert_eq!(offered(), 0);
    assert!(!dialog.is_response_enabled("add"));

    // Back on Basecamp, its projects fill the form; on Jira again, a failure leaves none.
    combo("Tracker").set_selected(0);
    settle(Duration::from_millis(50));
    answer(2, Ok(Tracker::Basecamp));
    assert_eq!(offered(), 2);
    assert!(dialog.is_response_enabled("add"));
    combo("Tracker").set_selected(1);
    settle(Duration::from_millis(50));
    answer(3, Err("Jira did not answer"));
    assert_eq!(offered(), 0);
    assert!(!dialog.is_response_enabled("add"));
}

/// The machines of Tasks' board: `jobs_fleet`, with devbox also holding the made-up
/// trip-planner, and the sessions the fixtures' tasks name, two of them running.
pub(crate) fn board_fleet(role: herder_protocol::Role) -> Vec<herder_client_core::Machine> {
    use crate::lists::tests::head;
    use crate::task_board::fixtures::TRIP;
    let mut machines = jobs_fleet();
    for machine in &mut machines {
        if machine.name == "home-hub" {
            machine.role = Some(role);
        }
        if machine.name == "devbox" {
            machine.projects.push(
                serde_json::from_value(serde_json::json!({
                    "project_id": TRIP, "name": "trip-planner",
                    "paths": ["/home/me/trip-planner"],
                }))
                .expect("a project"),
            );
            let running = |id: &str, project: Option<&str>| herder_protocol::SessionHead {
                status: herder_protocol::SessionStatus::Running,
                ..head(id, project)
            };
            machine.sessions = vec![
                head("s-r5", Some(crate::jobs::fixtures::PROJECT)),
                head("s-worker", Some(TRIP)),
                running("s-pins", Some(TRIP)),
                running("s-checker", None),
            ];
        }
    }
    machines
}

/// The window on Tasks over `board_fleet`, home-hub (with `role`) listing the board's
/// fixtures: the person's native tasks, two new tracker items and trip-planner's areas, and
/// office-hub none. It answers each change as a hub would. Returns the changes it sent, and
/// the addresses it opened.
pub(crate) fn board_window_as(role: herder_protocol::Role) -> (MainWindow, Sent, Opened) {
    use crate::task_board::fixtures;
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent: Sent = Rc::new(RefCell::new(Vec::new()));
    let opened: Opened = Rc::default();
    let log = Rc::clone(&sent);
    let ledger = Rc::new(RefCell::new(fixtures::entries()));
    let items = Rc::new(RefCell::new(fixtures::items()));
    let areas = Rc::new(RefCell::new(fixtures::trip_areas()));
    window.set_sender(Rc::new(move |host_id: HostId, command| {
        let home = host_id.as_str() == fixtures::HUB;
        let answer: Result<CommandResult, String> = match &command {
            CommandBody::ListLedger => Ok(CommandResult::Ledger {
                entries: if home {
                    ledger.borrow().clone()
                } else {
                    Vec::new()
                },
            }),
            CommandBody::ListTasks => Ok(CommandResult::Tasks {
                tasks: if home {
                    items.borrow().clone()
                } else {
                    Vec::new()
                },
            }),
            CommandBody::ListProjectAreas { project_id } => Ok(CommandResult::ProjectAreas {
                project_id: project_id.clone(),
                areas: if home && project_id.as_str() == fixtures::TRIP {
                    areas.borrow().clone()
                } else {
                    Vec::new()
                },
            }),
            CommandBody::ChangeProjectArea { project_id, change } => {
                use herder_protocol::ProjectAreaChange as C;
                let mut all = areas.borrow_mut();
                match change {
                    C::Add { name } => all.push(fixtures::area(
                        &format!("a-{}", name.to_lowercase()),
                        name,
                        false,
                        Vec::new(),
                    )),
                    C::Move { area_id, position } => {
                        let at = all
                            .iter()
                            .position(|a| &a.area_id == area_id)
                            .expect("an area");
                        let area = all.remove(at);
                        all.insert(*position as usize, area);
                    }
                    C::SetDefault { area_id } => {
                        for area in all.iter_mut() {
                            area.default = &area.area_id == area_id;
                        }
                    }
                    C::Archive { area_id } => {
                        if let Some(area) = all.iter_mut().find(|a| &a.area_id == area_id) {
                            area.archived = true;
                        }
                    }
                    C::Rename { area_id, name } => {
                        if let Some(area) = all.iter_mut().find(|a| &a.area_id == area_id) {
                            area.name = name.clone();
                        }
                    }
                    C::SetLinks { area_id, links } => {
                        if let Some(area) = all.iter_mut().find(|a| &a.area_id == area_id) {
                            area.links = links.clone();
                        }
                    }
                    C::Restore { .. } => {}
                }
                Ok(CommandResult::ProjectAreas {
                    project_id: project_id.clone(),
                    areas: all.clone(),
                })
            }
            CommandBody::StartTask { task_id, .. } => {
                let mut all = items.borrow_mut();
                let task = all
                    .iter_mut()
                    .find(|t| &t.task.task_id == task_id)
                    .expect("a listed item");
                task.state = herder_protocol::TaskState::Queued;
                Ok(CommandResult::Task { task: task.clone() })
            }
            CommandBody::ReplyToTask { entry_id, .. }
            | CommandBody::PutLedgerEntry {
                entry_id: Some(entry_id),
                ..
            } => {
                let mut all = ledger.borrow_mut();
                let entry = all
                    .iter_mut()
                    .find(|e| &e.entry_id == entry_id)
                    .expect("a listed task");
                if let CommandBody::PutLedgerEntry { entry: spec, .. } = &command {
                    entry.spec = spec.clone();
                }
                Ok(CommandResult::LedgerEntry {
                    entry: entry.clone(),
                })
            }
            // A session made up to refuse answers.
            CommandBody::AnswerAsk { session_id, .. } if session_id.as_str() == "s-refused" => {
                Err("the host is busy".to_owned())
            }
            CommandBody::AnswerAsk { .. } => Ok(CommandResult::Applied),
            _ => crate::jobs::fixtures::answer(&command).ok_or_else(|| "unsupported".to_owned()),
        };
        if matches!(
            command,
            CommandBody::StartTask { .. }
                | CommandBody::AnswerAsk { .. }
                | CommandBody::ReplyToTask { .. }
                | CommandBody::PutLedgerEntry { .. }
                | CommandBody::ChangeProjectArea { .. }
        ) {
            log.borrow_mut().push((host_id, command));
        }
        Box::pin(async move { answer })
    }));
    let urls = Rc::clone(&opened);
    window.set_open_url_for_test(Rc::new(move |url: &str| {
        urls.borrow_mut().push(url.to_owned());
    }));
    window.set_ops(Rc::new(FakeOps(Rc::default(), Rc::default())));
    window.show_machines(&board_fleet(role));
    window.pick_for_test(crate::lists::Section::Tasks);
    window.root().present();
    (window, sent, opened)
}

pub(crate) fn board_window() -> (MainWindow, Sent, Opened) {
    board_window_as(herder_protocol::Role::Owner)
}

/// Waits for the board to show `title`.
fn board_shows(window: &MainWindow, title: &str) {
    until(title, || {
        settle(Duration::from_millis(10));
        has(&window.tasks_texts(), title)
    });
}

/// The card titled `title`.
fn board_card(window: &MainWindow, title: &str) -> gtk::Box {
    let mut boxes: Vec<gtk::Box> = Vec::new();
    crate::window::find_all_for_test(&window.tasks_page_for_test(), &mut boxes);
    boxes
        .into_iter()
        .find(|b| {
            b.has_css_class("tasks-card") && {
                let mut texts = Vec::new();
                crate::window::collect_labels_for_test(b.upcast_ref(), &mut texts);
                texts.first().is_some_and(|first| first == title)
            }
        })
        .unwrap_or_else(|| panic!("the card {title}"))
}

fn card_texts(window: &MainWindow, title: &str) -> Vec<String> {
    let mut texts = Vec::new();
    crate::window::collect_labels_for_test(board_card(window, title).upcast_ref(), &mut texts);
    texts
}

/// Presses the button labelled `label` in `widget`.
fn press_in(widget: &gtk::Widget, label: &str) {
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(widget, &mut buttons);
    buttons
        .into_iter()
        .find(|b| b.label().as_deref() == Some(label) && b.is_visible())
        .unwrap_or_else(|| panic!("a {label} button"))
        .emit_clicked();
}

pub(crate) fn press_on_card(window: &MainWindow, title: &str, label: &str) {
    press_in(board_card(window, title).upcast_ref(), label);
}

/// Presses the button labelled `label` on Tasks.
pub(crate) fn press_tasks_button(window: &MainWindow, label: &str) {
    press_in(&window.tasks_page_for_test(), label);
}

/// The heads of the board's columns and lanes, in order.
fn heads(window: &MainWindow, class: &str) -> Vec<String> {
    let mut boxes: Vec<gtk::Box> = Vec::new();
    crate::window::find_all_for_test(&window.tasks_page_for_test(), &mut boxes);
    boxes
        .into_iter()
        .filter(|b| b.has_css_class(class))
        .map(|b| {
            let mut texts = Vec::new();
            crate::window::collect_labels_for_test(b.upcast_ref(), &mut texts);
            texts.join(" ")
        })
        .collect()
}

#[gtk::test]
fn to_dos_from_unlinked_basecamp_projects_show_only_when_asked() {
    let (window, _, _) = board_window();
    board_shows(&window, "Streamed replies lose spaces in Ask");
    // Off at first: Office feeds no herder project, so its to-do is not on the board, nor in
    // To do's count.
    assert!(!card_titles(&window).contains(&"Plan the offsite".to_owned()));
    assert!(has(&heads(&window, "tasks-column-head"), "To do 3"));
    let mut checks: Vec<gtk::CheckButton> = Vec::new();
    crate::window::find_all_for_test(&window.tasks_page_for_test(), &mut checks);
    let check = checks
        .into_iter()
        .find(|c| c.label().as_deref() == Some("Show to-dos from unlinked Basecamp projects"))
        .expect("the View menu's check");
    assert!(!check.is_active());
    check.set_active(true);
    until("the unlinked to-do", || {
        settle(Duration::from_millis(10));
        card_titles(&window).contains(&"Plan the offsite".to_owned())
    });
    assert!(has(&heads(&window, "tasks-column-head"), "To do 4"));
    check.set_active(false);
    until("the unlinked to-do gone", || {
        settle(Duration::from_millis(10));
        !card_titles(&window).contains(&"Plan the offsite".to_owned())
    });

    // The choice is kept on this device, and read back from there.
    let dir = tempfile::tempdir().expect("a temp dir");
    let file = dir.path().join("herder-gtk").join("tasks.ini");
    let tasks = window.tasks_for_test();
    tasks.keep_in(file.clone());
    tasks.set_unlinked(true);
    let kept = std::fs::read_to_string(&file).expect("the kept choice");
    assert!(kept.contains("unlinked-basecamp=true"), "{kept}");
    tasks.set_unlinked(false);
    tasks.keep_in(file.clone());
    assert!(!check.is_active());
    std::fs::write(&file, "[tasks]\nunlinked-basecamp=true\n").expect("written");
    tasks.keep_in(file);
    assert!(check.is_active());
    assert!(card_titles(&window).contains(&"Plan the offsite".to_owned()));
}

/// The titles of the cards on the board.
fn card_titles(window: &MainWindow) -> Vec<String> {
    let mut boxes: Vec<gtk::Box> = Vec::new();
    crate::window::find_all_for_test(&window.tasks_page_for_test(), &mut boxes);
    boxes
        .into_iter()
        .filter(|b| b.has_css_class("tasks-card"))
        .filter_map(|b| {
            let mut texts = Vec::new();
            crate::window::collect_labels_for_test(b.upcast_ref(), &mut texts);
            texts.into_iter().next()
        })
        .collect()
}

#[gtk::test]
fn the_board_puts_each_task_in_its_column() {
    let (window, _, _) = board_window();
    board_shows(&window, "Streamed replies lose spaces in Ask");
    // All projects: no lanes, every column with its count; Needs you's is the red badge.
    assert_eq!(
        heads(&window, "tasks-column-head"),
        [
            "Needs you 5",
            "To do 3",
            "Working 1",
            "Checking 1",
            "Done today 1"
        ]
    );
    assert!(heads(&window, "tasks-lane-head").is_empty());
    let texts = window.tasks_texts();
    assert!(has(&texts, "1 working"), "{texts:?}");
    assert!(has(&texts, "Show 1 more · All done"), "{texts:?}");
    // Dropped, and the to-do a task completes, show nowhere.
    assert!(!has(&texts, "An idea dropped"));
    assert!(!has(&texts, "Ask's replies run words together"));
    // A card says project · area, live work, checks, PR and its tracker.
    assert_eq!(
        card_texts(&window, "Streamed replies lose spaces in Ask"),
        [
            "Streamed replies lose spaces in Ask",
            "trip-planner · Bugs",
            "Checker at work",
            "3/4",
            "#3410",
            "B"
        ]
    );
    assert_eq!(
        card_texts(&window, "Review AI assistant replies"),
        [
            "Review AI assistant replies",
            "trip-planner · Support",
            "B",
            "New from Basecamp",
            "Start"
        ]
    );
    // A task with neither area nor session belongs to no project.
    assert!(has(
        &card_texts(&window, "Rename the staging bucket"),
        "No project"
    ));
    // Done before today shows once asked for.
    press_in(&window.tasks_page_for_test(), "Show 1 more · All done");
    board_shows(&window, "Notes to the agent arrive in order");
}

#[gtk::test]
fn a_needs_you_card_says_the_ask_with_one_button() {
    let (window, _, opened) = board_window();
    board_shows(&window, "Hotel card spacing on phones");
    assert_eq!(
        card_texts(&window, "Hotel card spacing on phones"),
        [
            "Hotel card spacing on phones",
            "Checks failed twice · padding 12 pt, spec 16 pt",
            "trip-planner · Design",
            "2/3",
            "Review"
        ]
    );
    // The failed checks' glyph is the only red one.
    let mut glyphs: Vec<gtk::Image> = Vec::new();
    crate::window::find_all_for_test(
        board_card(&window, "Hotel card spacing on phones").upcast_ref(),
        &mut glyphs,
    );
    assert!(glyphs[0].has_css_class("danger"));
    let mut glyphs: Vec<gtk::Image> = Vec::new();
    crate::window::find_all_for_test(
        board_card(&window, "Upsell quiz experiment").upcast_ref(),
        &mut glyphs,
    );
    assert!(!glyphs[0].has_css_class("danger"));
    assert!(has(
        &card_texts(&window, "Upsell quiz experiment"),
        "Asks: direct offer first, or the timing quiz?"
    ));
    assert!(has(
        &card_texts(&window, "Tracker runs only on a project's opt-in"),
        "Checks passed 6 of 6 · ready to merge"
    ));
    // Merge opens the task's page and its PR.
    press_on_card(&window, "Tracker runs only on a project's opt-in", "Merge");
    assert_eq!(
        opened.borrow().last().map(String::as_str),
        Some("https://github.com/herder-sh/herder/pull/1573")
    );
    assert!(window.tasks_for_test().opened().is_some());
}

#[gtk::test]
fn one_project_has_lanes_by_area_and_an_area_chip_filters_them() {
    let (window, _, _) = board_window();
    board_shows(&window, "Streamed replies lose spaces in Ask");
    window
        .tasks_for_test()
        .filter(Some(herder_protocol::ProjectId::new(
            crate::task_board::fixtures::TRIP,
        )));
    until("the areas", || {
        settle(Duration::from_millis(10));
        heads(&window, "tasks-lane-head").len() == 5
    });
    assert_eq!(
        heads(&window, "tasks-lane-head"),
        ["Support 2", "Design 2", "Bugs 2", "Features 2", "Growth 1"]
    );
    // Inside an area's lane a card names neither its project nor its area.
    assert_eq!(
        card_texts(&window, "Map pins vanish after zooming out"),
        ["Map pins vanish after zooming out", "Working", "0/2"]
    );
    // The area bar: All areas and each area with its count, then + Area and Manage areas.
    let mut chips: Vec<gtk::ToggleButton> = Vec::new();
    crate::window::find_all_for_test(&window.tasks_page_for_test(), &mut chips);
    let chips: Vec<gtk::ToggleButton> = chips
        .into_iter()
        .filter(|c| c.has_css_class("tasks-chip"))
        .collect();
    let words: Vec<String> = chips
        .iter()
        .map(|c| {
            let mut texts = Vec::new();
            crate::window::collect_labels_for_test(c.upcast_ref(), &mut texts);
            texts.join(" ")
        })
        .collect();
    assert_eq!(
        words,
        [
            "All areas 9",
            "Support 2",
            "Design 2",
            "Bugs 2",
            "Features 2",
            "Growth 1"
        ]
    );
    assert!(has(&window.tasks_texts(), "Manage areas"));
    chips[2].set_active(true);
    until("Design only", || {
        settle(Duration::from_millis(10));
        heads(&window, "tasks-lane-head") == ["Design 2"]
    });
    let texts = window.tasks_texts();
    assert!(has(&texts, "Search filters on small screens"));
    assert!(!has(&texts, "Map pins vanish after zooming out"));
    // No lanes keeps the filter.
    press_in(&window.tasks_page_for_test(), "No lanes");
    settle(Duration::from_millis(20));
    assert!(heads(&window, "tasks-lane-head").is_empty());
    assert!(!has(
        &window.tasks_texts(),
        "Map pins vanish after zooming out"
    ));
}

#[gtk::test]
fn all_projects_have_lanes_by_project() {
    let (window, _, _) = board_window();
    board_shows(&window, "Streamed replies lose spaces in Ask");
    press_in(&window.tasks_page_for_test(), "Lanes");
    until("the lanes", || {
        settle(Duration::from_millis(10));
        !heads(&window, "tasks-lane-head").is_empty()
    });
    assert_eq!(
        heads(&window, "tasks-lane-head"),
        ["herder 1", "trip-planner 9", "No project 1"]
    );
    // Inside a project's lane a card names only its area.
    assert!(has(
        &card_texts(&window, "Streamed replies lose spaces in Ask"),
        "Bugs"
    ));
    assert!(!has(
        &card_texts(&window, "Streamed replies lose spaces in Ask"),
        "trip-planner"
    ));
}

#[gtk::test]
fn start_starts_a_new_tracker_item() {
    let (window, sent, _) = board_window();
    board_shows(&window, "Saved trips sync across devices");
    press_on_card(&window, "Saved trips sync across devices", "Start");
    until("it started", || {
        settle(Duration::from_millis(10));
        !sent.borrow().is_empty()
    });
    assert_eq!(
        commands(&sent),
        vec![CommandBody::StartTask {
            tracker: herder_protocol::Tracker::Jira,
            task_id: "TRIP-88".to_owned(),
            project_id: None,
        }]
    );
    // Queued, it is at work and has no Start.
    until("it queued", || {
        settle(Duration::from_millis(10));
        has(
            &card_texts(&window, "Saved trips sync across devices"),
            "Waiting to start",
        )
    });
    assert!(!has(
        &card_texts(&window, "Saved trips sync across devices"),
        "Start"
    ));
}

/// Types `text` into the reply dialog on top and sends it.
fn reply_with(window: &MainWindow, text: &str) {
    let dialogs: Vec<adw::AlertDialog> = all_in(window);
    let dialog = dialogs.last().expect("the reply dialog").clone();
    assert!(!dialog.is_response_enabled("send"));
    let typed = dialog
        .extra_child()
        .and_downcast::<gtk::TextView>()
        .expect("its text");
    typed.buffer().set_text(text);
    assert!(dialog.is_response_enabled("send"));
    dialog.emit_by_name::<()>("response", &[&"send"]);
    dialog.force_close();
}

#[gtk::test]
fn the_task_page_shows_the_spec_and_sends_it_back() {
    let (window, sent, _) = board_window();
    board_shows(&window, "Streamed replies lose spaces in Ask");
    let tasks = window.tasks_for_test();
    board_card(&window, "Streamed replies lose spaces in Ask").grab_focus();
    tasks.act(
        &crate::task_board::CardKey::Entry {
            hub: HostId::new(crate::task_board::fixtures::HUB),
            entry_id: herder_protocol::LedgerEntryId::new("t-spaces"),
        },
        crate::task_board::Action::Review,
    );
    let texts = window.tasks_texts();
    for wanted in [
        "Close · Esc",
        "Checking",
        "Spec",
        "3 of 4 passed",
        "Words keep their spaces in streamed replies",
        "Test streaming_keeps_spaces passed",
        "Checked by a separate agent against the evidence, never by the agent that did the work.",
        "Linked",
        "Completes when checks pass",
        "PR #3410",
        "Checker · Title of s-checker on devbox",
        "Timeline",
        "Task made from your message",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    press_in(&window.tasks_page_for_test(), "Send back");
    reply_with(&window, "The tags still flash on slow networks");
    until("it went back", || {
        settle(Duration::from_millis(10));
        !sent.borrow().is_empty()
    });
    assert_eq!(
        commands(&sent),
        vec![CommandBody::ReplyToTask {
            entry_id: herder_protocol::LedgerEntryId::new("t-spaces"),
            text: "The tags still flash on slow networks".to_owned(),
            send_back: true,
        }]
    );
    // The arrows move between cards; Esc closes the page.
    let open = tasks.opened().expect("a page");
    tasks.press_for_test(gtk::gdk::Key::Left);
    assert_ne!(tasks.opened(), Some(open));
    tasks.press_for_test(gtk::gdk::Key::Escape);
    assert_eq!(tasks.opened(), None);
    assert!(!has(&window.tasks_texts(), "Close · Esc"));
}

#[gtk::test]
fn a_card_that_changes_stage_is_the_same_widget_in_its_new_column() {
    use crate::task_board::fixtures;
    let (window, _, _) = board_window();
    let title = "Streamed replies lose spaces in Ask";
    board_shows(&window, title);
    let before = board_card(&window, title);
    let checking = before.parent().expect("its revealer");
    assert!(checking.is::<gtk::Revealer>());
    let checking_cell = checking.parent().expect("its cell");
    // The checker failed it: back to Working.
    let mut entries = fixtures::entries();
    let spaces = entries
        .iter_mut()
        .find(|e| e.entry_id.as_str() == "t-spaces")
        .expect("t-spaces");
    spaces.spec.status = herder_protocol::LedgerStatus::Active;
    window
        .tasks_for_test()
        .took_ledger_for_test(HostId::new(fixtures::HUB), entries);
    let after = board_card(&window, title);
    assert_eq!(after, before);
    let revealer = after
        .parent()
        .and_downcast::<gtk::Revealer>()
        .expect("its revealer");
    let cell = revealer.parent().expect("its new cell");
    assert_ne!(cell, checking_cell);
    // It slides open there.
    assert!(revealer.reveals_child() && !revealer.is_child_revealed());
    // The card's widgets show the task as it is now, in Working.
    assert!(
        !card_texts(&window, title)
            .iter()
            .any(|t| t.contains("Checker"))
    );
}

#[gtk::test]
fn without_animations_a_card_that_changes_stage_shows_at_once() {
    use crate::task_board::fixtures;
    let (window, _, _) = board_window();
    let title = "Streamed replies lose spaces in Ask";
    board_shows(&window, title);
    let settings = gtk::Settings::default().expect("settings");
    let animated = settings.is_gtk_enable_animations();
    settings.set_gtk_enable_animations(false);
    let mut entries = fixtures::entries();
    entries
        .iter_mut()
        .find(|e| e.entry_id.as_str() == "t-spaces")
        .expect("t-spaces")
        .spec
        .status = herder_protocol::LedgerStatus::Active;
    window
        .tasks_for_test()
        .took_ledger_for_test(HostId::new(fixtures::HUB), entries);
    let revealer = board_card(&window, title)
        .parent()
        .and_downcast::<gtk::Revealer>()
        .expect("its revealer");
    settings.set_gtk_enable_animations(animated);
    assert!(revealer.is_child_revealed());
}

#[gtk::test]
fn answer_and_the_area_picker_reach_the_agents_task() {
    let (window, sent, _) = board_window();
    board_shows(&window, "Upsell quiz experiment");
    press_on_card(&window, "Upsell quiz experiment", "Answer");
    reply_with(&window, "The timing quiz first");
    until("the answer", || {
        settle(Duration::from_millis(10));
        !sent.borrow().is_empty()
    });
    assert_eq!(
        commands(&sent),
        vec![CommandBody::ReplyToTask {
            entry_id: herder_protocol::LedgerEntryId::new("t-quiz"),
            text: "The timing quiz first".to_owned(),
            send_back: false,
        }]
    );
    // The page's area picker moves the task: its spec as listed, in Growth → Design.
    window
        .tasks_for_test()
        .open(Some(crate::task_board::CardKey::Entry {
            hub: HostId::new(crate::task_board::fixtures::HUB),
            entry_id: herder_protocol::LedgerEntryId::new("t-quiz"),
        }));
    let mut pickers: Vec<gtk::DropDown> = Vec::new();
    crate::window::find_all_for_test(&window.tasks_page_for_test(), &mut pickers);
    let picker = pickers
        .into_iter()
        .find(|p| p.has_css_class("tasks-area-picker"))
        .expect("the area picker");
    assert_eq!(picker.selected(), 4);
    picker.set_selected(1);
    until("it moved", || {
        settle(Duration::from_millis(10));
        sent.borrow().len() == 2
    });
    let CommandBody::PutLedgerEntry { entry_id, entry } = &commands(&sent)[1] else {
        panic!("a put");
    };
    assert_eq!(entry_id.as_ref().map(|id| id.as_str()), Some("t-quiz"));
    assert_eq!(entry.area.as_ref().map(|a| a.as_str()), Some("a-design"));
    assert_eq!(entry.goal, "Upsell quiz experiment");
    assert!(entry.checks);
}

/// Opens trip-planner's Areas sheet from Manage areas.
fn areas_sheet(window: &MainWindow) -> adw::Dialog {
    window
        .tasks_for_test()
        .filter(Some(herder_protocol::ProjectId::new(
            crate::task_board::fixtures::TRIP,
        )));
    until("the area bar", || {
        settle(Duration::from_millis(10));
        has(&window.tasks_texts(), "Manage areas")
    });
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(&window.tasks_page_for_test(), &mut buttons);
    buttons
        .into_iter()
        .find(|b| {
            let mut texts = Vec::new();
            crate::window::collect_labels_for_test(b.upcast_ref(), &mut texts);
            texts == ["Manage areas"]
        })
        .expect("Manage areas")
        .emit_clicked();
    top_dialog(window)
}

/// The row titled `title` in `widget`.
fn row_titled(widget: &impl IsA<gtk::Widget>, title: &str) -> adw::ActionRow {
    let find = || {
        let mut rows: Vec<adw::ActionRow> = Vec::new();
        crate::window::find_all_for_test(widget.upcast_ref(), &mut rows);
        rows.into_iter()
            .rev()
            .find(|row| row.title() == title && row.is_mapped())
    };
    until(title, || {
        settle(Duration::from_millis(10));
        find().is_some()
    });
    find().unwrap_or_else(|| panic!("the row {title}"))
}

#[gtk::test]
fn an_owner_edits_the_areas() {
    use herder_protocol::{AreaId, ProjectAreaChange as C};
    let (window, sent, _) = board_window();
    board_shows(&window, "Streamed replies lose spaces in Ask");
    let sheet = areas_sheet(&window);
    settle(Duration::from_millis(50));
    let texts = dialog_texts(&sheet);
    assert!(has(&texts, crate::areas::ABOUT), "{texts:?}");
    assert!(has(&texts, "Drag to reorder. Lanes follow this order."));
    // Add area.
    row_titled(&sheet, "Add area").emit_by_name::<()>("activated", &[]);
    settle(Duration::from_millis(400));
    let name = entry(&sheet, "Name");
    name.set_text("Payments");
    name.emit_by_name::<()>("entry-activated", &[]);
    until("added", || {
        settle(Duration::from_millis(10));
        sent.borrow().len() == 1
    });
    settle(Duration::from_millis(400));
    // An area's page: the Default switch, a link, Archive.
    row_titled(&sheet, "Design").emit_by_name::<()>("activated", &[]);
    settle(Duration::from_millis(400));
    let texts = dialog_texts(&sheet);
    assert!(
        has(&texts, "New items from these go into Design:"),
        "{texts:?}"
    );
    assert!(has(
        &texts,
        "New items that match no area go into the default area, Bugs."
    ));
    assert!(has(&texts, "Jira label"));
    let mut switches: Vec<adw::SwitchRow> = Vec::new();
    crate::window::find_all_for_test(sheet.upcast_ref(), &mut switches);
    switches.last().expect("Default area").set_active(true);
    until("the default", || {
        settle(Duration::from_millis(10));
        sent.borrow().len() == 2
    });
    settle(Duration::from_millis(50));
    row_titled(&sheet, "Add a list, component or label").emit_by_name::<()>("activated", &[]);
    settle(Duration::from_millis(400));
    entry(&sheet, "List id, component or label").set_text("Checkout");
    press_in(sheet.upcast_ref(), "Add");
    until("the link", || {
        settle(Duration::from_millis(10));
        sent.borrow().len() == 3
    });
    settle(Duration::from_millis(400));
    // Dropping Support on Bugs moves it there.
    sheet.close();
    window
        .tasks_for_test()
        .manage_areas(false)
        .expect("the sheet")
        .reorder(0, 2);
    until("moved", || {
        settle(Duration::from_millis(10));
        sent.borrow().len() == 4
    });
    let design = AreaId::new("a-design");
    let changes: Vec<C> = commands(&sent)
        .into_iter()
        .map(|command| match command {
            CommandBody::ChangeProjectArea { change, project_id } => {
                assert_eq!(project_id.as_str(), crate::task_board::fixtures::TRIP);
                change
            }
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        changes,
        vec![
            C::Add {
                name: "Payments".to_owned()
            },
            C::SetDefault {
                area_id: design.clone()
            },
            C::SetLinks {
                area_id: design,
                links: vec![
                    herder_protocol::AreaLink::JiraLabel {
                        name: "ui".to_owned()
                    },
                    herder_protocol::AreaLink::BasecampList {
                        list_id: "Checkout".to_owned()
                    },
                ],
            },
            C::Move {
                area_id: AreaId::new("a-support"),
                position: 2
            },
        ]
    );
}

#[gtk::test]
fn a_member_sees_the_areas_without_edits() {
    let (window, _, _) = board_window_as(herder_protocol::Role::Member);
    board_shows(&window, "Streamed replies lose spaces in Ask");
    let sheet = areas_sheet(&window);
    settle(Duration::from_millis(50));
    let texts = dialog_texts(&sheet);
    assert!(!has(&texts, "Add area"), "{texts:?}");
    assert!(!has(&texts, "Drag to reorder"));
    // No + Area in the area bar.
    assert!(!window.tasks_texts().iter().any(|t| t == "Area"));
    row_titled(&sheet, "Design").emit_by_name::<()>("activated", &[]);
    settle(Duration::from_millis(400));
    let texts = dialog_texts(&sheet);
    assert!(!has(&texts, "Archive area"), "{texts:?}");
    assert!(!has(&texts, "Add a list, component or label"));
    let mut switches: Vec<adw::SwitchRow> = Vec::new();
    crate::window::find_all_for_test(sheet.upcast_ref(), &mut switches);
    assert!(switches.is_empty());
}

#[gtk::test]
fn tasks_say_when_there_is_no_hub_or_it_is_offline() {
    let (window, _, _) = board_window();
    board_shows(&window, "Streamed replies lose spaces in Ask");
    let mut machines = board_fleet(herder_protocol::Role::Owner);
    for machine in &mut machines {
        if crate::hub::is_hub(machine) {
            machine.connection = herder_client_core::ConnectionState::Disconnected {
                error: "asleep".to_owned(),
            };
        }
    }
    window.show_machines(&machines);
    settle(Duration::from_millis(20));
    assert!(has(&window.tasks_texts(), "Offline"));
    machines.retain(|m| !crate::hub::is_hub(m));
    window.show_machines(&machines);
    settle(Duration::from_millis(20));
    assert!(has(&window.tasks_texts(), "Tasks need a hub"));
}

/// The tasks' window on a project with a long name, its list showing.
pub(crate) fn long_project_window() -> MainWindow {
    let (window, _, _) = board_window();
    board_shows(&window, "Saved trips sync across devices");
    let mut fleet = board_fleet(herder_protocol::Role::Owner);
    let project = herder_protocol::ProjectId::new(crate::task_board::fixtures::TRIP);
    for machine in &mut fleet {
        for known in &mut machine.projects {
            if known.project_id == project {
                known.name = "storefront-checkout-service".to_owned();
            }
        }
    }
    window.show_machines(&fleet);
    window.pick_for_test(crate::lists::Section::Project(project));
    window
}

#[gtk::test]
fn a_projects_header_keeps_its_status_whole_beside_its_task_count() {
    crate::theme::load();
    let window = long_project_window();
    // Three panes, two, two at their narrowest, then one at its widest and a phone's.
    for width in [1020, 900, 700, 670, 360] {
        window.set_size(width, 700);
        until("the width", || {
            settle(Duration::from_millis(50));
            // X11 counts the window's frame in the size, 10 px of it.
            (width - 10..=width).contains(&window.root().width())
        });
        assert!(window.project_tasks_for_test().is_some());
        let (title, status) = window.list_header_for_test();
        assert_eq!(title.label(), "storefront-checkout-service");
        assert!(!status.layout().is_ellipsized(), "cut at {width}");
        assert_eq!(status.layout().line_count(), 1, "wrapped at {width}");
        assert_eq!(title.layout().line_count(), 1, "wrapped at {width}");
        let (list, header) = window.list_widths_for_test();
        assert!(header <= list, "{header} of {list} at {width}");
        assert!(list <= width, "the list runs over at {width}: {list}");
    }
}

#[gtk::test]
fn a_project_counts_its_open_agent_tasks_and_opens_them() {
    let (window, _, _) = board_window();
    let project = herder_protocol::ProjectId::new(crate::task_board::fixtures::TRIP);
    board_shows(&window, "Saved trips sync across devices");
    window.pick_for_test(crate::lists::Section::Project(project.clone()));
    let count = window.project_tasks_for_test().expect("the count");
    let mut said = Vec::new();
    crate::window::collect_labels_for_test(count.upcast_ref(), &mut said);
    assert_eq!(said, ["3"]);
    assert_eq!(
        count.tooltip_text().as_deref(),
        Some("Show the project’s 3 agent tasks")
    );
    count.emit_clicked();
    assert_eq!(window.section_for_test(), crate::lists::Section::Tasks);
    until("the lanes", || {
        settle(Duration::from_millis(10));
        !heads(&window, "tasks-lane-head").is_empty()
    });
    assert!(!has(
        &window.tasks_texts(),
        "Tracker runs only on a project's opt-in"
    ));
    // Tasks from the sidebar shows every project again.
    window.pick_for_test(crate::lists::Section::Tasks);
    board_shows(&window, "Tracker runs only on a project's opt-in");
}

/// A machine out of reach heads its sessions "Offline", not with what it said last: a turn it
/// had waiting for a free slot may have started, or the machine restarted. A sign-in it waits
/// for still stands.
#[test]
fn a_machine_out_of_reach_heads_its_session_offline() {
    use crate::session::Session;
    use crate::session_view::state_mark;
    let session = Session::default();
    let word = |status, reached| state_mark(status, &session, reached);
    assert_eq!(
        word(SessionStatus::WaitingForCapacity, true),
        "Waiting for its turn"
    );
    assert_eq!(word(SessionStatus::WaitingForCapacity, false), "Offline");
    assert_eq!(word(SessionStatus::Running, true), "Working");
    assert_eq!(word(SessionStatus::Running, false), "Offline");
    assert_eq!(word(SessionStatus::NeedsLogin, false), "Needs a sign-in");
    assert_eq!(word(SessionStatus::Archived, false), "Archived");
}

/// Machine workload (P44.7): each row's reason it is overloaded before its route, its CPU
/// and memory as lines over the ten minutes of samples this device kept, each with its share
/// under it, and its agents; no figures from a machine without stats and nothing but when it
/// was last seen from one offline. The page's Workload draws the same lines over plain rows,
/// and Agents working opens a session; an offline machine's page says when it was last seen and
/// labels its figures, with no lines.
#[gtk::test]
fn machines_show_their_workload_and_agents_working() {
    adw::init().expect("libadwaita initializes");
    // Pages switch at once, so each step finds the page it opened.
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_enable_animations(false);
    }
    let window = MainWindow::new(None);
    window.set_sender(Rc::new(|_, _| {
        Box::pin(async { Ok(CommandResult::Applied) })
    }));
    window.set_ops(Rc::new(FakeOps(Rc::default(), Rc::default())));
    let now = Timestamp::now();
    let (fleets, updates) = crate::screenshots::workload_fleets(now);
    // One sample only: the shares, with no line yet.
    window.show_machines(&fleets[0]);
    window.pick_for_test(crate::lists::Section::Hub);
    window.root().present();
    window.hub_section_for_test(crate::hub::Section::Machines);
    settle(Duration::from_millis(20));
    assert_eq!(sparklines(&window), 0);
    assert!(has(&window.hub_texts(), "CPU "), "{:?}", window.hub_texts());
    for fleet in &fleets[1..] {
        window.show_machines(fleet);
    }
    for (key, update) in &updates {
        window.apply(key, update);
    }
    settle(Duration::from_millis(20));
    // trash-can-01's and devbox's CPU and memory.
    assert_eq!(sparklines(&window), 4);
    let texts = window.hub_texts();
    let newest = crate::workload::host(&HostId::new("trash-can-01"), &fleets[39])
        .and_then(|host| host.stats.clone())
        .expect("trash-can-01's stats");
    let trash_cpu = format!("CPU {}", crate::workload::percent(newest.cpu_percent));
    let trash_memory = format!(
        "Mem {}",
        crate::workload::percent(crate::workload::memory_percent(&newest))
    );
    for wanted in [
        ">High load</span>",
        &trash_cpu,
        &trash_memory,
        "Offline · 12m ago",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    let count = |text: &str| texts.iter().filter(|t| *t == text).count();
    // Three agents on trash-can-01, one each on devbox and mac-mini (which sends no stats),
    // none on macbook-air, offline.
    assert_eq!((count("agents"), count("agent")), (1, 2), "{texts:?}");
    assert_eq!(texts.iter().filter(|t| t.starts_with("CPU ")).count(), 2);
    // mac-mini's unseen "Mem 99%" only holds its count's place.
    let shown: Vec<String> = labels(&window)
        .into_iter()
        .filter(|label| label.opacity() > 0.0 && label.parent().is_some_and(|p| p.opacity() > 0.0))
        .map(|label| label.label().to_string())
        .collect();
    assert_eq!(shown.iter().filter(|t| t.starts_with("Mem ")).count(), 2);
    // Only the overloaded shares take the warning colour: CPU and memory on trash-can-01.
    let warned: Vec<String> = labels(&window)
        .into_iter()
        .filter(|label| label.has_css_class("workload-warning"))
        .map(|label| label.label().to_string())
        .collect();
    assert_eq!(warned, [trash_cpu.clone(), trash_memory.clone()]);
    // No stale figures or warnings on the offline row, nor a figures line.
    // The row gives the first reason only; the page says each.
    assert!(!has(&texts, "Low memory"), "{texts:?}");
    for stale in ["CPU 22%", "Disk almost full", " · 3 agents"] {
        assert!(!has(&texts, stale), "{stale} in {texts:?}");
    }

    window.open_machine(&HostId::new("trash-can-01"));
    // Once Machines has slid away.
    settle(Duration::from_millis(600));
    assert_eq!(sparklines(&window), 2);
    let texts = window.hub_texts();
    for wanted in [
        "Workload",
        "High load · Low memory",
        "Last 10 minutes",
        &trash_cpu[4..],
        "Load average",
        "50 · 49 · 41",
        "24 cores",
        "14.2 GB of 16 GB",
        "240 GB free of 1.8 TB",
        "12 days",
        "Agents working",
        "Speed up the CI cache",
        "api · Claude · 12 min",
        "api · Codex · 47 min",
        "web · Claude · 3 min",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    assert!(!has(&texts, "Last known"), "{texts:?}");
    let mut bars: Vec<gtk::LevelBar> = Vec::new();
    crate::window::find_all_for_test(window.root().upcast_ref(), &mut bars);
    assert!(bars.iter().all(|bar| !bar.is_mapped()), "no gauges");
    let agent = window
        .hub_rows()
        .into_iter()
        .find(|row| row.title() == "Migrate the billing tables")
        .expect("the agent's row");
    agent.emit_activate();
    settle(Duration::from_millis(50));
    assert_eq!(
        window.session_view().key(),
        Some(SessionKey {
            host_id: HostId::new("trash-can-01"),
            session_id: SessionId::new("s-tc2"),
        })
    );

    window.pick_for_test(crate::lists::Section::Hub);
    window.open_machine(&HostId::new("macbook-air"));
    settle(Duration::from_millis(600));
    assert_eq!(sparklines(&window), 0);
    let texts = window.hub_texts();
    for wanted in [
        "Last known workload",
        "Disk almost full",
        "Last seen",
        "12 min. ago",
        "92% · 7.4 / 8 GB",
        "4 GB free of 228 GB",
        "No agent is working on this machine now.",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    assert!(!has(&texts, "Last 10 minutes"), "{texts:?}");

    // No stats: no Workload at all, never zeros; its agent still shows.
    // Once the page before has slid away: a page still leaving holds its tag.
    window.hub_pop_to_root_for_test();
    settle(Duration::from_millis(1000));
    window.open_machine(&HostId::new("mac-mini"));
    settle(Duration::from_millis(600));
    let texts = window.hub_texts();
    assert!(!texts.iter().any(|text| text == "Workload"), "{texts:?}");
    assert!(has(&texts, "Release notes for 2.4"), "{texts:?}");
}

/// The labels on the page Hub shows.
fn labels(window: &MainWindow) -> Vec<gtk::Label> {
    let mut labels: Vec<gtk::Label> = Vec::new();
    if let Some(page) = window.hub_page_for_test() {
        crate::window::find_all_for_test(page.upcast_ref(), &mut labels);
    }
    labels.retain(|label| label.is_visible());
    labels
}

/// The sparklines on the page Hub shows.
fn sparklines(window: &MainWindow) -> usize {
    let mut areas: Vec<gtk::DrawingArea> = Vec::new();
    if let Some(page) = window.hub_page_for_test() {
        crate::window::find_all_for_test(page.upcast_ref(), &mut areas);
    }
    areas
        .iter()
        .filter(|area| area.has_css_class("sparkline"))
        .count()
}

/// The board's fleet with home-hub listing `asks` as its pending asks.
pub(crate) fn asking_fleet(
    asks: Vec<herder_protocol::PendingAsk>,
) -> Vec<herder_client_core::Machine> {
    let mut fleet = board_fleet(herder_protocol::Role::Owner);
    for machine in &mut fleet {
        if machine.host_id.as_str() == crate::task_board::fixtures::HUB {
            machine.pending_asks = asks.clone();
        }
    }
    fleet
}

/// An approval of the pins task's session and a question of a session no task holds, both
/// in trip-planner, as home-hub lists them.
pub(crate) fn board_asks() -> Vec<herder_protocol::PendingAsk> {
    use crate::asks::fixtures::{approval, of_task, question, titled};
    use crate::task_board::fixtures::{TRIP, at};
    vec![
        titled(
            of_task(
                approval(
                    "devbox",
                    "s-pins",
                    "a-pins",
                    "Bash: npm run e2e",
                    TRIP,
                    at(2),
                ),
                "t-pins",
            ),
            "Map pins vanish after zooming out",
        ),
        titled(
            question(
                "devbox",
                "s-copy",
                "q-copy",
                "Which wording for the empty state?\nBoth fit.",
                &["Nothing planned yet", "Plan your first trip"],
                TRIP,
                at(4),
            ),
            "Empty-state copy",
        ),
    ]
}

/// The buttons labelled `label` under `widget`.
fn buttons_in(widget: &gtk::Widget, label: &str) -> Vec<gtk::Button> {
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(widget, &mut buttons);
    buttons.retain(|b| b.label().as_deref() == Some(label) && b.is_visible());
    buttons
}

#[gtk::test]
fn each_pending_ask_tops_needs_you_and_is_answered_in_place() {
    let (window, sent, _) = board_window();
    window.show_machines(&asking_fleet(board_asks()));
    board_shows(&window, "Empty-state copy");
    // Two asks above the ledger's five, the pins task moved over from Working.
    assert_eq!(heads(&window, "tasks-column-head")[0], "Needs you 7");
    // The task's card says the ask under its title, and answers it.
    let pins = card_texts(&window, "Map pins vanish after zooming out");
    assert_eq!(
        &pins[..3],
        [
            "Map pins vanish after zooming out",
            "Bash: npm run e2e",
            "trip-planner · Bugs"
        ]
    );
    // Deny, then Allow: the affirmative button last.
    let at_pins = |label: &str| pins.iter().position(|t| t == label).expect(label);
    assert!(at_pins("Deny") < at_pins("Allow"), "{pins:?}");
    let copy = card_texts(&window, "Empty-state copy");
    assert_eq!(
        &copy[..3],
        [
            "Empty-state copy",
            "Which wording for the empty state?",
            "trip-planner"
        ]
    );
    assert!(has(&copy, "Plan your first trip"), "{copy:?}");
    // The first cards of Needs you are the asks, oldest first.
    let texts = window.tasks_texts();
    let at = |title: &str| texts.iter().position(|t| t == title).expect(title);
    assert!(at("Map pins vanish after zooming out") < at("Empty-state copy"));
    assert!(at("Empty-state copy") < at("Hotel card spacing on phones"));
    // Allow goes to the hub as answer_ask; nothing on the card can be pressed meanwhile.
    press_on_card(&window, "Map pins vanish after zooming out", "Allow");
    let card = board_card(&window, "Map pins vanish after zooming out");
    let allow = buttons_in(card.upcast_ref(), "Allow");
    assert!(
        !allow[0].is_sensitive(),
        "the answer's buttons are off while it goes"
    );
    settle(Duration::from_millis(50));
    let answers: Vec<(HostId, CommandBody)> = sent
        .borrow()
        .iter()
        .filter(|(_, c)| matches!(c, CommandBody::AnswerAsk { .. }))
        .cloned()
        .collect();
    assert_eq!(
        answers,
        [(
            HostId::new(crate::task_board::fixtures::HUB),
            CommandBody::AnswerAsk {
                host_id: HostId::new("devbox"),
                session_id: herder_protocol::SessionId::new("s-pins"),
                answer: herder_protocol::SessionAnswerBody::Approval {
                    approval_id: herder_protocol::ApprovalId::new("a-pins"),
                    decision: herder_protocol::ApprovalDecision::Allow,
                },
            }
        )]
    );
    // A choice answers the question with its index.
    press_on_card(&window, "Empty-state copy", "Plan your first trip");
    settle(Duration::from_millis(50));
    assert!(sent.borrow().iter().any(|(_, c)| matches!(
        c,
        CommandBody::AnswerAsk {
            answer: herder_protocol::SessionAnswerBody::Question {
                answer: herder_protocol::Answer::Choice { index: 1 },
                ..
            },
            ..
        }
    )));
    // Once the hub drops them, the pins task is back in Working and the session's card gone.
    window.show_machines(&asking_fleet(Vec::new()));
    until("the asks gone", || {
        settle(Duration::from_millis(10));
        !has(&window.tasks_texts(), "Empty-state copy")
    });
    assert_eq!(heads(&window, "tasks-column-head")[0], "Needs you 5");
}

#[gtk::test]
fn a_refused_answer_says_so_and_takes_answers_again() {
    use crate::asks::fixtures::{approval, titled};
    let (window, _, _) = board_window();
    let ask = titled(
        approval(
            "devbox",
            "s-refused",
            "a1",
            "Bash: rm -rf build",
            crate::task_board::fixtures::TRIP,
            crate::task_board::fixtures::at(1),
        ),
        "Clean the build",
    );
    window.show_machines(&asking_fleet(vec![ask]));
    board_shows(&window, "Clean the build");
    press_on_card(&window, "Clean the build", "Deny");
    until("the refusal", || {
        settle(Duration::from_millis(10));
        has(
            &card_texts(&window, "Clean the build"),
            "Couldn’t send the answer: the host is busy.",
        )
    });
    let card = board_card(&window, "Clean the build");
    let deny = buttons_in(card.upcast_ref(), "Deny");
    assert!(
        deny[0].is_sensitive(),
        "a refused answer takes answers again"
    );
}

#[gtk::test]
fn a_projects_list_tops_with_its_sessions_asks() {
    let (window, sent, _) = board_window();
    let mut asks = board_asks();
    // An ask of another project shows on the Board, not in trip-planner.
    asks.push(crate::asks::fixtures::titled(
        crate::asks::fixtures::approval(
            "devbox",
            "s-r5",
            "a-r5",
            "Bash: cargo publish",
            crate::jobs::fixtures::PROJECT,
            crate::task_board::fixtures::at(6),
        ),
        "Publish the crate",
    ));
    window.show_machines(&asking_fleet(asks));
    window.pick_for_test(crate::lists::Section::Project(
        herder_protocol::ProjectId::new(crate::task_board::fixtures::TRIP),
    ));
    until("the project's asks", || {
        settle(Duration::from_millis(10));
        has(&window.list_texts(), "Bash: npm run e2e")
    });
    let texts = window.list_texts();
    // The one needs-you count: the heading, the attention dot, then the number.
    assert_eq!(texts[..2], ["Needs you", "2"], "{texts:?}");
    assert!(has(&texts, "Which wording for the empty state?"));
    assert!(!has(&texts, "Bash: cargo publish"), "{texts:?}");
    // Each row says the session first, the ask under it, then Deny before Allow.
    let at = |text: &str| texts.iter().position(|t| t == text).expect(text);
    assert_eq!(
        at("Bash: npm run e2e"),
        at("Map pins vanish after zooming out") + 2
    );
    assert!(at("Bash: npm run e2e") < at("Deny") && at("Deny") < at("Allow"));
    // The session that asks is not listed again below its ask; the others are.
    assert!(!has(&texts, "Title of s-pins"), "{texts:?}");
    assert!(has(&texts, "Title of s-worker"), "{texts:?}");
    // Answered in place, as on the board.
    let list = window.list_for_test();
    buttons_in(&list, "Deny")[0].emit_clicked();
    settle(Duration::from_millis(50));
    assert!(sent.borrow().iter().any(|(_, c)| matches!(
        c,
        CommandBody::AnswerAsk {
            answer: herder_protocol::SessionAnswerBody::Approval {
                decision: herder_protocol::ApprovalDecision::Deny,
                ..
            },
            ..
        }
    )));
    // The Board has all three, and counts them.
    window.pick_for_test(crate::lists::Section::Board);
    until("the board's asks", || {
        settle(Duration::from_millis(10));
        has(&window.list_texts(), "Bash: cargo publish")
    });
    assert_eq!(window.list_texts()[..2], ["Needs you", "3"]);
}

#[gtk::test]
fn the_agents_line_names_the_oldest_ask_when_it_has_none_of_its_own() {
    use crate::asks::fixtures::{approval, titled};
    let (mut fleet, updates) = crate::screenshots::agent_fleet();
    let window = MainWindow::new(None);
    window.set_sender(Rc::new(|_, _| {
        Box::pin(async { Ok(CommandResult::Applied) })
    }));
    // The agent's hub lists two asks of the person's own session.
    for machine in &mut fleet {
        if machine.host_id.as_str() == "hub" {
            machine.role = Some(herder_protocol::Role::Owner);
            machine.pending_asks = vec![
                titled(
                    approval(
                        "h1",
                        "s-theme",
                        "a2",
                        "Bash: git push",
                        "p",
                        Timestamp::from_second(1_800_000_100).expect("a time"),
                    ),
                    "Dark theme",
                ),
                titled(
                    approval(
                        "h1",
                        "s-theme",
                        "a1",
                        "Bash: npm test",
                        "p",
                        Timestamp::from_second(1_800_000_000).expect("a time"),
                    ),
                    "Dark theme",
                ),
            ];
        }
    }
    window.show_machines(&fleet);
    for (key, update) in &updates {
        window.apply(key, update);
    }
    until("the line names the ask", || {
        settle(Duration::from_millis(10));
        has(&window.agent_line().texts(), "Dark theme: Bash: npm test")
    });
    let texts = window.agent_line().texts();
    let at = |label: &str| texts.iter().position(|t| t == label).expect(label);
    assert!(at("Deny") < at("Allow"), "Deny, then Allow: {texts:?}");
}

#[gtk::test]
fn a_reply_being_typed_outlives_the_board_drawn_anew() {
    use crate::asks::fixtures::{question, titled};
    let (window, _, _) = board_window();
    let mut asks = board_asks();
    asks.push(titled(
        question(
            "devbox",
            "s-alert",
            "q-alert",
            "Subject line?",
            &[],
            crate::task_board::fixtures::TRIP,
            crate::task_board::fixtures::at(6),
        ),
        "Price alert email",
    ));
    window.show_machines(&asking_fleet(asks));
    board_shows(&window, "Price alert email");
    let entry = || {
        let mut entries: Vec<gtk::Entry> = Vec::new();
        crate::window::find_all_for_test(
            board_card(&window, "Price alert email").upcast_ref(),
            &mut entries,
        );
        entries.remove(0)
    };
    entry().set_text("Prices dropped");
    // Another card's answer draws the board anew.
    press_on_card(&window, "Map pins vanish after zooming out", "Allow");
    settle(Duration::from_millis(50));
    assert_eq!(entry().text(), "Prices dropped");
}

/// While herder on this computer doesn't answer, Overview says so with Start and the daemon's
/// error, and the hub's row doesn't read Connected for the app's own route to it (#1705).
#[gtk::test]
fn hub_overview_says_when_herder_on_this_computer_isnt_running() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    window.set_ops(Rc::new(FakeOps(Rc::default(), Rc::default())));
    window.show_machines(&two_hubs());
    window.pick_for_test(crate::lists::Section::Hub);
    window.root().present();
    settle(Duration::from_millis(50));
    let reaches = "This app reaches it, but herder on this computer isn’t on it";
    let texts = window.hub_texts();
    assert!(!has(&texts, crate::local_herder::LINE), "{texts:?}");
    assert!(!has(&texts, reaches), "{texts:?}");

    let error = "herder: listening on 100.64.0.7:7447: address not available";
    window.local_herder_for_test(crate::local_herder::State::Down, Some(error));
    settle(Duration::from_millis(50));
    let texts = window.hub_texts();
    assert!(has(&texts, crate::local_herder::LINE), "{texts:?}");
    assert!(has(&texts, error), "{texts:?}");
    assert!(has(&texts, reaches), "{texts:?}");
    let buttons: Vec<gtk::Button> = all_in(&window);
    assert!(
        buttons
            .iter()
            .any(|button| button.label().as_deref() == Some("Start")),
        "Start"
    );

    window.local_herder_for_test(crate::local_herder::State::Running, None);
    settle(Duration::from_millis(50));
    let texts = window.hub_texts();
    assert!(!has(&texts, crate::local_herder::LINE), "{texts:?}");
    assert!(!has(&texts, reaches), "{texts:?}");
}

#[gtk::test]
fn settings_opens_on_you_with_passkeys_devices_and_recovery() {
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
    window.root().present();
    let dialog = window.open_settings_for_test();
    let labels = || {
        let mut labels = Vec::new();
        crate::window::collect_labels_for_test(dialog.upcast_ref(), &mut labels);
        labels
    };
    // Its machines are asked who you are, and You draws once they say.
    until("you", || {
        settle(Duration::from_millis(10));
        labels().iter().any(|l| l == "Robin")
    });
    assert_eq!(
        dialog.visible_page().map(|p| p.title().to_string()),
        Some("You".to_owned())
    );
    let texts = labels();
    let at = |wanted: &str| {
        texts
            .iter()
            .position(|t| t == wanted)
            .unwrap_or_else(|| panic!("{wanted} in {texts:?}"))
    };
    let order = [
        at("Robin"),
        at("Owner of 3 machines"),
        at(&crate::providers::counted("Passkeys", 1)),
        at("1Password"),
        at("Added 1 Nov 2026"),
        at("Add a passkey…"),
        at(&crate::providers::counted("Devices", 2)),
        at("Linux"),
        at("This device"),
        at("iPhone"),
        at("Add a device…"),
        at("Approve a sign-in…"),
        at("If you lose your devices"),
        at("Add a second passkey so losing one never locks you out"),
    ];
    assert!(order.is_sorted(), "{texts:?}");
    // Signing the iPhone out asks, then unpairs it from each machine you own.
    let mut buttons: Vec<gtk::Button> = Vec::new();
    crate::window::find_all_for_test(dialog.upcast_ref(), &mut buttons);
    buttons
        .into_iter()
        .find(|b| b.label().as_deref() == Some("Sign out…"))
        .expect("the iPhone's Sign out")
        .emit_clicked();
    let confirm = window
        .root()
        .visible_dialog()
        .and_downcast::<adw::AlertDialog>()
        .expect("the confirmation");
    confirm.emit_by_name::<()>("response", &[&crate::destructive::CONFIRM]);
    confirm.force_close();
    settle(Duration::from_millis(20));
    let revoked = sent
        .borrow()
        .iter()
        .filter(|(_, command)| {
            matches!(command, CommandBody::RevokeDevice { device_id, assertion: None }
                if device_id.as_str().starts_with("ios-"))
        })
        .count();
    assert_eq!(revoked, 3);
    // Recovery says what to do if you lose your devices.
    let mut rows: Vec<adw::ActionRow> = Vec::new();
    crate::window::find_all_for_test(dialog.upcast_ref(), &mut rows);
    rows.into_iter()
        .find(|row| {
            let mut labels = Vec::new();
            crate::window::collect_labels_for_test(row.upcast_ref(), &mut labels);
            labels.iter().any(|l| l == "If you lose your devices")
        })
        .expect("Recovery")
        .emit_activate();
    settle(Duration::from_millis(20));
    assert!(
        labels().iter().any(|l| l == "Lost every device"),
        "{:?}",
        labels()
    );
    dialog.force_close();
}

#[gtk::test]
fn you_hears_machines_that_connect_after_settings_opened() {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    window.set_sender(Rc::new(move |host_id: HostId, command| {
        Box::pin(async move { hub_answers(&host_id, &command) })
    }));
    window.set_ops(Rc::new(RemoteOps(Rc::default())));
    window.root().present();
    // Settings opens before any machine is there to ask, so You waits.
    let dialog = window.open_settings_for_test();
    settle(Duration::from_millis(50));
    window.show_machines(&hub_fleet());
    until("you", || {
        settle(Duration::from_millis(10));
        let mut labels = Vec::new();
        crate::window::collect_labels_for_test(dialog.upcast_ref(), &mut labels);
        labels.iter().any(|l| l == "Robin")
    });
}

/// The agent's chat with replies (#1782), and the commands it sends.
fn open_replies_chat() -> (MainWindow, Rc<RefCell<Vec<CommandBody>>>) {
    adw::init().expect("libadwaita initializes");
    let window = MainWindow::new(None);
    let sent = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&sent);
    window.set_sender(Rc::new(move |_, command| {
        if matches!(command, CommandBody::SendPrompt { .. }) {
            log.borrow_mut().push(command);
        }
        Box::pin(async { Ok(CommandResult::Applied) })
    }));
    let (fleet, key, update) = crate::screenshots::replies_chat();
    window.show_machines(&fleet);
    window.apply(&key, &update);
    window.open(&key);
    (window, sent)
}

/// What the prompts sent replied to, in order.
fn replied_to(sent: &RefCell<Vec<CommandBody>>) -> Vec<Option<String>> {
    sent.borrow()
        .iter()
        .map(|command| match command {
            CommandBody::SendPrompt { reply_to, .. } => {
                reply_to.as_ref().map(|r| r.item_id.to_string())
            }
            _ => None,
        })
        .collect()
}

#[gtk::test]
fn replies_quote_what_they_answer_and_are_counted_under_the_message() {
    let (window, _) = open_replies_chat();
    let texts = window.session_view().transcript_texts();
    for wanted in [
        "invite emails land in spam",
        "Stripe SDK to v15 in billing-api",
        "trial length for the pricing page",
        "14 days.",
        // The person's reply quotes the agent's message, by the agent's name.
        "Juniper",
        "4 replies",
        "1 reply",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    assert!(!has(&texts, "(quiet)"), "{texts:?}");
    assert_eq!(
        texts.iter().filter(|text| *text == "You").count(),
        5,
        "{texts:?}"
    );
}

#[gtk::test]
fn a_reply_to_an_agent_message_goes_with_it_until_sent_or_dropped() {
    let (window, sent) = open_replies_chat();
    let view = window.session_view();
    assert_eq!(view.reply_bar_for_test(), None);
    // Right-click → Reply.
    view.activate_on("reply", "a4");
    settle(Duration::from_millis(50));
    assert_eq!(
        view.reply_bar_for_test(),
        Some((
            "Replying to Juniper".to_owned(),
            "PR #418 is open; checks are running.".to_owned()
        ))
    );
    // Escape drops it.
    view.press_in_composer(gdk::Key::Escape);
    assert_eq!(view.reply_bar_for_test(), None);
    // A message of the person's takes none.
    view.activate_on("reply", "m2");
    settle(Duration::from_millis(50));
    assert_eq!(view.reply_bar_for_test(), None);
    // Ctrl+R replies to the latest; the prompt carries it, and the bar goes.
    view.press_reply();
    assert_eq!(
        view.reply_bar_for_test().map(|(_, line)| line),
        Some("Will do. I'll hold it for the 18:00 release.".to_owned())
    );
    view.submit("Thanks.");
    assert_eq!(view.reply_bar_for_test(), None);
    view.submit("And the changelog?");
    settle(Duration::from_millis(50));
    assert_eq!(replied_to(&sent), [Some("a5".to_owned()), None]);
    // On its way, the reply quotes what it answers.
    let texts = view.transcript_texts();
    let at = texts
        .iter()
        .position(|text| text == "Thanks.")
        .expect("sent");
    assert_eq!(
        texts[at - 1],
        "Will do. I'll hold it for the 18:00 release."
    );
}

#[gtk::test]
fn n_replies_shows_the_message_with_only_its_replies_and_replies_to_it() {
    let (window, sent) = open_replies_chat();
    let view = window.session_view();
    view.activate_on("open-replies", "m1");
    settle(Duration::from_millis(50));
    let (title, subtitle) = view.thread_bar_for_test().expect("the replies' bar");
    assert_eq!(title, "Replies");
    assert!(subtitle.starts_with("To your message at "), "{subtitle}");
    let texts = view.transcript_texts();
    for wanted in [
        "Morning! Three things:",
        "14 days.",
        "PR #418 is open",
        "4 replies",
        // What the person said to a reply there, and the agent's answer to it.
        "ship it to production",
        "Will do.",
    ] {
        assert!(has(&texts, wanted), "{wanted} in {texts:?}");
    }
    assert_eq!(view.placeholder_for_test(), "Reply to your message");
    view.submit("Thanks for all three.");
    // A reply picked there goes to its message instead.
    view.activate_on("reply", "a3");
    settle(Duration::from_millis(50));
    view.submit("Make it 21 days.");
    settle(Duration::from_millis(50));
    // Both stay in the view as they go.
    let texts = view.transcript_texts();
    for sent in ["Thanks for all three.", "Make it 21 days."] {
        assert!(has(&texts, sent), "{sent} in {texts:?}");
    }
    assert_eq!(
        replied_to(&sent),
        [Some("m1".to_owned()), Some("a3".to_owned())]
    );
    // Escape goes back to the whole chat.
    view.press_in_composer(gdk::Key::Escape);
    assert_eq!(view.thread_bar_for_test(), None);
    assert_ne!(view.placeholder_for_test(), "Reply to your message");
}

#[gtk::test]
fn the_replies_view_closes_with_the_session_shown() {
    let (window, _) = open_replies_chat();
    let view = window.session_view();
    view.activate_on("open-replies", "m1");
    settle(Duration::from_millis(50));
    assert!(view.thread_bar_for_test().is_some());
    window.open(&crate::screenshots::agent_fleet().1[2].0);
    assert_eq!(view.thread_bar_for_test(), None);
}

#[gtk::test]
fn a_quote_goes_to_the_message_it_quotes_out_of_the_replies_view() {
    let (window, _) = open_replies_chat();
    let view = window.session_view();
    view.activate_on("open-replies", "m2");
    settle(Duration::from_millis(50));
    assert!(!has(&view.transcript_texts(), "14 days."));
    // The person's message there quotes a4, which the view leaves out.
    view.activate_on("go-to-message", "a4");
    settle(Duration::from_millis(50));
    assert_eq!(view.thread_bar_for_test(), None);
    assert!(has(&view.transcript_texts(), "14 days."));
}
