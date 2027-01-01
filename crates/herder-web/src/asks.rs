//! The person's pending asks (`docs/specs/asks.md`, Where the asks show): every open question
//! or approval request that waits for them, as each connected hub lists it in
//! `Machine::pending_asks`. One list feeds the Tasks board's Needs you column, a project's
//! list, the Hub's Needs you, the Sessions list's waiting group, the agent's line and the
//! browser's notifications, so an answer anywhere clears the ask everywhere.
//!
//! An ask is answered in place with `answer_ask`, which the hub forwards to the session's
//! host: Allow or Deny for an approval, a choice or a reply for a question. A secret's request,
//! and a question of several choices, open the session instead.

use std::collections::{BTreeMap, BTreeSet};

use herder_client_core::{ConnectionState, Machine};
use herder_protocol::{
    Answer, ApprovalDecision, AskRequest, HostId, PendingAsk, SessionAnswerBody, SessionId,
    Timestamp,
};

use crate::hub;
use crate::session::first_line;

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

impl AskId {
    /// The id as a page attribute, a notification's tag and a card's key.
    pub fn attr(&self) -> String {
        format!("{}/{}/{}", self.host_id, self.session_id, self.request)
    }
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

    /// The session's title, else "Session".
    pub fn title(&self) -> String {
        self.ask
            .title
            .clone()
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| "Session".to_owned())
    }

    /// Its one line: the approval's summary or the question's first line.
    pub fn line(&self) -> String {
        line(&self.ask)
    }

    /// Whether it is an approval request.
    pub fn approval(&self) -> bool {
        matches!(self.ask.request, AskRequest::Approval { .. })
    }
}

/// The connected hubs this browser is on.
fn hubs(machines: &[Machine]) -> impl Iterator<Item = &Machine> {
    machines
        .iter()
        .filter(|m| hub::is_hub(m) && m.connection == ConnectionState::Connected)
}

/// Every ask the connected hubs list, each once, oldest first.
pub fn all(machines: &[Machine]) -> Vec<HubAsk> {
    let mut seen = BTreeSet::new();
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

/// Which sessions wait for the person: while a connected hub covers a session's machine, while
/// the hub's list has an ask of it or of one of its children; else while it says so itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Waiting {
    covered: BTreeSet<HostId>,
    asking: BTreeSet<(HostId, SessionId)>,
}

impl Waiting {
    pub fn new(machines: &[Machine]) -> Self {
        let covered = hubs(machines)
            .flat_map(|hub| {
                std::iter::once(hub.host_id.clone())
                    .chain(hub.hosts.iter().map(|host| host.host_id.clone()))
            })
            .collect();
        let mut asking = BTreeSet::new();
        for ask in all(machines) {
            let host = ask.ask.host_id;
            if let Some(parent) = ask.ask.parent {
                asking.insert((host.clone(), parent));
            }
            asking.insert((host, ask.ask.session_id));
        }
        Self { covered, asking }
    }

    /// Whether the session `session_id` on `host` needs the person to answer something; `says`
    /// is whether the session itself says so, which counts where no hub covers its machine.
    pub fn needs_you(&self, host: &HostId, session_id: &SessionId, says: bool) -> bool {
        if self.covered.contains(host) {
            self.asking.contains(&(host.clone(), session_id.clone()))
        } else {
            says
        }
    }
}

/// What an ask says, in one line of plain text: the approval's summary or the question's first
/// line, without its Markdown marks.
pub fn line(ask: &PendingAsk) -> String {
    let text = match &ask.request {
        AskRequest::Approval { summary, .. } => summary,
        AskRequest::Question { text, .. } => text,
    };
    let line = crate::markdown::plain(first_line(text));
    if !line.is_empty() {
        return line;
    }
    match &ask.request {
        AskRequest::Approval { .. } => "Needs your approval".to_owned(),
        AskRequest::Question { .. } => "Asks you a question".to_owned(),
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
    /// Open the session: a secret's request, whose value only its sheet takes, or a question of
    /// several choices.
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

/// What a person answers an ask with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Decide(ApprovalDecision),
    Choose(u32),
    Text(String),
}

impl Reply {
    /// The answer `answer_ask` sends; none for a reply that does not fit the ask.
    pub fn body(&self, ask: &PendingAsk) -> Option<SessionAnswerBody> {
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
            (AskRequest::Question { question_id, .. }, Reply::Text(text))
                if !text.trim().is_empty() =>
            {
                SessionAnswerBody::Question {
                    question_id: question_id.clone(),
                    answer: Answer::Text {
                        text: text.trim().to_owned(),
                    },
                }
            }
            _ => return None,
        })
    }
}

/// The answers that fit the agent's line: Allow and Deny, or up to two short choices; `None`
/// where the line offers Open.
pub fn line_answers(ask: &PendingAsk) -> Option<Vec<(String, Reply)>> {
    let fits = |choice: &String| choice.chars().count() <= 20;
    match way(ask) {
        Way::Decide => Some(vec![
            ("Deny".to_owned(), Reply::Decide(ApprovalDecision::Deny)),
            ("Allow".to_owned(), Reply::Decide(ApprovalDecision::Allow)),
        ]),
        Way::Choices(choices) if choices.len() <= 2 && choices.iter().all(fits) => Some(
            (0u32..)
                .zip(choices)
                .map(|(index, choice)| (choice, Reply::Choose(index)))
                .collect(),
        ),
        _ => None,
    }
}

/// The asks of `now` not in `seen` and asked at or after `since`, which `seen` then holds too:
/// what a notification tells of. `since` is when the page opened: the asks a hub lists as it
/// connects, or connects again, were there before and are told of no more than once.
pub fn joined(seen: &mut BTreeSet<AskId>, now: &[HubAsk], since: Timestamp) -> Vec<HubAsk> {
    now.iter()
        .filter(|ask| ask.ask.asked_at >= since && seen.insert(ask.id()))
        .cloned()
        .collect()
}

/// What a window keeps of each ask: where the answer given here stands, and what is typed in
/// its reply field.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// Each answer sent and not refused (`None`), whose buttons stay off until the ask leaves
    /// the list, or why the last one did not go, briefly.
    answers: BTreeMap<AskId, Option<String>>,
    /// What is typed, kept as the surfaces draw the field again until an answer was taken.
    /// By when it was asked too: a request's id alone may come again, as Claude's start over
    /// with each of a session's CLI processes.
    drafts: BTreeMap<(AskId, Timestamp), String>,
}

impl Kept {
    /// Forgets where the answers to asks other than `ids`, those listed now, stand; whether
    /// there were any. What is typed stays: a hub that is away lists no asks, and lists them
    /// again once it is back.
    pub fn listed(&mut self, ids: &BTreeSet<AskId>) -> bool {
        let before = self.answers.len();
        self.answers.retain(|id, _| ids.contains(id));
        self.answers.len() != before
    }

    /// An answer to `id` is on its way.
    pub fn sent(&mut self, id: AskId) {
        self.answers.insert(id, None);
    }

    /// The hub took the answer to `ask`.
    pub fn taken(&mut self, ask: &HubAsk) {
        self.drafts.remove(&(ask.id(), ask.ask.asked_at));
    }

    /// The answer to `id` did not go, for `why`.
    pub fn refused(&mut self, id: AskId, why: String) {
        self.answers.insert(id, Some(why));
    }

    /// Whether an answer to `id` is on its way.
    pub fn sending(&self, id: &AskId) -> bool {
        self.answers.get(id).is_some_and(Option::is_none)
    }

    /// Why the last answer to `id` did not go.
    pub fn error(&self, id: &AskId) -> Option<String> {
        self.answers.get(id).cloned().flatten()
    }

    /// What is typed in `ask`'s reply field.
    pub fn draft(&self, ask: &HubAsk) -> String {
        let key = (ask.id(), ask.ask.asked_at);
        self.drafts.get(&key).cloned().unwrap_or_default()
    }

    /// `text` is typed in `ask`'s reply field.
    pub fn write(&mut self, ask: &HubAsk, text: String) {
        self.drafts.insert((ask.id(), ask.ask.asked_at), text);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use herder_protocol::{ApprovalId, ProjectId, QuestionId, SecretRequest};

    use super::*;
    use crate::fleet::tests::machine;

    pub(crate) fn approval(session: &str, summary: &str, at: &str) -> PendingAsk {
        PendingAsk {
            host_id: HostId::new("devbox"),
            session_id: SessionId::new(session),
            parent: None,
            project_id: ProjectId::new("github.com/acme/web"),
            title: Some("Fix login".into()),
            entry_id: None,
            request: AskRequest::Approval {
                approval_id: ApprovalId::new(format!("a-{session}")),
                summary: summary.into(),
                secret: None,
                secret_request: None,
            },
            reason: None,
            asked_at: at.parse().unwrap(),
        }
    }

    pub(crate) fn question(session: &str, text: &str, choices: &[&str], at: &str) -> PendingAsk {
        PendingAsk {
            request: AskRequest::Question {
                question_id: QuestionId::new(format!("q-{session}")),
                text: text.into(),
                choices: choices.iter().map(|c| (*c).to_owned()).collect(),
                multi_select: false,
            },
            ..approval(session, "", at)
        }
    }

    /// A connected hub over `devbox` that lists `asks`.
    pub(crate) fn hub_with(asks: Vec<PendingAsk>) -> Machine {
        let mut hub = machine("hub", "Hub");
        hub.hosts = serde_json::from_value(serde_json::json!([{
            "host_id": "devbox", "host_name": "devbox", "online": true,
            "last_seen": "2026-12-28T09:00:00Z",
        }]))
        .unwrap();
        hub.pending_asks = asks;
        hub
    }

    #[test]
    fn every_connected_hubs_asks_show_once_oldest_first() {
        let first = approval("s1", "Run `npm test`", "2026-12-28T09:00:00Z");
        let second = question("s2", "Which name?\nMore words", &[], "2026-12-28T10:00:00Z");
        let hub = hub_with(vec![second.clone(), first.clone()]);
        let mut other = hub_with(vec![first.clone()]);
        other.host_id = HostId::new("hub2");
        let asks = all(&[hub.clone(), other]);
        assert_eq!(
            asks.iter().map(|a| a.ask.clone()).collect::<Vec<_>>(),
            [first, second]
        );
        assert_eq!(asks[1].line(), "Which name?");
        // An offline hub's list is not shown.
        let mut offline = hub;
        offline.connection = ConnectionState::Disconnected {
            error: "gone".into(),
        };
        assert!(all(&[offline]).is_empty());
    }

    #[test]
    fn a_session_waits_only_while_its_hub_lists_an_ask_of_it_or_its_child() {
        let mut child = approval("child", "Edit", "2026-12-28T09:00:00Z");
        child.parent = Some(SessionId::new("primary"));
        let machines = [hub_with(vec![child]), machine("laptop", "laptop")];
        let waiting = Waiting::new(&machines);
        let devbox = HostId::new("devbox");
        // Covered: what the session says is not enough, an ask is.
        assert!(!waiting.needs_you(&devbox, &SessionId::new("other"), true));
        assert!(waiting.needs_you(&devbox, &SessionId::new("child"), false));
        assert!(waiting.needs_you(&devbox, &SessionId::new("primary"), false));
        // A machine no hub covers says for itself.
        let laptop = HostId::new("laptop");
        assert!(waiting.needs_you(&laptop, &SessionId::new("s"), true));
        assert!(!waiting.needs_you(&laptop, &SessionId::new("s"), false));
    }

    #[test]
    fn each_ask_is_answered_the_way_it_can_be() {
        let at = "2026-12-28T09:00:00Z";
        let allow = approval("s1", "Run", at);
        assert_eq!(way(&allow), Way::Decide);
        assert_eq!(
            Reply::Decide(ApprovalDecision::Allow).body(&allow),
            Some(SessionAnswerBody::Approval {
                approval_id: ApprovalId::new("a-s1"),
                decision: ApprovalDecision::Allow,
            })
        );
        let mut secret = allow.clone();
        if let AskRequest::Approval { secret_request, .. } = &mut secret.request {
            *secret_request = Some(SecretRequest {
                set: "default".into(),
                name: "STRIPE_KEY".into(),
                description: String::new(),
                replaces: false,
            });
        }
        assert_eq!(way(&secret), Way::Open);
        let pick = question("s2", "Which?", &["A", "B"], at);
        assert_eq!(way(&pick), Way::Choices(vec!["A".into(), "B".into()]));
        assert_eq!(
            Reply::Choose(1).body(&pick),
            Some(SessionAnswerBody::Question {
                question_id: QuestionId::new("q-s2"),
                answer: Answer::Choice { index: 1 },
            })
        );
        let free = question("s3", "Why?", &[], at);
        assert_eq!(way(&free), Way::Reply);
        assert_eq!(Reply::Text("  ".into()).body(&free), None);
        assert_eq!(Reply::Choose(0).body(&allow), None);
        let mut several = pick.clone();
        if let AskRequest::Question { multi_select, .. } = &mut several.request {
            *multi_select = true;
        }
        assert_eq!(way(&several), Way::Open);
        // The agent's line has room for two short choices, not long ones.
        assert_eq!(line_answers(&pick).map(|a| a.len()), Some(2));
        let long = question("s4", "?", &["A much longer choice than fits"], at);
        assert_eq!(line_answers(&long), None);
    }

    #[test]
    fn an_asks_line_is_its_first_line_without_markdown() {
        let at = "2026-12-28T09:00:00Z";
        let run = approval("s1", "Run `kubectl rollout undo` on **staging**", at);
        assert_eq!(line(&run), "Run kubectl rollout undo on staging");
        let pick = question("s2", "\n_Keep_ the pins?\nClustering hides shops.", &[], at);
        assert_eq!(line(&pick), "Keep the pins?");
        assert_eq!(
            line(&question("s3", " \n ", &[], at)),
            "Asks you a question"
        );
    }

    #[test]
    fn only_asks_asked_since_the_page_opened_are_told_of_once() {
        let hub = HostId::new("hub");
        let ask = |session: &str, at: &str| HubAsk {
            hub: hub.clone(),
            ask: approval(session, "Run", at),
        };
        let since: Timestamp = "2026-12-28T09:00:00Z".parse().unwrap();
        let old = ask("s0", "2026-12-28T08:00:00Z");
        let new = ask("s1", "2026-12-28T09:30:00Z");
        let mut seen = BTreeSet::new();
        // The hub connects: what it lists from before the page opened is not told of.
        assert!(joined(&mut seen, &[], since).is_empty());
        assert_eq!(
            joined(&mut seen, &[old.clone(), new.clone()], since)
                .iter()
                .map(HubAsk::id)
                .collect::<Vec<_>>(),
            [new.id()]
        );
        assert!(joined(&mut seen, &[old.clone(), new.clone()], since).is_empty());
        // It reconnects: the list empties and fills again, and nothing is told of twice.
        assert!(joined(&mut seen, &[], since).is_empty());
        assert!(joined(&mut seen, &[old, new], since).is_empty());
    }

    #[test]
    fn a_typed_reply_outlasts_its_hubs_absence_until_it_is_taken() {
        let ask = HubAsk {
            hub: HostId::new("hub"),
            ask: approval("s1", "Ship it?", "2027-01-01T00:00:00Z"),
        };
        let id = ask.id();
        let mut kept = Kept::default();
        kept.write(&ask, "Ship it".into());
        kept.refused(id.clone(), "offline".into());

        // The hub is away, and lists nothing.
        assert!(kept.listed(&BTreeSet::new()));
        assert_eq!(kept.error(&id), None);
        assert_eq!(kept.draft(&ask), "Ship it");

        // Another request with the same id, as after the session's CLI started again.
        let mut later = ask.clone();
        later.ask.asked_at = "2027-01-01T01:00:00Z".parse().unwrap();
        assert_eq!(kept.draft(&later), "");

        kept.sent(id.clone());
        assert!(kept.sending(&id));
        assert_eq!(kept.draft(&ask), "Ship it", "it may be refused");
        kept.taken(&ask);
        assert!(kept.sending(&id), "until the ask leaves the list");
        assert_eq!(kept.draft(&ask), "");
    }
}
