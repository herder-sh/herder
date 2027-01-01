//! The person's pending asks (`docs/specs/asks.md`, Where the asks show): every open question
//! or approval request that waits for them, as each connected hub lists it in
//! `Machine::pending_asks`. One list feeds the Tasks board's Needs you column, a project's
//! list, the Sessions list's Needs you group, the agent's line and the desktop notifications,
//! so an answer anywhere clears the ask everywhere.
//!
//! An ask is answered in place with `answer_ask`, which the hub forwards to the session's
//! host: Allow or Deny for an approval, a choice or a reply for a question. A secret's
//! request opens its session, whose own sheet takes the value.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{glib, pango};
use herder_client_core::Machine;
use herder_protocol::{
    Answer, ApprovalDecision, AskRequest, CommandBody, HostId, PendingAsk, SessionAnswerBody,
    SessionId, Timestamp,
};

use crate::session_view::Sender;

/// An ask, with the hub that listed it and answers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubAsk {
    pub hub: HostId,
    pub ask: PendingAsk,
}

/// Which ask: its session and its request's id.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AskId {
    pub host_id: HostId,
    pub session_id: SessionId,
    pub request: String,
}

impl HubAsk {
    pub fn id(&self) -> AskId {
        let request = match &self.ask.request {
            AskRequest::Approval { approval_id, .. } => format!("approval:{approval_id}"),
            AskRequest::Question { question_id, .. } => format!("question:{question_id}"),
        };
        AskId {
            host_id: self.ask.host_id.clone(),
            session_id: self.ask.session_id.clone(),
            request,
        }
    }

    /// Which ask, for what is typed to it. A request's id alone may come again: Claude's start
    /// over with each of a session's CLI processes.
    fn draft_key(&self) -> (AskId, Timestamp) {
        (self.id(), self.ask.asked_at)
    }

    /// The session's title, else "Session".
    pub fn title(&self) -> String {
        self.ask
            .title
            .clone()
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| "Session".to_owned())
    }
}

/// The connected hubs this device is on.
fn hubs(machines: &[Machine]) -> impl Iterator<Item = &Machine> {
    crate::tasks::hubs(machines).into_iter()
}

/// Whether a connected hub lists the asks of the sessions on `host`: the hub itself, or one
/// of its hosts. A machine no hub covers keeps saying its own requests.
pub fn covers(machines: &[Machine], host: &HostId) -> bool {
    hubs(machines).any(|hub| hub.host_id == *host || hub.hosts.iter().any(|h| h.host_id == *host))
}

/// Every ask the connected hubs list, each once, oldest first.
pub fn all(machines: &[Machine]) -> Vec<HubAsk> {
    let mut seen = HashSet::new();
    let mut asks: Vec<HubAsk> = hubs(machines)
        .flat_map(|hub| {
            hub.pending_asks.iter().map(|ask| HubAsk {
                hub: hub.host_id.clone(),
                ask: ask.clone(),
            })
        })
        .filter(|ask| seen.insert(ask.id()))
        .collect();
    asks.sort_by(|a, b| {
        a.ask
            .asked_at
            .cmp(&b.ask.asked_at)
            .then_with(|| a.id().cmp(&b.id()))
    });
    asks
}

/// What an ask says, in one line: the approval's summary or the question's first line, its
/// inline Markdown marks dropped.
pub fn line(ask: &PendingAsk) -> String {
    let text = match &ask.request {
        AskRequest::Approval { summary, .. } => summary,
        AskRequest::Question { text, .. } => text,
    };
    let line = crate::markdown::plain(crate::session::first_line(text));
    let line = line.trim();
    if line.is_empty() {
        match &ask.request {
            AskRequest::Approval { .. } => "Needs your approval".to_owned(),
            AskRequest::Question { .. } => "Asks you a question".to_owned(),
        }
    } else {
        line.to_owned()
    }
}

/// An ask's glyph.
pub fn icon(ask: &PendingAsk) -> &'static str {
    match &ask.request {
        AskRequest::Approval { .. } => "security-high-symbolic",
        AskRequest::Question { .. } => "dialog-question-symbolic",
    }
}

/// How an ask is answered in place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Way {
    /// Deny and Allow.
    Decide,
    /// A button per choice.
    Choices(Vec<String>),
    /// A reply field.
    Reply,
    /// Open the session: a secret's request, whose value only its sheet takes, or a question
    /// of several choices.
    Open,
}

pub fn way(ask: &PendingAsk) -> Way {
    match &ask.request {
        AskRequest::Approval {
            secret,
            secret_request,
            ..
        } if secret.is_some() || secret_request.is_some() => Way::Open,
        AskRequest::Approval { .. } => Way::Decide,
        AskRequest::Question { multi_select, .. } if *multi_select => Way::Open,
        AskRequest::Question { choices, .. } if choices.is_empty() => Way::Reply,
        AskRequest::Question { choices, .. } => Way::Choices(choices.clone()),
    }
}

/// What a person does about an ask, besides opening it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Decide(ApprovalDecision),
    Choose(u32),
    Text(String),
}

impl Reply {
    fn body(&self, ask: &PendingAsk) -> Option<SessionAnswerBody> {
        Some(match (&ask.request, self) {
            (AskRequest::Approval { approval_id, .. }, Reply::Decide(decision)) => {
                SessionAnswerBody::Approval {
                    approval_id: approval_id.clone(),
                    decision: *decision,
                }
            }
            (AskRequest::Question { question_id, .. }, Reply::Choose(index)) => {
                SessionAnswerBody::Question {
                    question_id: question_id.clone(),
                    answer: Answer::Choice { index: *index },
                }
            }
            (AskRequest::Question { question_id, .. }, Reply::Text(text)) => {
                SessionAnswerBody::Question {
                    question_id: question_id.clone(),
                    answer: Answer::Text { text: text.clone() },
                }
            }
            _ => return None,
        })
    }
}

/// Where an answer to an ask stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Standing {
    /// Sent, and not refused: its buttons stay off until the ask leaves the list.
    pub sending: bool,
    /// Why the last answer did not go, briefly.
    pub error: Option<String>,
}

/// What opens an ask's session.
pub type OpenAsk = Rc<dyn Fn(&HubAsk)>;

#[derive(Default)]
struct Inner {
    sender: Option<Sender>,
    open: Option<OpenAsk>,
    standing: HashMap<AskId, Standing>,
    /// What is typed in each reply field, kept as the surfaces draw it again until an answer
    /// to its ask was taken.
    drafts: HashMap<(AskId, Timestamp), String>,
    changed: Vec<Rc<dyn Fn()>>,
}

/// How long an answer the hub took keeps its ask's buttons off while the ask stays listed.
const SENT_HOLD: std::time::Duration = std::time::Duration::from_secs(15);

/// Sends the answers to asks, and keeps where each stands for every surface that shows it.
/// Cheap to clone.
#[derive(Clone, Default)]
pub struct Answers(Rc<RefCell<Inner>>);

impl Answers {
    pub fn set_sender(&self, sender: Sender) {
        self.0.borrow_mut().sender = Some(sender);
    }

    /// What opens an ask's session.
    pub fn set_open(&self, open: OpenAsk) {
        self.0.borrow_mut().open = Some(open);
    }

    /// Told each time an answer's standing changes.
    pub fn connect_changed(&self, changed: Rc<dyn Fn()>) {
        self.0.borrow_mut().changed.push(changed);
    }

    pub fn standing(&self, id: &AskId) -> Standing {
        self.0
            .borrow()
            .standing
            .get(id)
            .cloned()
            .unwrap_or_default()
    }

    /// Forgets where the answers to asks no longer listed stand. What is typed stays: a hub
    /// that is away lists no asks, and lists them again once it is back.
    pub fn keep_only(&self, asks: &[HubAsk]) {
        let ids: HashSet<AskId> = asks.iter().map(HubAsk::id).collect();
        let mut inner = self.0.borrow_mut();
        inner.standing.retain(|id, _| ids.contains(id));
    }

    fn draft(&self, ask: &HubAsk) -> String {
        let inner = self.0.borrow();
        inner
            .drafts
            .get(&ask.draft_key())
            .cloned()
            .unwrap_or_default()
    }

    fn set_draft(&self, ask: &HubAsk, text: String) {
        let mut inner = self.0.borrow_mut();
        if text.is_empty() {
            inner.drafts.remove(&ask.draft_key());
        } else {
            inner.drafts.insert(ask.draft_key(), text);
        }
    }

    pub fn open(&self, ask: &HubAsk) {
        let open = self.0.borrow().open.clone();
        if let Some(open) = open {
            open(ask);
        }
    }

    /// Sends `reply` to `ask` through the hub that listed it.
    pub fn answer(&self, ask: &HubAsk, reply: &Reply) {
        let Some(answer) = reply.body(&ask.ask) else {
            return;
        };
        let Some(sender) = self.0.borrow().sender.clone() else {
            return;
        };
        let id = ask.id();
        self.set(
            &id,
            Standing {
                sending: true,
                error: None,
            },
        );
        let sent = sender(
            ask.hub.clone(),
            CommandBody::AnswerAsk {
                host_id: ask.ask.host_id.clone(),
                session_id: ask.ask.session_id.clone(),
                answer,
            },
        );
        let (answers, ask) = (self.clone(), ask.clone());
        glib::spawn_future_local(async move {
            match sent.await {
                Err(why) => answers.set_if_sending(
                    &id,
                    Standing {
                        sending: false,
                        error: Some(refusal(&why)),
                    },
                ),
                // Taken: the ask leaves the list once its host has the answer. Should it stay,
                // its buttons come back.
                Ok(_) => {
                    answers.set_draft(&ask, String::new());
                    let answers = answers.clone();
                    glib::timeout_add_local_once(SENT_HOLD, move || {
                        answers.set_if_sending(&id, Standing::default());
                    });
                }
            }
        });
    }

    /// Sets `id`'s standing while its answer is on its way, and not once the ask left.
    fn set_if_sending(&self, id: &AskId, standing: Standing) {
        let sending = self
            .0
            .borrow()
            .standing
            .get(id)
            .is_some_and(|standing| standing.sending);
        if sending {
            self.set(id, standing);
        }
    }

    fn set(&self, id: &AskId, standing: Standing) {
        let changed = {
            let mut inner = self.0.borrow_mut();
            inner.standing.insert(id.clone(), standing);
            inner.changed.clone()
        };
        for changed in changed {
            changed();
        }
    }
}

/// Why an answer did not go, in a few words.
pub fn refusal(why: &str) -> String {
    let why = why.trim().trim_end_matches('.');
    if why.is_empty() {
        "Couldn’t send the answer.".to_owned()
    } else {
        format!("Couldn’t send the answer: {why}.")
    }
}

/// A small plain button, as the board's.
fn small(label: &str) -> gtk::Button {
    let button = gtk::Button::with_label(label);
    button.add_css_class("tasks-small");
    button.set_valign(gtk::Align::Center);
    button
}

/// An ask's answer, in place: its buttons or reply field, and why the last answer did not go.
/// While an answer is on its way, nothing in it can be pressed.
pub fn answer_widget(ask: &HubAsk, answers: &Answers) -> gtk::Box {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 4);
    root.add_css_class("ask-answers");
    let standing = answers.standing(&ask.id());
    // Deny and Allow, or Open, side by side; choices one under another, each as wide as
    // its words.
    let vertical = matches!(way(&ask.ask), Way::Choices(_));
    let controls = gtk::Box::new(
        if vertical {
            gtk::Orientation::Vertical
        } else {
            gtk::Orientation::Horizontal
        },
        6,
    );
    controls.set_halign(gtk::Align::Start);
    controls.set_sensitive(!standing.sending);
    let push = |widget: &gtk::Widget| {
        widget.set_halign(gtk::Align::Start);
        controls.append(widget);
    };
    match way(&ask.ask) {
        Way::Decide => {
            // Deny, then Allow: the affirmative button last, as GNOME, Mac and web have it.
            for (label, decision) in [
                ("Deny", ApprovalDecision::Deny),
                ("Allow", ApprovalDecision::Allow),
            ] {
                let button = small(label);
                let (answers, ask) = (answers.clone(), ask.clone());
                button.connect_clicked(move |_| answers.answer(&ask, &Reply::Decide(decision)));
                push(button.upcast_ref());
            }
        }
        Way::Choices(choices) => {
            for (index, choice) in (0u32..).zip(&choices) {
                let button = small(choice);
                if let Some(label) = button.child().and_downcast::<gtk::Label>() {
                    label.set_ellipsize(pango::EllipsizeMode::End);
                    label.set_max_width_chars(28);
                }
                button.set_tooltip_text(Some(choice));
                let (answers, ask) = (answers.clone(), ask.clone());
                button.connect_clicked(move |_| answers.answer(&ask, &Reply::Choose(index)));
                push(button.upcast_ref());
            }
        }
        Way::Reply => {
            let entry = gtk::Entry::builder()
                .placeholder_text("Reply")
                .hexpand(true)
                .build();
            entry.add_css_class("ask-reply");
            entry.set_widget_name(&notification_id(&ask.id()));
            entry.update_property(&[gtk::accessible::Property::Label("Your answer")]);
            entry.set_text(&answers.draft(ask));
            let send = small("Send");
            send.set_sensitive(!entry.text().trim().is_empty());
            let enabling = send.clone();
            let (kept, asked) = (answers.clone(), ask.clone());
            entry.connect_changed(move |entry| {
                enabling.set_sensitive(!entry.text().trim().is_empty());
                kept.set_draft(&asked, entry.text().to_string());
            });
            let sending = {
                let (answers, ask, entry) = (answers.clone(), ask.clone(), entry.clone());
                move || {
                    let text = entry.text().trim().to_owned();
                    if !text.is_empty() {
                        answers.answer(&ask, &Reply::Text(text));
                    }
                }
            };
            let activated = sending.clone();
            entry.connect_activate(move |_| activated());
            send.connect_clicked(move |_| sending());
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            line.set_sensitive(!standing.sending);
            line.append(&entry);
            line.append(&send);
            root.append(&line);
        }
        Way::Open => {
            let button = small("Open");
            let (answers, ask) = (answers.clone(), ask.clone());
            button.connect_clicked(move |_| answers.open(&ask));
            push(button.upcast_ref());
        }
    }
    if controls.first_child().is_some() {
        root.append(&controls);
    }
    // A press on a button that is off is not the card's.
    let swallow = gtk::GestureClick::new();
    swallow.connect_pressed(|gesture, _, _, _| {
        gesture.set_state(gtk::EventSequenceState::Claimed);
    });
    root.add_controller(swallow);
    if let Some(error) = &standing.error {
        let label = gtk::Label::builder()
            .label(error)
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .build();
        label.add_css_class("tasks-meta");
        label.add_css_class("error");
        root.append(&label);
    }
    root
}

/// The reply field that has the focus under `within`, by its name, to give it the focus
/// again once `within` is drawn anew.
pub fn focused_reply(within: &impl IsA<gtk::Widget>) -> Option<(String, i32)> {
    let focus = within.as_ref().root()?.focus()?;
    let entry = focus
        .downcast_ref::<gtk::Entry>()
        .cloned()
        .or_else(|| focus.ancestor(gtk::Entry::static_type()).and_downcast())?;
    (entry.has_css_class("ask-reply") && entry.is_ancestor(within.as_ref()))
        .then(|| (entry.widget_name().to_string(), entry.position()))
}

/// Gives the focus back to the reply field `name` under `within`, the cursor where it was.
pub fn refocus(within: &impl IsA<gtk::Widget>, focused: Option<(String, i32)>) {
    let Some((name, position)) = focused else {
        return;
    };
    let mut entries: Vec<gtk::Entry> = Vec::new();
    collect(within.as_ref(), &mut entries);
    if let Some(entry) = entries
        .into_iter()
        .find(|e| e.widget_name() == name.as_str())
    {
        entry.grab_focus_without_selecting();
        entry.set_position(position);
    }
}

fn collect(widget: &gtk::Widget, found: &mut Vec<gtk::Entry>) {
    if let Some(entry) = widget.downcast_ref::<gtk::Entry>() {
        found.push(entry.clone());
        return;
    }
    let mut child = widget.first_child();
    while let Some(next) = child {
        collect(&next, found);
        child = next.next_sibling();
    }
}

/// An ask as a row of a list: the session that asks, bold, and how long ago; the ask's line
/// under it, then the session's project where the list does not say it; and its answer. It
/// sits in a `task-card` list, as the sessions do, and its title opens the session.
// screen: ask-row
pub fn row(ask: &HubAsk, answers: &Answers, place: &str, now: Timestamp) -> gtk::ListBoxRow {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    line.add_css_class("task-row");
    line.add_css_class("ask-row");
    let glyph = gtk::Image::from_icon_name(icon(&ask.ask));
    glyph.add_css_class("dim-label");
    glyph.set_valign(gtk::Align::Start);
    glyph.set_width_request(18);
    line.append(&glyph);
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let session = gtk::Button::builder()
        .child(
            &gtk::Label::builder()
                .label(ask.title())
                .xalign(0.0)
                .ellipsize(pango::EllipsizeMode::End)
                .css_classes(["row-title"])
                .build(),
        )
        .halign(gtk::Align::Start)
        .hexpand(true)
        .tooltip_text("Open the session")
        .css_classes(["flat", "ask-session"])
        .build();
    let (answers_open, opened) = (answers.clone(), ask.clone());
    session.connect_clicked(move |_| answers_open.open(&opened));
    top.append(&session);
    let age = gtk::Label::new(Some(&crate::lists::age(ask.ask.asked_at, now)));
    age.add_css_class("meta");
    top.append(&age);
    text.append(&top);
    // What it asks, under the session's title, as a session's summary sits.
    let asked = gtk::Label::builder()
        .label(self::line(&ask.ask))
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .css_classes(["summary", "dim-label"])
        .build();
    text.append(&asked);
    if !place.is_empty() {
        let meta = gtk::Label::builder()
            .label(place)
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::End)
            .css_classes(["meta"])
            .build();
        text.append(&meta);
    }
    text.append(&answer_widget(ask, answers));
    line.append(&text);
    gtk::ListBoxRow::builder()
        .child(&line)
        .activatable(false)
        .selectable(false)
        .build()
}

/// What changed in the hubs' lists since they were last taken.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// The asks that newly joined a list: each gets a notification.
    pub fresh: Vec<HubAsk>,
    /// The asks no list has any longer: their notifications are taken back.
    pub gone: Vec<AskId>,
}

/// Which asks to post a notification for: those that newly join a hub's list while this
/// device is connected to it. What already waited when it connected (asked before then) posts
/// nothing.
#[derive(Default)]
pub struct Notices {
    /// Per hub, when this device first saw it connected, and the asks it listed last.
    known: HashMap<HostId, (Timestamp, HashSet<AskId>)>,
}

impl Notices {
    /// Takes the asks the hubs list `now`. A hub that is not connected keeps what it listed,
    /// and its notifications stay.
    pub fn take(&mut self, machines: &[Machine], now: Timestamp) -> Changes {
        let mut fresh = Vec::new();
        let mut gone = Vec::new();
        let connected: Vec<&Machine> = hubs(machines).collect();
        let mut listed: HashSet<AskId> = HashSet::new();
        for hub in &connected {
            listed.extend(hub.pending_asks.iter().map(|ask| {
                HubAsk {
                    hub: hub.host_id.clone(),
                    ask: ask.clone(),
                }
                .id()
            }));
        }
        let previously: HashSet<AskId> = self
            .known
            .values()
            .flat_map(|(_, ids)| ids.iter().cloned())
            .collect();
        for hub in connected {
            let (since, before) = self
                .known
                .entry(hub.host_id.clone())
                .or_insert_with(|| (now, HashSet::new()));
            let asks: Vec<HubAsk> = hub
                .pending_asks
                .iter()
                .map(|ask| HubAsk {
                    hub: hub.host_id.clone(),
                    ask: ask.clone(),
                })
                .collect();
            fresh.extend(
                asks.iter()
                    .filter(|ask| !before.contains(&ask.id()) && ask.ask.asked_at >= *since)
                    .cloned(),
            );
            gone.extend(before.iter().filter(|id| !listed.contains(id)).cloned());
            *before = asks.iter().map(HubAsk::id).collect();
        }
        gone.sort();
        gone.dedup();
        // Each once, though two hubs list it, and not again once any hub listed it.
        let mut seen = previously;
        fresh.retain(|ask| seen.insert(ask.id()));
        Changes { fresh, gone }
    }
}

/// The notification for `ask`: its session, and what it asks. Clicking it opens the session.
pub fn notification(ask: &HubAsk) -> gtk::gio::Notification {
    let notification = gtk::gio::Notification::new(&ask.title());
    notification.set_body(Some(&line(&ask.ask)));
    notification.set_default_action_and_target_value(
        "app.open-ask",
        Some(
            &(
                ask.hub.as_str(),
                ask.ask.host_id.as_str(),
                ask.ask.session_id.as_str(),
            )
                .to_variant(),
        ),
    );
    notification
}

/// The id a notification for an ask is posted under: one per ask.
pub fn notification_id(id: &AskId) -> String {
    format!("ask-{}-{}-{}", id.host_id, id.session_id, id.request)
}

#[cfg(test)]
pub mod fixtures {
    //! Made-up asks: an approval and a question.

    use herder_protocol::{ApprovalId, LedgerEntryId, ProjectId, QuestionId};

    use super::*;

    pub fn approval(
        host: &str,
        session: &str,
        id: &str,
        summary: &str,
        project: &str,
        at: Timestamp,
    ) -> PendingAsk {
        PendingAsk {
            host_id: HostId::new(host),
            session_id: SessionId::new(session),
            parent: None,
            project_id: ProjectId::new(project),
            title: Some(format!("Session {session}")),
            entry_id: None,
            request: AskRequest::Approval {
                approval_id: ApprovalId::new(id),
                summary: summary.to_owned(),
                secret: None,
                secret_request: None,
            },
            reason: None,
            asked_at: at,
        }
    }

    pub fn question(
        host: &str,
        session: &str,
        id: &str,
        text: &str,
        choices: &[&str],
        project: &str,
        at: Timestamp,
    ) -> PendingAsk {
        PendingAsk {
            request: AskRequest::Question {
                question_id: QuestionId::new(id),
                text: text.to_owned(),
                choices: choices.iter().map(|c| (*c).to_owned()).collect(),
                multi_select: false,
            },
            ..approval(host, session, id, "", project, at)
        }
    }

    pub fn of_task(mut ask: PendingAsk, entry: &str) -> PendingAsk {
        ask.entry_id = Some(LedgerEntryId::new(entry));
        ask
    }

    pub fn titled(mut ask: PendingAsk, title: &str) -> PendingAsk {
        ask.title = Some(title.to_owned());
        ask
    }
}

#[cfg(test)]
mod tests {
    use herder_client_core::ConnectionState;

    use super::fixtures::{approval, question};
    use super::*;

    fn hub(id: &str, asks: Vec<PendingAsk>) -> Machine {
        let mut hub = crate::lists::tests::machine(id, id, Vec::new());
        hub.hosts = vec![herder_protocol::FleetHost {
            host_id: HostId::new("box"),
            host_name: "box".to_owned(),
            online: true,
            last_seen: at(0),
            ..serde_json::from_value(serde_json::json!({
                "host_id": "box", "host_name": "box", "online": true,
                "last_seen": "2027-01-01T00:00:00Z",
            }))
            .expect("a host")
        }];
        hub.role = Some(herder_protocol::Role::Owner);
        hub.connection = ConnectionState::Connected;
        hub.pending_asks = asks;
        hub
    }

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + seconds).expect("a time")
    }

    #[test]
    fn the_hubs_asks_are_listed_once_each_oldest_first() {
        let a = approval("box", "s1", "a1", "Run cargo test", "p", at(20));
        let q = question(
            "box",
            "s2",
            "q1",
            "Which one?\nMore",
            &["A", "B"],
            "p",
            at(10),
        );
        let machines = vec![
            hub("hub-1", vec![a.clone(), q.clone()]),
            hub("hub-2", vec![a.clone()]),
        ];
        let asks = all(&machines);
        assert_eq!(asks.len(), 2);
        assert_eq!(asks[0].ask, q);
        assert_eq!(line(&asks[0].ask), "Which one?");
        assert_eq!(asks[1].ask, a);
        assert_eq!(asks[1].hub.as_str(), "hub-1");
        // An offline hub lists nothing.
        let mut offline = machines.clone();
        for machine in &mut offline {
            machine.connection = ConnectionState::Connecting;
        }
        assert!(all(&offline).is_empty());
        assert!(!covers(&offline, &HostId::new("box")));
        assert!(covers(&machines, &HostId::new("box")));
        assert!(!covers(&machines, &HostId::new("elsewhere")));
    }

    #[test]
    fn an_asks_line_is_its_first_line_without_markdown_marks() {
        assert_eq!(
            line(&approval(
                "box",
                "s1",
                "a1",
                "Run `npm test` **now**",
                "p",
                at(0)
            )),
            "Run npm test now"
        );
        assert_eq!(
            line(&question(
                "box",
                "s1",
                "q",
                "\nShip *this* to [prod](https://x.dev)?\nIt is ready.",
                &[],
                "p",
                at(0)
            )),
            "Ship this to prod?"
        );
        assert_eq!(
            line(&approval("box", "s1", "a1", "``", "p", at(0))),
            "Needs your approval"
        );
    }

    #[test]
    fn each_ask_is_answered_its_own_way() {
        let mut secret = approval("box", "s1", "a1", "Store a key", "p", at(0));
        if let AskRequest::Approval { secret_request, .. } = &mut secret.request {
            *secret_request = Some(herder_protocol::SecretRequest {
                set: "default".to_owned(),
                name: "API_KEY".to_owned(),
                description: "The key".to_owned(),
                replaces: false,
            });
        }
        assert_eq!(way(&secret), Way::Open);
        assert_eq!(
            way(&approval("box", "s1", "a1", "Run", "p", at(0))),
            Way::Decide
        );
        assert_eq!(
            way(&question("box", "s1", "q", "Why?", &[], "p", at(0))),
            Way::Reply
        );
        assert_eq!(
            way(&question(
                "box",
                "s1",
                "q",
                "Which?",
                &["A", "B"],
                "p",
                at(0)
            )),
            Way::Choices(vec!["A".into(), "B".into()])
        );
    }

    #[test]
    fn only_an_ask_that_newly_joins_a_hubs_list_is_notified_once() {
        let a = approval("box", "s1", "a1", "Run cargo test", "p", at(0));
        let b = question("box", "s2", "q1", "Which?", &[], "p", at(50));
        let mut notices = Notices::default();
        // Connected at 10 with nothing listed yet, then the list that already waited: nothing.
        assert_eq!(
            notices.take(&[hub("hub", vec![])], at(10)),
            Changes::default()
        );
        assert_eq!(
            notices.take(&[hub("hub", vec![a.clone()])], at(11)),
            Changes::default()
        );
        let changes = notices.take(&[hub("hub", vec![a.clone(), b.clone()])], at(51));
        assert_eq!(changes.fresh.len(), 1);
        assert_eq!(changes.fresh[0].ask, b);
        // Listed again, it is not new; answered, its notification goes.
        assert_eq!(
            notices.take(&[hub("hub", vec![a.clone(), b.clone()])], at(52)),
            Changes::default()
        );
        let changes = notices.take(&[hub("hub", vec![a.clone()])], at(53));
        assert!(changes.fresh.is_empty());
        assert_eq!(changes.gone, [changes_id("hub", &b)]);
        // The hub stalls: its notifications stay, and nothing posts again once it is back.
        let mut stalled = hub("hub", vec![a.clone()]);
        stalled.connection = ConnectionState::Connecting;
        assert_eq!(notices.take(&[stalled], at(60)), Changes::default());
        assert_eq!(
            notices.take(&[hub("hub", vec![a.clone()])], at(61)),
            Changes::default()
        );
        // Listed by a second hub too, once; and a hub listing one another listed is not news.
        let c = approval("box", "s3", "a3", "Push", "p", at(90));
        assert_eq!(
            notices.take(&[hub("hub", vec![a.clone()]), hub("hub-2", vec![])], at(70)),
            Changes::default()
        );
        let changes = notices.take(
            &[
                hub("hub", vec![a.clone(), c.clone()]),
                hub("hub-2", vec![c.clone()]),
            ],
            at(91),
        );
        assert_eq!(changes.fresh.len(), 1);
        assert_eq!(
            notices.take(
                &[
                    hub("hub", vec![a.clone(), c.clone()]),
                    hub("hub-2", vec![a.clone(), c.clone()]),
                ],
                at(92),
            ),
            Changes::default()
        );
    }

    fn changes_id(hub: &str, ask: &PendingAsk) -> AskId {
        HubAsk {
            hub: HostId::new(hub),
            ask: ask.clone(),
        }
        .id()
    }

    #[test]
    fn a_refused_answer_says_so_briefly() {
        assert_eq!(
            refusal("the host is busy."),
            "Couldn’t send the answer: the host is busy."
        );
        assert_eq!(refusal(""), "Couldn’t send the answer.");
    }

    #[test]
    fn a_typed_reply_outlasts_its_hubs_absence_until_it_is_taken() {
        let ask = HubAsk {
            hub: HostId::new("hub-1"),
            ask: question("box", "s1", "q1", "Which one?", &[], "p", at(0)),
        };
        let answers = Answers::default();
        answers.set_draft(&ask, "Ship it".to_owned());
        // The hub is away, and lists nothing.
        answers.keep_only(&[]);
        assert_eq!(answers.draft(&ask), "Ship it");
        // Another question with the same id, as after the session's CLI started again.
        let mut later = ask.clone();
        later.ask.asked_at = at(60);
        assert_eq!(answers.draft(&later), "");

        let context = glib::MainContext::new();
        let sent = |result: Result<herder_protocol::CommandResult, String>| {
            answers.set_sender(Rc::new(move |_, _| {
                let result = result.clone();
                Box::pin(async move { result })
            }));
            let answering = || {
                answers.answer(&ask, &Reply::Text("Ship it".to_owned()));
                while context.iteration(false) {}
            };
            context
                .with_thread_default(answering)
                .expect("the context is this thread's");
            answers.draft(&ask)
        };
        assert_eq!(sent(Err("offline".to_owned())), "Ship it", "refused");
        assert_eq!(sent(Ok(herder_protocol::CommandResult::Applied)), "");
    }
}
