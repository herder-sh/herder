//! The personal agent's status line (`docs/specs/personal-agent.md`, Decided in P39.20): which
//! state holds, what the line says of it and how it looks, and the words of the agent's chat.
//! The Linux app and the web app draw it; neither decides any of it.

use std::collections::HashSet;

use herder_client_core::{AgentTurn, AgentView, agent_turn_after};
use herder_protocol::{
    Event, EventBody, HostId, ItemBody, LedgerEntry, LedgerStatus, PersonalAgent, QuestionId, Seq,
    SessionId, SessionStatus, Timestamp,
};
use pulldown_cmark::{Event as Mark, Options, Parser, Tag, TagEnd};

/// The longest choice the line shows as a button, in characters.
const MAX_CHOICE_CHARS: usize = 20;

/// A question waiting for the person, with the session it is answered in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub host_id: HostId,
    pub session_id: SessionId,
    pub question_id: QuestionId,
    /// The question, as Markdown.
    pub text: String,
    pub choices: Vec<String>,
    pub multi_select: bool,
    pub since: Timestamp,
}

/// What waits for the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Approval {
        session_id: SessionId,
        since: Timestamp,
    },
    Question(Ask),
}

impl Request {
    fn session_id(&self) -> &SessionId {
        match self {
            Self::Approval { session_id, .. } => session_id,
            Self::Question(ask) => &ask.session_id,
        }
    }

    fn since(&self) -> Timestamp {
        match self {
            Self::Approval { since, .. } => *since,
            Self::Question(ask) => ask.since,
        }
    }
}

/// The agent's session, as far as the line tells of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agent {
    pub status: SessionStatus,
    /// What its own session asks of the person.
    pub requests: Vec<Request>,
    /// What its helpers ask that reached the person.
    pub helper_requests: Vec<Request>,
    /// Its last message, while the person has not seen the turn it ended ([`Seen::news`]).
    pub news: Option<String>,
    /// Whether it works on something the person can see ([`Turns::working`]).
    pub working: bool,
}

/// How the line's text looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Amber: it needs the person, or cannot run.
    Attention,
    /// Red.
    Error,
    Primary,
    Tertiary,
}

/// What shows at the corner of the agent's mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Badge {
    NeedsYou,
    Error,
}

/// What the line lets the person do, besides opening the chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answers {
    None,
    /// A button for each choice of this question, which answers it.
    Choices(Ask),
    /// One button, by its label, which opens the chat.
    Chat(&'static str),
}

/// The line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub tone: Tone,
    pub badge: Option<Badge>,
    pub answers: Answers,
}

impl Line {
    fn new(text: impl Into<String>, tone: Tone, badge: Option<Badge>) -> Self {
        Self {
            text: text.into(),
            tone,
            badge,
            answers: Answers::None,
        }
    }
}

/// The line, or `None` where there is none. `hub` is what the person's hub last said of the
/// agent, `connected` whether a hub that knows the person is connected now, `agent` its listed
/// session and `following` how many sessions it follows.
pub fn line(
    hub: Option<&PersonalAgent>,
    connected: bool,
    agent: Option<&Agent>,
    following: usize,
) -> Option<Line> {
    let Some(agent) = agent else {
        // Until the hub answers, the integration may be off: no line that would go again.
        let hub = hub.filter(|hub| connected && hub.enabled)?;
        return Some(match &hub.waiting {
            Some(waiting) => Line::new(format!("Waiting: {waiting}"), Tone::Attention, None),
            None => Line::new("Starting…", Tone::Tertiary, None),
        });
    };
    let needs = Some(Badge::NeedsYou);
    // Its own first, as its chat shows them: an approval before a question.
    let own = agent
        .requests
        .iter()
        .min_by_key(|request| (matches!(request, Request::Question(_)), request.since()));
    let helpers = agent.helper_requests.iter();
    let request = own.or_else(|| helpers.min_by_key(|request| request.since()));
    Some(if let Some(Request::Question(ask)) = request {
        let of_session = |request: &&Request| *request.session_id() == ask.session_id;
        let all = agent.requests.iter().chain(&agent.helper_requests);
        let alone = all.filter(of_session).count() == 1;
        let fits = |choice: &String| choice.chars().count() <= MAX_CHOICE_CHARS;
        let inline =
            alone && !ask.multi_select && ask.choices.len() == 2 && ask.choices.iter().all(fits);
        Line {
            answers: if inline {
                Answers::Choices(ask.clone())
            } else {
                Answers::Chat("Answer")
            },
            ..Line::new(first_line(&ask.text), Tone::Attention, needs)
        }
    } else if request.is_some() {
        Line {
            answers: Answers::Chat("Review"),
            ..Line::new("Needs your approval", Tone::Attention, needs)
        }
    } else if agent.status == SessionStatus::NeedsLogin {
        Line::new("Needs sign-in", Tone::Attention, needs)
    } else if agent.status == SessionStatus::NeedsYou {
        // Its request is not here yet, or a failed turn waits for the person.
        Line::new("Needs you", Tone::Attention, needs)
    } else if agent.status == SessionStatus::Error {
        Line::new("Error", Tone::Error, Some(Badge::Error))
    } else if let Some(news) = &agent.news {
        Line::new(first_line(news), Tone::Primary, None)
    } else if agent.status == SessionStatus::WaitingForCapacity {
        Line::new("Waiting for capacity", Tone::Tertiary, None)
    } else if agent.working {
        Line::new("Working…", Tone::Tertiary, None)
    } else {
        let text = match following {
            0 => "Ready".to_owned(),
            1 => "Following 1 session".to_owned(),
            count => format!("Following {count} sessions"),
        };
        Line::new(text, Tone::Tertiary, None)
    })
}

/// How many sessions the agent follows: those on its unfinished tasks, each once.
pub fn following(entries: &[LedgerEntry]) -> usize {
    entries
        .iter()
        .filter(|entry| {
            matches!(
                entry.spec.status,
                LedgerStatus::Open
                    | LedgerStatus::Active
                    | LedgerStatus::Checking
                    | LedgerStatus::Blocked
            )
        })
        .flat_map(|entry| &entry.spec.sessions)
        .map(|session| (&session.host_id, &session.session_id))
        .collect::<HashSet<_>>()
        .len()
}

/// The turns of the agent's session, folded from its events in order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Turns {
    turn: Option<AgentTurn>,
    running: bool,
    /// The latest message of the turn, as Markdown.
    message: String,
    /// The latest reply of the turn, as Markdown: what a turn that says all in its replies
    /// came to.
    replied: String,
    /// The latest turn that ended with something for the person: its end, and its last message.
    finished: Option<(Seq, String)>,
    /// When the latest turn ended, whatever it was; 0 before any did.
    ended: Seq,
}

impl Turns {
    /// Folds in the session's next event.
    pub fn event(&mut self, event: &Event) {
        self.turn = agent_turn_after(self.turn.take(), event);
        let Some(turn) = &self.turn else { return };
        match &event.body {
            EventBody::ItemAdded { item } => {
                if let ItemBody::AssistantMessage { text } = &item.body {
                    if turn.reply.as_ref() == Some(&item.id) {
                        self.message.clone_from(text);
                    }
                    if turn.replied.as_ref() == Some(&item.id) {
                        self.replied.clone_from(text);
                    }
                }
            }
            EventBody::TurnStarted { .. } => self.running = true,
            EventBody::TurnCompleted { .. } => {
                // A turn that replied has news even when it ends `(quiet)`: its last reply.
                if turn.view() != AgentView::Hidden {
                    if turn.reply.is_some() && !turn.quiet {
                        self.finished = Some((event.seq, self.message.clone()));
                    } else if turn.replied.is_some() {
                        self.finished = Some((event.seq, self.replied.clone()));
                    }
                }
                (self.running, self.ended) = (false, event.seq);
            }
            EventBody::TurnFailed { .. } | EventBody::TurnInterrupted { .. } => {
                (self.running, self.ended) = (false, event.seq);
            }
            _ => {}
        }
    }

    /// Whether a turn runs that the person can see.
    pub fn working(&self) -> bool {
        let turn = self.turn.as_ref().filter(|_| self.running);
        turn.is_some_and(|turn| turn.view() != AgentView::Hidden)
    }

    /// The seq of the latest turn's end, 0 before any: what the agent follows is asked for
    /// again once it grows.
    pub fn ended(&self) -> Seq {
        self.ended
    }
}

/// How far the person has seen the agent's session on this device, kept across launches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    session_id: SessionId,
    seq: Seq,
}

impl Seen {
    /// A session this device meets with its events up to `head_seq`: its history is no news.
    pub fn met(session_id: SessionId, head_seq: Seq) -> Self {
        Self {
            session_id,
            seq: head_seq,
        }
    }

    /// Reads what [`Seen::kept`] wrote.
    pub fn read(kept: &str) -> Option<Self> {
        let (session_id, seq) = kept.trim().split_once(' ')?;
        Some(Self::met(SessionId::new(session_id), seq.parse().ok()?))
    }

    /// As it is kept.
    pub fn kept(&self) -> String {
        format!("{} {}", self.session_id, self.seq)
    }

    /// Whether it is about the session `session_id`.
    pub fn is_of(&self, session_id: &SessionId) -> bool {
        self.session_id == *session_id
    }

    /// The person sees the chat as `turns` stand; whether that is more than before.
    pub fn see(&mut self, turns: &Turns) -> bool {
        let grew = turns.ended > self.seq;
        self.seq = self.seq.max(turns.ended);
        grew
    }

    /// The last message of a turn that ended since, as Markdown.
    pub fn news(&self, turns: &Turns) -> Option<String> {
        let (seq, message) = turns.finished.as_ref()?;
        (*seq > self.seq).then(|| message.clone())
    }
}

/// What the chat's composer says while empty and nothing else is to be said.
pub fn placeholder(name: &str) -> String {
    format!("Message {name}")
}

/// What the chat says under the line's text while no agent runs.
pub fn kept_words(name: &str) -> String {
    format!("What you write is kept until {name} runs.")
}

/// What the attach menu offers, for the page named `page` behind the chat; a long name is cut, as
/// a menu is as wide as its items.
pub fn this_page(page: &str) -> String {
    if page.chars().count() <= 40 {
        return format!("This page: {page}");
    }
    let cut: String = page.chars().take(39).collect();
    format!("This page: {}…", cut.trim_end())
}

/// The label over the chat's composer, once the person added the page named `page`.
pub fn about(page: &str) -> String {
    format!("About: {page}")
}

/// `text` as sent with the page named `page` on screen; a command keeps its words alone.
pub fn with_page(text: &str, page: &str) -> String {
    if text.starts_with('/') {
        return text.to_owned();
    }
    let page = format!("(On screen in herder: {page})");
    if text.is_empty() {
        page
    } else {
        format!("{text}\n\n{page}")
    }
}

/// The first line of `markdown` as it reads, without its marks.
pub fn first_line(markdown: &str) -> String {
    let mut line = String::new();
    for mark in Parser::new_ext(markdown, Options::ENABLE_STRIKETHROUGH) {
        let ends = match mark {
            Mark::Text(text) | Mark::Code(text) | Mark::InlineHtml(text) | Mark::Html(text) => {
                // Only a code block's text has lines of its own.
                let text = if line.trim().is_empty() {
                    text.trim_start_matches(['\n', '\r'])
                } else {
                    &text
                };
                let (first, more) = text.split_once('\n').map_or((text, false), |t| (t.0, true));
                line.push_str(first);
                more
            }
            Mark::SoftBreak | Mark::HardBreak => true,
            Mark::End(end) => !matches!(
                end,
                TagEnd::Emphasis
                    | TagEnd::Strong
                    | TagEnd::Strikethrough
                    | TagEnd::Link
                    | TagEnd::Image
            ),
            // A list inside an item starts without ending the item's own line.
            Mark::Start(tag) => !matches!(
                tag,
                Tag::Emphasis
                    | Tag::Strong
                    | Tag::Strikethrough
                    | Tag::Link { .. }
                    | Tag::Image { .. }
            ),
            _ => false,
        };
        if ends && !line.trim().is_empty() {
            break;
        }
    }
    line.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use herder_protocol::{
        AgentMessage, Item, ItemId, LedgerEntryId, LedgerEntrySpec, LedgerKind, LedgerSession,
        PermissionMode, TurnId,
    };

    use super::*;

    fn hub(enabled: bool, waiting: Option<&str>) -> PersonalAgent {
        PersonalAgent {
            enabled,
            name: "Juniper".into(),
            named: true,
            default_name: "Collie".into(),
            prompt: String::new(),
            session: None,
            waiting: waiting.map(Into::into),
        }
    }

    fn idle() -> Agent {
        Agent {
            status: SessionStatus::Idle,
            requests: Vec::new(),
            helper_requests: Vec::new(),
            news: None,
            working: false,
        }
    }

    fn ask(id: &str, since: i64, text: &str, choices: &[&str]) -> Ask {
        Ask {
            host_id: HostId::new("h1"),
            session_id: SessionId::new("s"),
            question_id: QuestionId::new(id),
            text: text.into(),
            choices: choices.iter().map(|c| (*c).to_owned()).collect(),
            multi_select: false,
            since: Timestamp::from_second(since).unwrap(),
        }
    }

    fn approval(since: i64) -> Request {
        Request::Approval {
            session_id: SessionId::new("s"),
            since: Timestamp::from_second(since).unwrap(),
        }
    }

    fn says(agent: &Agent) -> Line {
        line(Some(&hub(true, None)), true, Some(agent), 0).unwrap()
    }

    #[test]
    fn there_is_no_line_without_a_hub_and_an_agent_or_with_the_integration_off() {
        assert_eq!(line(None, false, None, 0), None);
        // What the hub last said does not hold while it is away and no agent is listed.
        assert_eq!(line(Some(&hub(true, None)), false, None, 0), None);
        // Connected, it has not said yet whether the integration is on.
        assert_eq!(line(None, true, None, 0), None);
        assert_eq!(line(Some(&hub(false, Some("off"))), true, None, 0), None);
        // An agent that still runs keeps its line, whatever its hub says or while it is away.
        for (hub, connected) in [(Some(hub(false, None)), true), (None, false)] {
            assert!(line(hub.as_ref(), connected, Some(&idle()), 0).is_some());
        }
    }

    #[test]
    fn without_an_agent_it_says_why_none_runs() {
        let shown = line(Some(&hub(true, Some("no machine"))), true, None, 5).unwrap();
        assert_eq!(
            shown,
            Line::new("Waiting: no machine", Tone::Attention, None)
        );
        let shown = line(Some(&hub(true, None)), true, None, 5).unwrap();
        assert_eq!(shown, Line::new("Starting…", Tone::Tertiary, None));
    }

    #[test]
    fn the_first_state_that_holds_is_what_it_says() {
        // Every state at once, then each taken away in turn.
        let publish = ask("q", 1, "Publish **now**?", &["Publish", "Wait"]);
        let question = Request::Question(publish.clone());
        let mut agent = Agent {
            status: SessionStatus::NeedsLogin,
            requests: vec![question.clone(), approval(2)],
            helper_requests: Vec::new(),
            news: Some("The fix is merged.\nMore.".into()),
            working: true,
        };
        let needs = Some(Badge::NeedsYou);
        let shown = says(&agent);
        assert_eq!(shown.answers, Answers::Chat("Review"));
        assert_eq!(
            (shown.text.as_str(), shown.tone, shown.badge),
            ("Needs your approval", Tone::Attention, needs)
        );
        agent.requests.pop();
        let shown = says(&agent);
        assert_eq!(
            (shown.text.as_str(), shown.tone, shown.badge),
            ("Publish now?", Tone::Attention, needs)
        );
        assert_eq!(shown.answers, Answers::Choices(publish));
        agent.requests.clear();
        assert_eq!(
            says(&agent),
            Line::new("Needs sign-in", Tone::Attention, needs)
        );
        agent.status = SessionStatus::NeedsYou;
        assert_eq!(says(&agent), Line::new("Needs you", Tone::Attention, needs));
        agent.status = SessionStatus::Error;
        assert_eq!(
            says(&agent),
            Line::new("Error", Tone::Error, Some(Badge::Error))
        );
        agent.status = SessionStatus::WaitingForCapacity;
        assert_eq!(
            says(&agent),
            Line::new("The fix is merged.", Tone::Primary, None)
        );
        agent.news = None;
        assert_eq!(
            says(&agent),
            Line::new("Waiting for capacity", Tone::Tertiary, None)
        );
        agent.status = SessionStatus::Running;
        assert_eq!(says(&agent), Line::new("Working…", Tone::Tertiary, None));
        agent.working = false;
        for (count, text) in [
            (0, "Ready"),
            (1, "Following 1 session"),
            (5, "Following 5 sessions"),
        ] {
            let shown = line(Some(&hub(true, None)), true, Some(&agent), count).unwrap();
            assert_eq!(shown, Line::new(text, Tone::Tertiary, None));
        }
    }

    #[test]
    fn only_one_question_with_two_short_choices_is_answered_in_the_line() {
        let answers = |own: Vec<Ask>, helpers: Vec<Ask>| {
            says(&Agent {
                requests: own.into_iter().map(Request::Question).collect(),
                helper_requests: helpers.into_iter().map(Request::Question).collect(),
                ..idle()
            })
            .answers
        };
        let two = ask("q", 1, "Which?", &["12345678901234567890", "é"]);
        assert_eq!(
            answers(vec![two.clone()], vec![]),
            Answers::Choices(two.clone())
        );
        // A helper's is answered in the helper's session.
        assert_eq!(
            answers(vec![], vec![two.clone()]),
            Answers::Choices(two.clone())
        );
        let chat = Answers::Chat("Answer");
        let many = Ask {
            multi_select: true,
            ..two.clone()
        };
        for other in [
            many,
            ask("q", 1, "Which?", &["123456789012345678901", "b"]),
            ask("q", 1, "Which?", &["a", "b", "c"]),
            ask("q", 1, "Which?", &["a"]),
            ask("q", 1, "Which?", &[]),
        ] {
            assert_eq!(answers(vec![other], vec![]), chat);
        }
        // Another in the same session makes it one of several; a helper's elsewhere does not.
        assert_eq!(answers(vec![two.clone(), two.clone()], vec![]), chat);
        let elsewhere = Ask {
            session_id: SessionId::new("helper"),
            ..two.clone()
        };
        assert_eq!(
            answers(vec![two.clone()], vec![elsewhere]),
            Answers::Choices(two)
        );
    }

    #[test]
    fn of_several_requests_it_shows_the_agents_own_then_the_oldest_helpers() {
        let question = |since, text| Request::Question(ask("q", since, text, &[]));
        let mut agent = Agent {
            requests: vec![question(5, "Later"), question(4, "Own")],
            helper_requests: vec![question(2, "Helper"), approval(1), question(3, "Last")],
            ..idle()
        };
        assert_eq!(says(&agent).text, "Own");
        agent.requests.clear();
        assert_eq!(says(&agent).text, "Needs your approval");
        agent.helper_requests.remove(1);
        assert_eq!(says(&agent).text, "Helper");
    }

    #[test]
    fn it_follows_each_session_of_unfinished_tasks_once() {
        let entry = |status, sessions: &[(&str, &str)]| LedgerEntry {
            entry_id: LedgerEntryId::new("e"),
            spec: LedgerEntrySpec {
                goal: "goal".into(),
                sessions: sessions
                    .iter()
                    .map(|(host, id)| LedgerSession {
                        session_id: SessionId::new(*id),
                        host_id: HostId::new(*host),
                    })
                    .collect(),
                status,
                decisions: Vec::new(),
                prs: Vec::new(),
                open_questions: Vec::new(),
                from: Vec::new(),
                refs: Vec::new(),
                evidence: Vec::new(),
                blocked_on: None,
                kind: LedgerKind::default(),
                answer: None,
                tasks: true,
                checks: true,
                criteria: Vec::new(),
                area: None,
            },
            created_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
            stalled: false,
            write_backs: Vec::new(),
            answered_at: None,
            seen_at: None,
            checked_by: None,
            check_failures: 0,
        };
        let entries = [
            entry(LedgerStatus::Open, &[("h1", "a"), ("h1", "b")]),
            entry(LedgerStatus::Active, &[("h1", "a"), ("h2", "a")]),
            entry(LedgerStatus::Blocked, &[("h1", "c")]),
            entry(LedgerStatus::Done, &[("h1", "d")]),
            entry(LedgerStatus::Dropped, &[("h1", "e")]),
        ];
        assert_eq!(following(&entries), 4);
        assert_eq!(following(&[]), 0);
    }

    /// Folds a turn `id` started by a note or the person, which says `reply`, from `seq` on.
    fn turn(turns: &mut Turns, seq: Seq, id: &str, note: bool, reply: &str) {
        let item = |id: &str, turn: &str, body, note: bool| EventBody::ItemAdded {
            item: Item {
                agent_message: note.then(|| AgentMessage {
                    sender_session_id: SessionId::new("helper"),
                    message_id: "m".into(),
                    hop_count: 1,
                    permission_ceiling: PermissionMode::FullAccess,
                    note: None,
                }),
                follow_up: None,
                parent_call_id: None,
                reply_to: None,
                id: ItemId::new(id),
                turn_id: TurnId::new(turn),
                body,
            },
        };
        let user = ItemBody::UserMessage {
            text: "text".into(),
            attachments: Vec::new(),
        };
        let answer = ItemBody::AssistantMessage { text: reply.into() };
        let turn_id = TurnId::new(id);
        let bodies = [
            EventBody::TurnStarted {
                turn_id: turn_id.clone(),
            },
            item(&format!("{id}-u"), id, user, note),
            item(&format!("{id}-a"), id, answer, false),
            EventBody::TurnCompleted {
                turn_id,
                usage: None,
            },
        ];
        for (seq, body) in (seq..).zip(bodies) {
            let last = matches!(body, EventBody::TurnCompleted { .. });
            if last {
                assert_eq!(turns.working(), !note, "{id}");
            }
            turns.event(&Event {
                session_id: SessionId::new("agent"),
                seq,
                at: Timestamp::UNIX_EPOCH,
                by: None,
                body,
            });
        }
        assert!(!turns.working());
    }

    #[test]
    fn a_turn_ended_since_the_chat_was_seen_is_news_and_a_quiet_one_is_not() {
        let mut turns = Turns::default();
        turn(&mut turns, 1, "t1", false, "History.");
        let mut seen = Seen::met(SessionId::new("agent"), 4);
        assert_eq!(seen.news(&turns), None);
        turn(&mut turns, 5, "t2", true, "It is merged.");
        assert_eq!(seen.news(&turns).as_deref(), Some("It is merged."));
        // Quiet turns leave the news before them, and count as turns that ended.
        turn(&mut turns, 9, "t3", true, "(quiet)");
        turn(&mut turns, 13, "t4", false, "(quiet)");
        assert_eq!(turns.ended(), 16);
        assert_eq!(seen.news(&turns).as_deref(), Some("It is merged."));
        assert!(seen.see(&turns));
        assert_eq!(seen.news(&turns), None);
        assert!(!seen.see(&turns));
        let kept = Seen::read(&seen.kept()).unwrap();
        assert_eq!(kept, seen);
        assert!(kept.is_of(&SessionId::new("agent")));
        assert_eq!(Seen::read("nonsense"), None);
    }

    #[test]
    fn a_note_turn_whose_replies_show_is_news_though_it_ends_quiet() {
        let mut turns = Turns::default();
        let seen = Seen::met(SessionId::new("agent"), 0);
        let event = |seq, body| Event {
            session_id: SessionId::new("agent"),
            seq,
            at: Timestamp::UNIX_EPOCH,
            by: None,
            body,
        };
        let item = |id: &str, note: bool, body| EventBody::ItemAdded {
            item: Item {
                agent_message: note.then(|| AgentMessage {
                    sender_session_id: SessionId::new("helper"),
                    message_id: "m".into(),
                    hop_count: 1,
                    permission_ceiling: PermissionMode::FullAccess,
                    note: None,
                }),
                follow_up: None,
                parent_call_id: None,
                reply_to: (id == "r").then(|| {
                    Box::new(herder_protocol::ReplyTo {
                        item_id: ItemId::new("mine"),
                        quote: Some("upgrade Stripe".into()),
                        task: None,
                    })
                }),
                id: ItemId::new(id),
                turn_id: TurnId::new("t1"),
                body,
            },
        };
        let user = ItemBody::UserMessage {
            text: "note".into(),
            attachments: Vec::new(),
        };
        let says = |text: &str| ItemBody::AssistantMessage { text: text.into() };
        let bodies = [
            EventBody::TurnStarted {
                turn_id: TurnId::new("t1"),
            },
            item("n", true, user),
            item("r", false, says("Merged #418.")),
            item("q", false, says("(quiet)")),
            EventBody::TurnCompleted {
                turn_id: TurnId::new("t1"),
                usage: None,
            },
        ];
        for (seq, body) in (1..).zip(bodies) {
            turns.event(&event(seq, body));
        }
        assert_eq!(seen.news(&turns).as_deref(), Some("Merged #418."));
    }

    #[test]
    fn the_first_line_reads_without_its_marks() {
        for (markdown, line) in [
            (
                "Plain snake_case <tag> text.",
                "Plain snake_case <tag> text.",
            ),
            (
                "\n\n## The **fix** is `merged`\n\nMore",
                "The fix is merged",
            ),
            ("One line\nand another", "One line"),
            ("- Done\n  - PR 12", "Done"),
            ("> **Quoted** words", "Quoted words"),
            (
                "- [PR 12](https://example.com) is in\n- next",
                "PR 12 is in",
            ),
            ("```\ncargo test\nmore\n```", "cargo test"),
            ("", ""),
        ] {
            assert_eq!(first_line(markdown), line);
        }
    }

    #[test]
    fn the_chat_says_the_specs_words() {
        assert_eq!(placeholder("Collie"), "Message Collie");
        assert_eq!(
            kept_words("Collie"),
            "What you write is kept until Collie runs."
        );
        assert_eq!(about("Hub"), "About: Hub");
        assert_eq!(this_page("Hub"), "This page: Hub");
        assert_eq!(
            this_page("Compare the battery replacement and bracelet links"),
            "This page: Compare the battery replacement and bra…"
        );
        assert_eq!(
            with_page("Is it done?", "Hub"),
            "Is it done?\n\n(On screen in herder: Hub)"
        );
        assert_eq!(with_page("", "Hub"), "(On screen in herder: Hub)");
        assert_eq!(with_page("/compact", "Hub"), "/compact");
    }
}
