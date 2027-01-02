//! Sub-agents a provider runs inside a turn (Claude's `Agent` tool), as the Mac's
//! `NativeAgent`: a nested conversation, not a session. Its call shows in the transcript as a
//! card, its own items stay out of it, and the card opens the agent's page: who it is and how
//! it did, its task, its transcript and what it returned.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use herder_protocol::{Item, ItemBody, ItemId, SessionStatus, Timestamp};
use serde_json::Value;

use crate::session::{Session, duration};
use crate::transcript::{Context, hbox, vbox};

/// How an agent's run stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Running,
    Ok,
    Failed,
    /// It has no result and nothing runs: stopped, or working in the background unseen.
    Unknown,
}

/// A sub-agent, from its call and what came of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Agent {
    pub call: ItemId,
    pub title: String,
    /// The kind of agent the provider ran, such as "Explore".
    pub kind: Option<String>,
    /// The model it ran on, when the call chose one.
    pub model: Option<String>,
    pub prompt: String,
    pub outcome: Outcome,
    /// What it returned; never a background launch's acknowledgement.
    pub result: Option<String>,
    /// The provider acknowledged a background launch: the agent works on after its call.
    pub launched: bool,
    pub started: Option<Timestamp>,
    pub ended: Option<Timestamp>,
}

/// Whether the tool `name` runs a sub-agent.
pub fn is_agent(name: &str) -> bool {
    matches!(name.to_lowercase().as_str(), "agent" | "task")
}

/// Whether a tool result acknowledges a background launch, as Claude's does.
pub fn is_launch(output: &str) -> bool {
    output.starts_with("Async agent launched")
        || (output.contains("\nagentId: ") && output.contains("\noutput_file: "))
}

/// Every item of the session, with whether it is still streaming.
fn items(session: &Session) -> Vec<(&Item, bool)> {
    session
        .entries
        .iter()
        .filter_map(|entry| match entry {
            crate::session::Entry::Item(item) => Some((item, false)),
            _ => None,
        })
        .chain(session.streaming.iter().map(|item| (item, true)))
        .collect()
}

impl Agent {
    /// The agent `call` runs, when it is an agent's call.
    pub fn of(session: &Session, call: &Item) -> Option<Self> {
        let ItemBody::ToolCall { name, input } = &call.body else {
            return None;
        };
        if !is_agent(name) {
            return None;
        }
        let text = |key: &str| {
            input
                .get(key)
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
        };
        let kind = text("subagent_type");
        let requested = input
            .get("run_in_background")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let items = items(session);
        let is_result = |item: &Item| {
            item.parent_call_id == call.parent_call_id
                && matches!(&item.body, ItemBody::ToolResult { call_id, .. } if *call_id == call.id)
        };
        let running_turn = session.turn() == Some(&call.turn_id);
        let working = session.status == SessionStatus::Running;
        let last = items
            .iter()
            .rposition(|(item, _)| item.turn_id == call.turn_id && is_result(item));
        let (outcome, result, launched, ended) = match last {
            Some(at) => {
                let (last, streaming) = items[at];
                let ItemBody::ToolResult {
                    output, is_error, ..
                } = &last.body
                else {
                    return None;
                };
                let launched = !is_error && !streaming && (requested || is_launch(output));
                // A background agent's real result comes later, usually in a turn of its own;
                // the search stops where a later call reuses the id.
                let completion = launched
                    .then(|| {
                        items[at + 1..]
                            .iter()
                            .take_while(|(item, _)| item.id != call.id)
                            .find(|(item, _)| is_result(item))
                    })
                    .flatten();
                match completion {
                    Some((done, streaming)) => {
                        let ItemBody::ToolResult {
                            output, is_error, ..
                        } = &done.body
                        else {
                            return None;
                        };
                        let outcome = if *streaming {
                            Outcome::Running
                        } else if *is_error {
                            Outcome::Failed
                        } else {
                            Outcome::Ok
                        };
                        (
                            outcome,
                            Some(output.clone()),
                            true,
                            session.added_at(&done.id),
                        )
                    }
                    None => {
                        let outcome = if streaming {
                            Outcome::Running
                        } else if *is_error {
                            Outcome::Failed
                        } else if !launched {
                            Outcome::Ok
                        } else if working || running_turn {
                            Outcome::Running
                        } else {
                            Outcome::Unknown
                        };
                        let result = (!launched).then(|| output.clone());
                        let ended = (!launched).then(|| session.added_at(&last.id)).flatten();
                        (outcome, result, launched, ended)
                    }
                }
            }
            None => (
                if running_turn {
                    Outcome::Running
                } else {
                    Outcome::Unknown
                },
                None,
                false,
                None,
            ),
        };
        Some(Self {
            call: call.id.clone(),
            title: text("description")
                .or_else(|| kind.clone())
                .unwrap_or_else(|| "Sub-agent".to_owned()),
            kind,
            model: text("model"),
            prompt: text("prompt").unwrap_or_default(),
            outcome,
            result,
            launched,
            started: session.added_at(&call.id),
            ended,
        })
    }

    /// The agent the call `id` ran.
    pub fn find(session: &Session, id: &ItemId) -> Option<Self> {
        items(session)
            .into_iter()
            .find(|(item, _)| item.id == *id)
            .and_then(|(item, _)| Self::of(session, item))
    }

    /// Its own items, oldest first, with whether each still streams.
    pub fn items<'s>(&self, session: &'s Session) -> Vec<(&'s Item, bool)> {
        items(session)
            .into_iter()
            .filter(|(item, _)| item.parent_call_id.as_ref() == Some(&self.call))
            .collect()
    }

    pub fn status(&self) -> &'static str {
        match (self.outcome, self.launched) {
            (Outcome::Running, true) => "Running in the background",
            (Outcome::Running, false) => "Working",
            (Outcome::Ok, _) => "Completed",
            (Outcome::Failed, _) => "Failed",
            (Outcome::Unknown, true) => "In the background",
            (Outcome::Unknown, false) => "Stopped without a result",
        }
    }

    /// The status as a badge: a word and the style class of its colour.
    pub fn badge(&self) -> (&'static str, &'static str) {
        match (self.outcome, self.launched) {
            (Outcome::Running, true) => ("Background", "state-running"),
            (Outcome::Running, false) => ("Working", "state-running"),
            (Outcome::Ok, _) => ("Completed", "state-done"),
            (Outcome::Failed, _) => ("Failed", "state-error"),
            (Outcome::Unknown, true) => ("Background", "state-waiting"),
            (Outcome::Unknown, false) => ("Stopped", "state-waiting"),
        }
    }

    /// Seconds it ran: to its result, or until `now` while it runs.
    pub fn took(&self, now: Timestamp) -> Option<i64> {
        let end = self
            .ended
            .or_else(|| (self.outcome == Outcome::Running).then_some(now))?;
        Some((end.as_second() - self.started?.as_second()).max(0))
    }
}

/// The agent's call as a card in the transcript: its title and state, opening its page.
pub fn card(agent: &Agent, open: &Rc<dyn Fn(ItemId)>) -> gtk::Button {
    let row = hbox(12);
    let (_, class) = agent.badge();
    let mark = gtk::Image::from_icon_name("system-run-symbolic");
    mark.add_css_class("agent-mark");
    mark.add_css_class(class);
    row.append(&mark);
    let texts = vbox(3);
    texts.set_hexpand(true);
    texts.append(
        &gtk::Label::builder()
            .label(&agent.title)
            .xalign(0.0)
            .wrap(true)
            .lines(2)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["heading"])
            .build(),
    );
    texts.append(
        &gtk::Label::builder()
            .label(agent.status())
            .xalign(0.0)
            .css_classes(["caption", "dim-label"])
            .build(),
    );
    row.append(&texts);
    match agent.outcome {
        Outcome::Running => row.append(&gtk::Spinner::builder().spinning(true).build()),
        Outcome::Failed => {
            let icon = gtk::Image::from_icon_name("dialog-error-symbolic");
            icon.add_css_class("state-error");
            row.append(&icon);
        }
        _ => {}
    }
    let chevron = gtk::Image::from_icon_name("go-next-symbolic");
    chevron.add_css_class("dim-label");
    row.append(&chevron);
    let button = gtk::Button::builder()
        .child(&row)
        .tooltip_text(format!(
            "Open sub-agent: {}, {}",
            agent.title,
            agent.status()
        ))
        .css_classes(["agent-card"])
        .build();
    let open = Rc::clone(open);
    let call = agent.call.clone();
    button.connect_clicked(move |_| open(call.clone()));
    button
}

/// A sub-agent's page, over its conversation. Cheap to clone.
// screen: native-agent
#[derive(Clone)]
pub struct AgentPage {
    dialog: adw::Dialog,
    call: ItemId,
    content: gtk::Box,
    /// What the page was drawn from, to draw it again only when that changes.
    drawn: Rc<RefCell<String>>,
    /// Whether the task shows whole.
    expanded: Rc<RefCell<bool>>,
}

impl AgentPage {
    /// The page of the agent the call `call` ran, shown over `over`.
    pub fn open(over: &impl IsA<gtk::Widget>, call: ItemId) -> Self {
        let content = vbox(0);
        let view = adw::ToolbarView::new();
        view.add_top_bar(&adw::HeaderBar::new());
        view.set_content(Some(&content));
        let dialog = adw::Dialog::builder()
            .child(&view)
            .title("Sub-agent")
            .content_width(760)
            .content_height(680)
            .build();
        let page = Self {
            dialog,
            call,
            content,
            drawn: Rc::default(),
            expanded: Rc::default(),
        };
        page.dialog.present(Some(over.as_ref()));
        page
    }

    pub fn dialog(&self) -> &adw::Dialog {
        &self.dialog
    }

    /// Draws the page from the session `cx` shows, when what it shows changed.
    pub fn show(&self, cx: &Context) {
        let agent = Agent::find(cx.session, &self.call);
        let items = agent
            .as_ref()
            .map(|agent| agent.items(cx.session))
            .unwrap_or_default();
        let signature = format!(
            "{agent:?} {} {:?}",
            self.expanded.borrow(),
            items
                .iter()
                .map(|(item, streaming)| (
                    &item.id,
                    *streaming,
                    crate::transcript::signature(
                        cx.session,
                        &crate::session::Entry::Item((*item).clone())
                    ),
                    match &item.body {
                        ItemBody::AssistantMessage { text } | ItemBody::Reasoning { text } =>
                            text.len(),
                        _ => 0,
                    }
                ))
                .collect::<Vec<_>>()
        );
        if *self.drawn.borrow() == signature {
            return;
        }
        *self.drawn.borrow_mut() = signature;
        while let Some(child) = self.content.first_child() {
            self.content.remove(&child);
        }
        let Some(agent) = agent else {
            let gone = adw::StatusPage::builder()
                .description("This sub-agent is no longer available.")
                .vexpand(true)
                .build();
            self.content.append(&gone);
            return;
        };
        self.content.append(&header(&agent));
        self.content
            .append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let column = vbox(24);
        column.add_css_class("agent-page");
        if !agent.prompt.is_empty() {
            column.append(&section("Task", None, &self.task(&agent.prompt)));
        }
        let transcript = vbox(16);
        transcript.add_css_class("transcript");
        let drawn: Vec<gtk::Widget> = items
            .iter()
            .filter_map(|(item, streaming)| crate::transcript::item(cx, item, *streaming))
            .collect();
        if drawn.is_empty() {
            transcript.append(
                &gtk::Label::builder()
                    .label(if agent.outcome == Outcome::Running && !agent.launched {
                        "Waiting for the agent’s first message…"
                    } else {
                        "No messages from this agent were recorded."
                    })
                    .xalign(0.0)
                    .css_classes(["dim-label"])
                    .build(),
            );
        }
        for widget in &drawn {
            transcript.append(widget);
        }
        let count = (!drawn.is_empty()).then_some(drawn.len());
        column.append(&section("Transcript", count, &transcript));
        let heading = if agent.outcome == Outcome::Failed {
            "Error"
        } else {
            "Result"
        };
        column.append(&section(heading, None, &result(&agent)));
        column.append(
            &gtk::Label::builder()
                .label(
                    "The parent conversation manages this agent. Answer it or steer it from there.",
                )
                .xalign(0.0)
                .wrap(true)
                .css_classes(["caption", "dim-label"])
                .build(),
        );
        let clamp = adw::Clamp::builder()
            .maximum_size(760)
            .child(&column)
            .build();
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&clamp)
            .build();
        self.content.append(&scroller);
    }

    /// The task the parent gave, folded to six lines when long.
    fn task(&self, prompt: &str) -> gtk::Widget {
        let long = prompt.chars().count() > 420 || prompt.split('\n').count() > 6;
        let expanded = *self.expanded.borrow();
        let card = vbox(10);
        card.add_css_class("agent-box");
        let label = gtk::Label::builder()
            .label(prompt)
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .selectable(true)
            .build();
        if long && !expanded {
            label.set_lines(6);
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        }
        card.append(&label);
        if long {
            let toggle = gtk::Button::builder()
                .child(
                    &adw::ButtonContent::builder()
                        .label(if expanded { "Show less" } else { "Show more" })
                        .icon_name(if expanded {
                            "pan-up-symbolic"
                        } else {
                            "pan-down-symbolic"
                        })
                        .build(),
                )
                .halign(gtk::Align::Start)
                .css_classes(["flat", "caption-heading"])
                .build();
            let shown = Rc::clone(&self.expanded);
            let column = card.clone();
            let label = label.clone();
            toggle.connect_clicked(move |toggle| {
                let open = !*shown.borrow();
                *shown.borrow_mut() = open;
                label.set_lines(if open { -1 } else { 6 });
                label.set_ellipsize(if open {
                    gtk::pango::EllipsizeMode::None
                } else {
                    gtk::pango::EllipsizeMode::End
                });
                if let Some(content) = toggle.child().and_downcast::<adw::ButtonContent>() {
                    content.set_label(if open { "Show less" } else { "Show more" });
                    content.set_icon_name(if open {
                        "pan-up-symbolic"
                    } else {
                        "pan-down-symbolic"
                    });
                }
                column.queue_resize();
            });
            card.append(&toggle);
        }
        card.upcast()
    }

    /// The page's texts, for tests.
    #[cfg(test)]
    pub fn texts(&self) -> Vec<String> {
        crate::transcript::texts(self.content.upcast_ref())
    }
}

/// Who the agent is and how it did: kind and model, title, badge and run time.
fn header(agent: &Agent) -> gtk::Box {
    let row = hbox(14);
    row.add_css_class("agent-header");
    let (badge, class) = agent.badge();
    let mark = gtk::Image::from_icon_name("system-run-symbolic");
    mark.set_pixel_size(22);
    mark.add_css_class("agent-mark");
    mark.add_css_class(class);
    row.append(&mark);
    let texts = vbox(4);
    texts.set_hexpand(true);
    let what = hbox(6);
    what.add_css_class("caption-heading");
    what.append(
        &gtk::Label::builder()
            .label(agent.kind.as_deref().unwrap_or("Sub-agent"))
            .css_classes(["dim-label"])
            .build(),
    );
    if let Some(model) = &agent.model {
        what.append(
            &gtk::Label::builder()
                .label("·")
                .css_classes(["dim-label"])
                .build(),
        );
        what.append(
            &gtk::Label::builder()
                .label(model)
                .css_classes(["dim-label"])
                .build(),
        );
    }
    texts.append(&what);
    texts.append(
        &gtk::Label::builder()
            .label(&agent.title)
            .xalign(0.0)
            .wrap(true)
            .lines(2)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["title-3"])
            .build(),
    );
    row.append(&texts);
    let side = vbox(6);
    side.set_valign(gtk::Align::Center);
    let pill = gtk::Label::builder()
        .label(badge)
        .halign(gtk::Align::End)
        .tooltip_text(agent.status())
        .css_classes(["agent-badge", class])
        .build();
    side.append(&pill);
    if let Some(took) = agent.took(Timestamp::now()) {
        let time = hbox(4);
        time.set_halign(gtk::Align::End);
        time.set_tooltip_text(Some("Time the agent ran"));
        time.add_css_class("dim-label");
        time.add_css_class("caption");
        time.append(&gtk::Image::from_icon_name("alarm-symbolic"));
        time.append(
            &gtk::Label::builder()
                .label(duration(took))
                .css_classes(["numeric"])
                .build(),
        );
        side.append(&time);
    }
    row.append(&side);
    row
}

/// What the agent returned, as Markdown; else where its result stands.
fn result(agent: &Agent) -> gtk::Widget {
    if let Some(result) = agent.result.as_deref().filter(|r| !r.is_empty()) {
        let card = vbox(0);
        card.add_css_class("agent-box");
        if agent.outcome == Outcome::Failed {
            card.add_css_class("failed");
        }
        card.append(&crate::transcript::assistant(result, false));
        return card.upcast();
    }
    let (icon, text) = match (agent.outcome, agent.launched) {
        (Outcome::Running, false) => (
            "",
            "Working. The result appears here when the agent finishes.",
        ),
        (Outcome::Running, true) => (
            "weather-clear-night-symbolic",
            "Running in the background. The parent conversation gets the result when the agent finishes.",
        ),
        (Outcome::Unknown, true) => (
            "mail-inbox-symbolic",
            "Launched in the background. herder has not recorded its result; the parent conversation gets it when the agent finishes.",
        ),
        (Outcome::Ok, _) => ("object-select-symbolic", "Completed without a result."),
        (Outcome::Failed, _) => ("dialog-error-symbolic", "Failed without saying why."),
        (Outcome::Unknown, false) => ("media-playback-stop-symbolic", "Stopped without a result."),
    };
    let row = hbox(10);
    row.add_css_class("agent-box");
    row.add_css_class("pending-result");
    if icon.is_empty() {
        row.append(&gtk::Spinner::builder().spinning(true).build());
    } else {
        row.append(&gtk::Image::from_icon_name(icon));
    }
    row.append(
        &gtk::Label::builder()
            .label(text)
            .xalign(0.0)
            .wrap(true)
            .hexpand(true)
            .build(),
    );
    row.add_css_class("dim-label");
    row.upcast()
}

/// A section: its heading, with a count, over its content.
fn section(title: &str, count: Option<usize>, content: &impl IsA<gtk::Widget>) -> gtk::Box {
    let column = vbox(10);
    let heading = hbox(6);
    heading.append(
        &gtk::Label::builder()
            .label(title)
            .xalign(0.0)
            .css_classes(["heading"])
            .build(),
    );
    if let Some(count) = count {
        heading.append(
            &gtk::Label::builder()
                .label(count.to_string())
                .css_classes(["dim-label", "numeric"])
                .build(),
        );
    }
    column.append(&heading);
    column.append(content);
    column
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_background_launch_is_told_from_a_result() {
        assert!(is_launch("Async agent launched successfully.\nagentId: a1"));
        assert!(is_launch("Started.\nagentId: a1\noutput_file: /tmp/x"));
        assert!(!is_launch("The router lives in src/api.rs."));
        assert!(is_agent("Agent") && is_agent("Task") && !is_agent("Bash"));
    }
}
