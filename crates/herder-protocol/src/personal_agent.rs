//! The personal agent's state on a hub (`docs/specs/personal-agent.md`): per person, its
//! name, its ledger and personal memory; per hub, the default name and the agent prompt.
//!
//! Everything lives in the hub's store, so the agent can move between machines. A person
//! reads and changes only their own name, ledger and memory, with the personal agent commands
//! (`get_personal_agent` and the rest); the hub answers each for the person who sent it and
//! never names another. Owners alone change the hub's default name and agent prompt, and turn
//! its Personal agent integration on or off, which everyone reads with their own agent.
//!
//! A session acting for its person, the personal agent itself, changes them through its host:
//! the host carries the command to its hub with [`crate::HostMessage::PersonalAgentCommand`],
//! for that person, and the hub answers with [`crate::HubMessage::PersonalAgentCommandResult`],
//! as [`crate::ScheduleCommand`] does for jobs.

use std::borrow::Cow;

use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::{Deserialize, Serialize};

use crate::{
    ApprovalId, AreaId, CommandBody, CommandResult, ErrorInfo, FactId, HostId, LedgerEntryId,
    PersonId, PromptId, QuestionId, SessionId, Timestamp, TurnId,
};

/// The name every personal agent on a hub has until its owners change the default, or its
/// person names it.
pub const DEFAULT_AGENT_NAME: &str = "Collie";

/// Most characters of an agent's name, on one line.
pub const MAX_AGENT_NAME_CHARS: usize = 40;

/// Most bytes of a hub's agent prompt.
pub const MAX_AGENT_PROMPT_BYTES: usize = 16 * 1024;

/// Most facts a person's memory holds.
pub const MAX_PERSONAL_FACTS: usize = 100;

/// Most characters of one fact, on one line.
pub const MAX_PERSONAL_FACT_CHARS: usize = 300;

/// Most entries a person's ledger holds; the agent deletes old ones to make room.
pub const MAX_LEDGER_ENTRIES: usize = 2000;

/// Most bytes of one ledger entry: every text and id it holds, and one for each item of its
/// lists, as [`LedgerEntrySpec::text_len`] counts them.
pub const MAX_LEDGER_ENTRY_BYTES: usize = 16 * 1024;

/// Most bytes of a person's whole ledger, as [`LedgerEntrySpec::text_len`] counts each entry:
/// a quarter of the 16 MiB a WebSocket message may hold, leaving room in the `ledger` answer
/// that lists every entry for its JSON, the hub's fields, and escaped text. A put that does
/// not grow the ledger is kept past it.
pub const MAX_LEDGER_BYTES: usize = 4 * 1024 * 1024;

/// A person's personal agent, answering `get_personal_agent`, `set_personal_agent_name`,
/// `set_personal_agent_defaults` and `set_personal_agent_enabled`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PersonalAgent {
    /// Whether the hub's Personal agent integration is on, which owners turn on and everyone
    /// reads; off until an owner turns it on. While off, no personal agent runs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub enabled: bool,
    /// The agent's name: the one its person gave it, or else the hub's default.
    pub name: String,
    /// Whether its person named it; false while it has the hub's default.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub named: bool,
    /// The hub's default name, which owners set; [`DEFAULT_AGENT_NAME`] until they do.
    pub default_name: String,
    /// The hub's agent prompt, which every personal agent on it gets; empty until an owner
    /// writes one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prompt: String,
    /// Where the agent runs now: the machine and its session, which the apps pin at the top
    /// of the session list. Absent while none runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<LedgerSession>,
    /// Why none runs now, for the person, such as "no machine marked 24/7 is online"; absent
    /// while one runs or is starting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<String>,
}

/// The hub asks a host to start a person's personal agent, with
/// [`crate::HubMessage::StartPersonalAgent`]: a chat session created as the person, marked as
/// their agent (`personal_agent` in its `session_created`), sent `prompt`. The host answers
/// with [`crate::HostMessage::PlacedSessionStarted`] under the same `placement_id`; for one it
/// already started, with the same session rather than a second one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PersonalAgentStart {
    /// The request, as the hub's placements number them.
    pub placement_id: crate::PlacementId,
    /// Whose agent it is: the host creates it as this person, who must be an owner or a
    /// member of it.
    pub person_id: PersonId,
    /// Its first prompt: what it carries on from, its ledger, memory and recent conversation.
    pub prompt: String,
}

/// Where a piece of work in the ledger, a to-do, stands.
///
/// Older peers know every status but [`LedgerStatus::Open`] and [`LedgerStatus::Checking`],
/// and fail on a status they do not know, so an open entry goes on the wire as `active` with
/// `open` set, and a checking one as `active` with `checking` set: an older host or app reads
/// either as active, and one it writes back is active.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LedgerStatus {
    /// Created, not worked on yet.
    Open,
    /// Being worked on.
    Active,
    /// The work is finished and a separate checker session is checking it against its
    /// [`criteria`](LedgerEntrySpec::criteria). Only the checker's results move it on: to
    /// done when every criterion passed, back to active when one failed.
    Checking,
    /// Waiting: on its person's decision, a machine, or other work.
    Blocked,
    /// Finished: merged, deployed, or answered.
    Done,
    /// Given up, or no longer wanted.
    Dropped,
}

/// A session a ledger entry's work runs in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LedgerSession {
    /// The session.
    pub session_id: SessionId,
    /// The machine it runs on.
    pub host_id: HostId,
}

/// What a blocked ledger entry waits for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LedgerWait {
    /// A session to end.
    Session {
        /// The session.
        session_id: SessionId,
        /// The machine it runs on.
        host_id: HostId,
    },
    /// The person to answer a question the agent asked them.
    Question {
        /// The session whose journal asked it. Question ids are numbered per CLI process, so
        /// the same id comes up in every session: the pair names one question.
        session_id: SessionId,
        /// The question, in that session.
        question_id: QuestionId,
    },
    /// A pull request to move: its checks, a review, a merge.
    Pr {
        /// The pull request.
        url: String,
    },
    /// Anything else, outside herder.
    Text {
        /// What it is, on one line.
        text: String,
    },
    /// A wait newer than this build, which keeps only that there is one. Sent back as
    /// `unknown`.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// What a task is about, elsewhere: a tracker's item or any web page. herder writes to a
/// tracker only to finish an item a done task [`completes`](LedgerRefRole::Completes), and
/// nothing else.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LedgerRef {
    /// What it points to.
    #[serde(flatten)]
    pub target: LedgerRefTarget,
    /// Whether the task finishes it; `related` when absent.
    #[serde(default)]
    pub role: LedgerRefRole,
    /// Its title, for showing it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// What a [`LedgerRef`] points to. On the wire it is the ref's `task` or its `url`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LedgerRefTarget {
    /// A Basecamp to-do or a Jira issue, as P42's runs name it.
    Task(crate::TaskRef),
    /// Any web page.
    Url(String),
}

/// What a task does to what a [`LedgerRef`] points to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LedgerRefRole {
    /// It finishes it: once the task is done, herder completes the tracker item.
    Completes,
    /// It is only about it; also a role newer than this build, so that one is never
    /// written back.
    #[default]
    #[serde(other)]
    Related,
}

/// What came of finishing a tracker item a done task completes, which the hub writes. A
/// completes ref with none has not been written back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LedgerWriteBack {
    /// The item, as the ref names it.
    pub task: crate::TaskRef,
    /// How it went.
    #[serde(flatten)]
    pub state: LedgerWriteBackState,
}

/// How finishing a tracker item went.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum LedgerWriteBackState {
    /// Begun, and not known yet to be made or failed: under way, being retried, or cut off
    /// by a restart. It is never begun again.
    Pending,
    /// Completed, with its comment.
    Made {
        /// When.
        #[schemars(with = "crate::TimestampSchema")]
        at: Timestamp,
    },
    /// Left alone, for the person to see why: no connection to that tracker, the tracker
    /// refused, or Jira has no single done transition.
    Failed {
        /// Why, for the person.
        reason: String,
    },
}

/// What a task is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LedgerKind {
    /// A question the person asked the agent, done once it is answered.
    Question,
    /// Work to do; also a kind newer than this build.
    #[default]
    #[serde(other)]
    Work,
}

/// What shows a task is done.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LedgerEvidence {
    /// A pull request; one the hub tracks must be merged.
    Pr {
        /// The pull request.
        url: String,
    },
    /// A deploy.
    Deploy {
        /// Where it runs.
        url: String,
    },
    /// An answer given.
    Answer {
        /// The answer, in short.
        text: String,
    },
    /// Anything else.
    Other {
        /// What it is.
        text: String,
    },
    /// Evidence newer than this build, which keeps only that there is some. Sent back as
    /// `unknown`.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// The agent's answer to a question task, readable on the task without the chat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LedgerAnswer {
    /// The answer, in short. Never a secret.
    pub text: String,
    /// The links it gives.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<String>,
    /// The agent's turn whose reply holds the full answer, to jump to in its chat; absent
    /// when it is not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<LedgerTurn>,
}

/// A turn of a session, which its journal resolves to the turn's messages.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LedgerTurn {
    /// The session.
    pub session_id: SessionId,
    /// The turn.
    pub turn_id: TurnId,
}

/// One acceptance criterion of a task: what must hold for it to be done. The agent writes
/// its text; only a checker session records its state and evidence
/// ([`LedgerCheckResult`], with `record_task_check`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LedgerCriterion {
    /// What must hold, on one line, such as "Words keep their spaces in streamed replies".
    pub text: String,
    /// What the checker found; `pending` when absent.
    #[serde(default)]
    pub state: LedgerCriterionState,
    /// What the checker saw, on one line, such as "Test streaming_keeps_spaces passed";
    /// absent before it looked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
}

/// What a checker found for a [`LedgerCriterion`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LedgerCriterionState {
    /// It holds.
    Passed,
    /// It does not hold.
    Failed,
    /// Only a person can tell, such as how something looks or a choice of theirs.
    NeedsPerson,
    /// Not checked yet; also a state newer than this build, so that one never counts as
    /// passed.
    #[default]
    #[serde(other)]
    Pending,
}

/// A checker's result for one criterion of a task, recorded with `record_task_check`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LedgerCheckResult {
    /// The criterion, by its place in the task's `criteria`, from 0.
    pub index: u32,
    /// What the checker found: `passed`, `failed` or `needs_person`.
    pub state: LedgerCriterionState,
    /// What it saw, on one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
}

/// What the agent writes in a ledger entry, a to-do: every field of it but its id and times.
///
/// On the wire it also carries what older peers read: `session`, the first of its
/// [`sessions`](Self::sessions), and an open status as `active` with `open` set (see
/// [`LedgerStatus`]), and a checking one as `active` with `checking` set. A newer peer reads
/// `sessions` when it is there, and `[session]` when only `session` is, as an older peer
/// sends it. It always carries `tasks: true`, which an
/// older peer's put lacks (see [`tasks`](Self::tasks)).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "LedgerEntryWire", into = "LedgerEntryWire")]
pub struct LedgerEntrySpec {
    /// What the work is for, on one line.
    pub goal: String,
    /// The sessions doing it, first the main one; none before one starts. One session can
    /// be on several entries.
    pub sessions: Vec<LedgerSession>,
    /// Where it stands.
    pub status: LedgerStatus,
    /// Decisions made along the way, oldest first.
    pub decisions: Vec<String>,
    /// The pull requests it opened, by URL.
    pub prs: Vec<String>,
    /// Questions still open, for the agent or its person.
    pub open_questions: Vec<String>,
    /// The person's messages it came from.
    pub from: Vec<PromptId>,
    /// What it is about elsewhere: a Basecamp to-do or Jira issue it completes or is related
    /// to, or any URL.
    pub refs: Vec<LedgerRef>,
    /// What shows it is done: a merged PR, a deploy, an answer given.
    pub evidence: Vec<LedgerEvidence>,
    /// What it waits for; absent when nothing blocks it. Boxed, as most tasks have none.
    pub blocked_on: Option<Box<LedgerWait>>,
    /// What it is: work, or a question to the agent.
    pub kind: LedgerKind,
    /// The agent's answer, on a question task once it answered. Boxed, as most tasks have
    /// none.
    pub answer: Option<Box<LedgerAnswer>>,
    /// Its acceptance criteria, which a checker session checks it against before it is done.
    /// The agent writes their text; the hub keeps the states and evidence the checker
    /// recorded, and drops any the agent writes.
    pub criteria: Vec<LedgerCriterion>,
    /// The area of its project it belongs to; absent for none.
    pub area: Option<AreaId>,
    /// Whether the peer that wrote it knows tasks, as every peer from P43.1 on does. False
    /// only when read from an older peer, whose put carries none of the fields above from
    /// `sessions` beyond the first on; the hub keeps its own of those. Always sent as true.
    pub tasks: bool,
    /// Whether the peer that wrote it knows `criteria` and `area`, as every peer from P43.5
    /// on does. False only when read from an older peer, whose put carries neither; the hub
    /// keeps its own. Always sent as true.
    pub checks: bool,
}

impl LedgerEntrySpec {
    /// The bytes [`MAX_LEDGER_ENTRY_BYTES`] caps: every text and id it holds, and one more
    /// for each item of its lists, so that no list grows without bound.
    pub fn text_len(&self) -> usize {
        let item = |len: usize| len + 1;
        let texts = |list: &[String]| list.iter().map(|text| item(text.len())).sum::<usize>();
        let session =
            |s: &LedgerSession| item(s.session_id.as_str().len() + s.host_id.as_str().len());
        let refs = self.refs.iter().map(|r| {
            let target = match &r.target {
                LedgerRefTarget::Task(task) => task.task_id.len() + task.url.len(),
                LedgerRefTarget::Url(url) => url.len(),
            };
            item(target + r.title.as_ref().map_or(0, String::len))
        });
        let evidence = self.evidence.iter().map(|evidence| match evidence {
            LedgerEvidence::Pr { url: text }
            | LedgerEvidence::Deploy { url: text }
            | LedgerEvidence::Answer { text }
            | LedgerEvidence::Other { text } => item(text.len()),
            LedgerEvidence::Unknown => item(0),
        });
        let blocked_on = match self.blocked_on.as_deref() {
            Some(LedgerWait::Session {
                session_id,
                host_id,
            }) => session_id.as_str().len() + host_id.as_str().len(),
            Some(LedgerWait::Question {
                session_id,
                question_id,
            }) => session_id.as_str().len() + question_id.as_str().len(),
            Some(LedgerWait::Pr { url: text } | LedgerWait::Text { text }) => text.len(),
            Some(LedgerWait::Unknown) | None => 0,
        };
        let answer = self.answer.as_deref().map_or(0, |answer| {
            let turn = answer.turn.as_ref().map_or(0, |turn| {
                turn.session_id.as_str().len() + turn.turn_id.as_str().len()
            });
            answer.text.len() + texts(&answer.links) + turn
        });
        let criteria = self.criteria.iter().map(|criterion| {
            item(criterion.text.len() + criterion.evidence.as_ref().map_or(0, String::len))
        });
        self.goal.len()
            + criteria.sum::<usize>()
            + self.area.as_ref().map_or(0, |area| area.as_str().len())
            + texts(&self.decisions)
            + texts(&self.prs)
            + texts(&self.open_questions)
            + self.sessions.iter().map(session).sum::<usize>()
            + self
                .from
                .iter()
                .map(|id| item(id.as_str().len()))
                .sum::<usize>()
            + refs.sum::<usize>()
            + evidence.sum::<usize>()
            + blocked_on
            + answer
    }
}

impl JsonSchema for LedgerEntrySpec {
    fn schema_name() -> Cow<'static, str> {
        "LedgerEntrySpec".into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        LedgerEntryWire::json_schema(generator)
    }
}

/// What the agent writes in a ledger entry, a to-do: every field of it but its id and times.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
struct LedgerEntryWire {
    /// What the work is for, on one line.
    goal: String,
    /// The first of `sessions`, for older peers, which know only one. Read only when
    /// `sessions` is absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session: Option<LedgerSession>,
    /// The sessions doing it, first the main one; absent before one starts. One session can
    /// be on several entries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sessions: Vec<LedgerSession>,
    /// Where it stands. An open entry goes as `active` with `open` set, for older peers.
    status: LedgerStatus,
    /// Set on an open entry, whose `status` says `active` for older peers.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    open: bool,
    /// Set on a checking entry, whose `status` says `active` for older peers.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    checking: bool,
    /// Decisions made along the way, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    decisions: Vec<String>,
    /// The pull requests it opened, by URL.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    prs: Vec<String>,
    /// Questions still open, for the agent or its person.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    open_questions: Vec<String>,
    /// The prompt ids of the person's messages it came from.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    from: Vec<PromptId>,
    /// What it is about elsewhere: a Basecamp to-do or Jira issue it completes or is related
    /// to, or any URL.
    /// A ref this build cannot read, such as one to a tracker newer than it, is left out.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "readable"
    )]
    refs: Vec<LedgerRef>,
    /// What shows it is done: a merged PR, a deploy, an answer given.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    evidence: Vec<LedgerEvidence>,
    /// What it waits for: a session to end, the person to answer a question, a PR to move,
    /// or anything else. Absent when nothing blocks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    blocked_on: Option<Box<LedgerWait>>,
    /// What it is; `work` when absent.
    #[serde(default)]
    kind: LedgerKind,
    /// The agent's answer, on a question task once it answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    answer: Option<Box<LedgerAnswer>>,
    /// Its acceptance criteria, each with what a checker found.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    criteria: Vec<LedgerCriterion>,
    /// The area of its project it belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    area: Option<AreaId>,
    /// Always true from a peer that knows tasks. A put without it comes from an older peer,
    /// and leaves the hub's `sessions` beyond the first, `from`, `refs`, `evidence`,
    /// `blocked_on`, `kind` and `answer` as they are.
    #[serde(default)]
    tasks: bool,
    /// Always true from a peer that knows `criteria` and `area`. A put without it comes from
    /// an older peer, and leaves the hub's criteria and area as they are.
    #[serde(default)]
    checks: bool,
}

/// The items of a list this build can read, leaving out the others.
pub(crate) fn readable<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let items = Vec::<serde_json::Value>::deserialize(deserializer)?;
    Ok(items
        .into_iter()
        .filter_map(|item| serde_json::from_value(item).ok())
        .collect())
}

impl From<LedgerEntryWire> for LedgerEntrySpec {
    fn from(wire: LedgerEntryWire) -> Self {
        // A peer that knows tasks sends every session in `sessions`; its `session` is only
        // a copy of the first, which an agent may leave behind when it empties `sessions`.
        let sessions = if wire.tasks || !wire.sessions.is_empty() {
            wire.sessions
        } else {
            wire.session.into_iter().collect()
        };
        Self {
            goal: wire.goal,
            sessions,
            // `open` and `checking` are notes on `active` only: an agent that copies such a
            // task and sets another status leaves them behind.
            status: match wire.status {
                LedgerStatus::Active if wire.open => LedgerStatus::Open,
                LedgerStatus::Active if wire.checking => LedgerStatus::Checking,
                status => status,
            },
            decisions: wire.decisions,
            prs: wire.prs,
            open_questions: wire.open_questions,
            from: wire.from,
            refs: wire.refs,
            evidence: wire.evidence,
            blocked_on: wire.blocked_on,
            kind: wire.kind,
            answer: wire.answer,
            criteria: wire.criteria,
            area: wire.area,
            tasks: wire.tasks,
            checks: wire.checks,
        }
    }
}

impl From<LedgerEntrySpec> for LedgerEntryWire {
    fn from(spec: LedgerEntrySpec) -> Self {
        let open = spec.status == LedgerStatus::Open;
        let checking = spec.status == LedgerStatus::Checking;
        Self {
            goal: spec.goal,
            session: spec.sessions.first().cloned(),
            sessions: spec.sessions,
            status: if open || checking {
                LedgerStatus::Active
            } else {
                spec.status
            },
            open,
            checking,
            decisions: spec.decisions,
            prs: spec.prs,
            open_questions: spec.open_questions,
            from: spec.from,
            refs: spec.refs,
            evidence: spec.evidence,
            blocked_on: spec.blocked_on,
            kind: spec.kind,
            answer: spec.answer,
            criteria: spec.criteria,
            area: spec.area,
            tasks: true,
            checks: true,
        }
    }
}

/// One piece of work in a person's ledger.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LedgerEntry {
    /// The entry.
    pub entry_id: LedgerEntryId,
    /// What it holds.
    #[serde(flatten)]
    pub spec: LedgerEntrySpec,
    /// When it was written first.
    #[schemars(with = "crate::TimestampSchema")]
    pub created_at: Timestamp,
    /// When it was last changed.
    #[schemars(with = "crate::TimestampSchema")]
    pub updated_at: Timestamp,
    /// Whether the hub gave up bringing the agent back to it, which the person sees. The hub
    /// sets it; the agent never writes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stalled: bool,
    /// What came of finishing the tracker items it completes, which the hub writes: one per
    /// item it set out to, none for an item not tried yet.
    /// A write-back this build cannot read, such as one of a newer state or tracker, is left
    /// out.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "readable"
    )]
    pub write_backs: Vec<LedgerWriteBack>,
    /// When the agent last answered it, which the hub writes. Its answer is unread while
    /// this is later than `seen_at`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<crate::TimestampSchema>")]
    pub answered_at: Option<Timestamp>,
    /// When its person last saw it, with `mark_task_seen`, which the hub writes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<crate::TimestampSchema>")]
    pub seen_at: Option<Timestamp>,
    /// The checker session whose results its criteria hold, which the hub writes; absent
    /// before a checker recorded any in its latest check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_by: Option<SessionId>,
    /// How many of its checks failed since its person last replied to it, which the hub
    /// writes. At 2 it needs its person.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub check_failures: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl LedgerEntry {
    /// Whether its person has not seen its latest answer: answered after they last saw it,
    /// or holding an answer they have never seen.
    pub fn unread(&self) -> bool {
        match (self.answered_at, self.seen_at) {
            (Some(answered), Some(seen)) => answered > seen,
            (Some(_), None) => true,
            (None, seen) => seen.is_none() && self.spec.answer.is_some(),
        }
    }
}

/// One fact a person's agent remembers about them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PersonalFact {
    /// The fact, within its person's memory.
    pub id: FactId,
    /// The fact: one line, at most [`MAX_PERSONAL_FACT_CHARS`].
    pub text: String,
    /// When it was learned, or last changed.
    #[schemars(with = "crate::TimestampSchema")]
    pub learned_at: Timestamp,
}

/// A personal agent command a host carries to its hub for one of its people, sent with
/// [`crate::HostMessage::PersonalAgentCommand`]: the person's agent reading or changing their
/// own state. The hub takes it only from a host its owner owns, as its latest
/// [`crate::HostFacts`] say, and answers it as it would the person's own client, with
/// [`crate::HubMessage::PersonalAgentCommandResult`]; a hub older than this message skips it,
/// so the host hears nothing back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PersonalAgentCommand {
    /// Chosen by the host to match the answer.
    pub request_id: u64,
    /// The person whose agent asks, as the hub knows them.
    pub person: PersonId,
    /// The command.
    pub command: PersonalAgentCommandBody,
}

/// The personal agent commands a host carries, each the client command of the same name.
/// The hub's default name and agent prompt, and whether the integration is on, are not among
/// them: owners set those themselves.
// A command or answer carried once per call, whose largest variant holds a whole ledger
// entry: boxing it would only move that allocation, and change every match on it.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PersonalAgentCommandBody {
    /// `get_personal_agent`.
    GetPersonalAgent,
    /// `set_personal_agent_name`.
    SetPersonalAgentName {
        /// The name; absent returns to the hub's default.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// `list_ledger`.
    ListLedger,
    /// `put_ledger_entry`.
    PutLedgerEntry {
        /// The entry to replace; a new entry when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        entry_id: Option<LedgerEntryId>,
        /// Every field of it.
        entry: LedgerEntrySpec,
    },
    /// `delete_ledger_entry`.
    DeleteLedgerEntry {
        /// The entry.
        entry_id: LedgerEntryId,
    },
    /// `mark_task_seen`.
    MarkTaskSeen {
        /// The task.
        entry_id: LedgerEntryId,
    },
    /// `reply_to_task`.
    ReplyToTask {
        /// The task.
        entry_id: LedgerEntryId,
        /// The reply.
        text: String,
        /// Whether it sends a checking task back to active.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        send_back: bool,
    },
    /// `record_task_check`: a checker session's results. Only a host carries it, naming the
    /// session that recorded them, which the hub refuses when it is one of the task's own
    /// sessions.
    RecordTaskCheck {
        /// The task.
        entry_id: LedgerEntryId,
        /// The checker session, which the host names: the session that called its `check`
        /// tool.
        session_id: SessionId,
        /// What it found, criterion by criterion.
        results: Vec<LedgerCheckResult>,
        /// Whether its check is over, so that the task moves on.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        finished: bool,
    },
    /// `get_personal_memory`.
    GetPersonalMemory,
    /// `set_personal_fact`.
    SetPersonalFact {
        /// The fact to change; a new fact when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fact_id: Option<FactId>,
        /// The fact.
        text: String,
    },
    /// `delete_personal_fact`.
    DeletePersonalFact {
        /// The fact.
        fact_id: FactId,
    },
}

impl From<PersonalAgentCommandBody> for CommandBody {
    fn from(command: PersonalAgentCommandBody) -> Self {
        match command {
            PersonalAgentCommandBody::GetPersonalAgent => CommandBody::GetPersonalAgent,
            PersonalAgentCommandBody::SetPersonalAgentName { name } => {
                CommandBody::SetPersonalAgentName { name }
            }
            PersonalAgentCommandBody::ListLedger => CommandBody::ListLedger,
            PersonalAgentCommandBody::PutLedgerEntry { entry_id, entry } => {
                CommandBody::PutLedgerEntry { entry_id, entry }
            }
            PersonalAgentCommandBody::DeleteLedgerEntry { entry_id } => {
                CommandBody::DeleteLedgerEntry { entry_id }
            }
            PersonalAgentCommandBody::MarkTaskSeen { entry_id } => {
                CommandBody::MarkTaskSeen { entry_id }
            }
            PersonalAgentCommandBody::ReplyToTask {
                entry_id,
                text,
                send_back,
            } => CommandBody::ReplyToTask {
                entry_id,
                text,
                send_back,
            },
            PersonalAgentCommandBody::RecordTaskCheck {
                entry_id,
                session_id,
                results,
                finished,
            } => CommandBody::RecordTaskCheck {
                entry_id,
                session_id,
                results,
                finished,
            },
            PersonalAgentCommandBody::GetPersonalMemory => CommandBody::GetPersonalMemory,
            PersonalAgentCommandBody::SetPersonalFact { fact_id, text } => {
                CommandBody::SetPersonalFact { fact_id, text }
            }
            PersonalAgentCommandBody::DeletePersonalFact { fact_id } => {
                CommandBody::DeletePersonalFact { fact_id }
            }
        }
    }
}

/// The hub's answer to a [`PersonalAgentCommand`], sent with
/// [`crate::HubMessage::PersonalAgentCommandResult`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PersonalAgentCommandResult {
    /// The command's `request_id`.
    pub request_id: u64,
    /// How it went.
    pub outcome: PersonalAgentOutcome,
}

/// How a [`PersonalAgentCommand`] went: the result the person's own client would get, or why
/// it was refused.
// A command or answer carried once per call, whose largest variant holds a whole ledger
// entry: boxing it would only move that allocation, and change every match on it.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum PersonalAgentOutcome {
    /// The person's agent, as the `personal_agent` result.
    PersonalAgent {
        /// The agent.
        agent: PersonalAgent,
    },
    /// The person's ledger, as the `ledger` result.
    Ledger {
        /// Every entry, most recently changed first.
        entries: Vec<LedgerEntry>,
    },
    /// The entry written, as the `ledger_entry` result.
    LedgerEntry {
        /// The entry.
        entry: LedgerEntry,
    },
    /// The person's memory, as the `personal_memory` result.
    PersonalMemory {
        /// Every fact, oldest first.
        facts: Vec<PersonalFact>,
    },
    /// `delete_ledger_entry` applied, as the `applied` result.
    Applied,
    /// The hub refused it and changed nothing: `forbidden` for a host its owner does not own
    /// or a person not on the hub, and as the client command is refused otherwise.
    Rejected {
        /// Why.
        error: ErrorInfo,
    },
}

/// What a personal agent answers a note from herder with when its person need hear nothing of
/// it: its chats get nothing, and the apps show neither the note nor this.
pub const QUIET_REPLY: &str = "(quiet)";

/// What a note from herder to a personal agent is about, for the apps and the agent's queue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NoteAbout {
    /// What happened in a few plain words, for the person: "PR 1342 helper finished".
    pub line: String,
    /// The question or approval request it asks the agent to answer; absent for a note about
    /// anything else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<NoteRequest>,
}

/// A question or approval request of the session a note is from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum NoteRequest {
    /// A question.
    Question {
        /// The question.
        question_id: QuestionId,
    },
    /// An approval request.
    Approval {
        /// The request.
        approval_id: ApprovalId,
    },
}

/// Which queued notes a personal agent no longer needs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NoteWithdrawal {
    /// The personal agent's session.
    pub session_id: SessionId,
    /// The session the notes are from.
    pub sender_session_id: SessionId,
    /// What was resolved there.
    pub resolved: ResolvedRequests,
}

/// The requests of a session that need no answer any more.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ResolvedRequests {
    /// One was answered.
    Request {
        /// The request.
        request: NoteRequest,
    },
    /// A turn ended, and with it every request the session made before; one it makes in a
    /// later turn is still open, whichever of the two messages arrives first.
    Turn {
        /// The event that ended the turn, in the session's journal.
        ended_seq: u64,
    },
}

/// What a personal agent is called, for the machine it runs on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PersonalAgentNamed {
    /// The personal agent's session.
    pub session_id: SessionId,
    /// Its name: its person's for it, or the hub's default.
    pub name: String,
}

impl PersonalAgentOutcome {
    /// The outcome of a personal agent command that answered `result`; `None` for a result
    /// no such command answers with.
    pub fn from_result(result: CommandResult) -> Option<Self> {
        Some(match result {
            CommandResult::PersonalAgent { agent } => Self::PersonalAgent { agent },
            CommandResult::Ledger { entries } => Self::Ledger { entries },
            CommandResult::LedgerEntry { entry } => Self::LedgerEntry { entry },
            CommandResult::PersonalMemory { facts } => Self::PersonalMemory { facts },
            CommandResult::Applied => Self::Applied,
            _ => return None,
        })
    }

    /// The outcome as the client command's result or error.
    pub fn into_result(self) -> Result<CommandResult, ErrorInfo> {
        match self {
            Self::PersonalAgent { agent } => Ok(CommandResult::PersonalAgent { agent }),
            Self::Ledger { entries } => Ok(CommandResult::Ledger { entries }),
            Self::LedgerEntry { entry } => Ok(CommandResult::LedgerEntry { entry }),
            Self::PersonalMemory { facts } => Ok(CommandResult::PersonalMemory { facts }),
            Self::Applied => Ok(CommandResult::Applied),
            Self::Rejected { error } => Err(error),
        }
    }
}

/// A person's `reply_to_task`, carried by the hub to the host their personal agent runs on
/// now, with [`crate::HubMessage::TaskReply`]. The host gives it to the agent as from the
/// person: as their answer to `question_id` while that question is open, and otherwise as a
/// prompt queued under `prompt_id`. It answers with [`crate::HostMessage::TaskReplyResult`].
/// A host from before P43.1 skips it, as a message newer than its build.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TaskReply {
    /// Chosen by the hub to match the result.
    pub request_id: u64,
    /// Who replied: the agent it goes to is theirs.
    pub person: PersonId,
    /// The agent's session.
    pub session_id: SessionId,
    /// The task replied to.
    pub entry_id: LedgerEntryId,
    /// The reply.
    pub text: String,
    /// The agent's open question the reply answers, when the task waits on one asked in
    /// `session_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question_id: Option<QuestionId>,
    /// Chosen by the hub, which adds it to the task's `from`: the id the host queues the reply
    /// under when it goes as a prompt, which the `user_message` starting that turn carries.
    pub prompt_id: PromptId,
}

/// How a [`TaskReply`] went, from the agent's host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TaskReplyResult {
    /// The reply's `request_id`.
    pub request_id: u64,
    /// What happened.
    pub outcome: TaskReplyOutcome,
}

/// What became of a [`TaskReply`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum TaskReplyOutcome {
    /// The agent took it.
    Taken {
        /// Whether it answered the reply's `question_id`, rather than going as the prompt
        /// `prompt_id`: the question had closed, or there was none.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        answered: bool,
    },
    /// The agent did not take it.
    Refused {
        /// Why, for the person, with what fixes it: such as the agent's session not being on
        /// this host any more.
        reason: String,
    },
    /// An outcome newer than this build, so that it does not fail the whole message.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}
