//! The hub keeps each person's agent on its tasks (`docs/specs/agent-todos.md`, Decided in
//! P43.2).
//!
//! # Nothing is lost
//!
//! Each message the hub forwards to an agent is kept in its database ([`AgentPrompt`]) with how
//! far its turn got. Once no message forwarded to the agent waits for its turn to start or end,
//! the hub checks those whose turn ended ([`capture`]): a message no task names in `from` goes
//! in **one** note to the agent, which lists them all, and every message checked is forgotten,
//! so each is noted at most once and a burst gives one note. A message forwarded to an agent
//! that is no longer the person's, or whose turn did not start within [`STALE`], is checked
//! too: a moved agent loses nothing.
//!
//! # The loop
//!
//! Every [`SWEEP`] the hub looks at each task of every person on the hub whose agent runs
//! ([`sweep`]). An open or active task is idle while none of its sessions runs. Once it is idle
//! and nothing changed for the next of [`GAPS`] (counted from its last change, the last time
//! one of its sessions changed, and the last note), the agent gets a note to pick it back up.
//! The third note marks it stalled, and no more go. A blocked task gets one note when what it
//! waits for moves, also when it had moved before the hub first looked: a session it waits on
//! that no longer runs; a question its person answered ([`answered`]); a pull request that is
//! merged or closed, or whose state, checks or review changed since the hub first saw it.
//! Whatever it waits for, it also gets a note every [`TEXT_WAIT`] to look at it again, three
//! at most, and stalls the same way. What the hub told the agent about each task is kept
//! ([`TodoWatch`]), counted from the task's `updated_at`: any change the agent makes starts it
//! afresh (the same task put again is no change), and the hub's own writes (`stalled`) change
//! no `updated_at`.
//!
//! An agent gets at most [`NOTES_PER_SWEEP`] notes about tasks from one look, and at most
//! [`REMINDERS_PER_HOUR`] reminders an hour. A note over either limit waits for a later look,
//! with nothing about its task changed; the tasks noted least, then longest ago, go first, so
//! none waits forever.
//!
//! A task that just stalled, and one that just became blocked on a question to its person
//! (once per question), are handed to the hub's hooks ([`Swept`]), where P43.4 pushes.
//!
//! Every note is an agent message from the task's first session, else from the agent itself,
//! like the notes about sessions: the agent's chat hides them, and what the agent answers goes
//! to the thread the work was started from.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use herder_protocol::{
    AgentMessage, CiStatus, LedgerEntry, LedgerEntryId, LedgerStatus, LedgerWait, NoteAbout,
    PermissionMode, PersonId, PrState, PromptId, QUIET_REPLY, QuestionId, SessionId, SessionStatus,
    Timestamp, UserId,
};
use jiff::SignedDuration;
use tokio::sync::Notify;

use super::HubStore;
use super::store::Result;
use super::store::agent_chats::AgentNote;
use super::store::agent_todos::{AgentPrompt, PrSeen, PromptState, TodoWatch};

/// How long an idle task waits for each note to pick it back up: the third marks it stalled.
pub(crate) const GAPS: [SignedDuration; 3] = [
    SignedDuration::from_mins(15),
    SignedDuration::from_mins(60),
    SignedDuration::from_mins(240),
];

/// How long a blocked task waits, between notes, before the agent is told to look at it again.
pub(crate) const TEXT_WAIT: SignedDuration = SignedDuration::from_hours(24);

/// How long a forwarded message's turn may take to start before it is checked anyway.
pub(crate) const STALE: SignedDuration = SignedDuration::from_hours(1);

/// How long a message's turn may run, or wait to be tried again after a limit, before it is
/// checked anyway.
pub(crate) const RUNNING: SignedDuration = SignedDuration::from_hours(24);

/// How often the tasks are looked at.
pub(crate) const SWEEP: Duration = Duration::from_secs(5);

/// Most notes about tasks one person's agent gets from one look at them; the rest wait for the
/// next look, so that a person with many due tasks does not start as many turns at once.
pub(crate) const NOTES_PER_SWEEP: usize = 3;

/// Most tasks one person's agent is reminded of within an hour; the rest wait.
pub(crate) const REMINDERS_PER_HOUR: usize = 10;

/// Characters of a message a capture note quotes.
const QUOTED: usize = 300;

/// The hub's clock for the task loop: the wall clock, moved ahead by tests.
#[derive(Clone, Default)]
pub struct AgentClock(Arc<Clock>);

#[derive(Default)]
struct Clock {
    ahead: Mutex<SignedDuration>,
    moved: Notify,
}

impl AgentClock {
    /// Moves the clock ahead by `by` and looks at the tasks at once.
    pub fn advance(&self, by: Duration) {
        let by = SignedDuration::try_from(by).unwrap_or(SignedDuration::MAX);
        let mut ahead = self.0.ahead.lock().unwrap_or_else(PoisonError::into_inner);
        *ahead = ahead.saturating_add(by);
        drop(ahead);
        self.0.moved.notify_one();
    }

    /// The time now.
    pub(crate) fn now(&self) -> Timestamp {
        let ahead = *self.0.ahead.lock().unwrap_or_else(PoisonError::into_inner);
        Timestamp::now()
            .saturating_add(ahead)
            .unwrap_or(Timestamp::MAX)
    }

    /// Once a test moved the clock.
    pub(crate) async fn moved(&self) {
        self.0.moved.notified().await;
    }
}

/// A forwarded message as kept: its first [`QUOTED`] characters.
pub(crate) fn kept_prompt(
    prompt_id: PromptId,
    session_id: SessionId,
    text: &str,
    now: Timestamp,
) -> AgentPrompt {
    let mut quoted: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((cut, _)) = quoted.char_indices().nth(QUOTED) {
        quoted.truncate(cut);
        quoted.push('…');
    }
    AgentPrompt {
        prompt_id,
        session_id,
        text: quoted,
        sent_at: now,
        state: PromptState::Sent,
    }
}

/// Checks the messages forwarded to `person`'s agent, `agent`, once none waits for its turn:
/// the note listing those no task came from, if any. Every message checked is forgotten.
pub(crate) fn capture(
    store: &mut HubStore,
    person: &PersonId,
    agent: &SessionId,
    now: Timestamp,
) -> Result<Option<AgentNote>> {
    let prompts = store.agent_prompts(person)?;
    let waiting = |prompt: &AgentPrompt| {
        let patience = match prompt.state {
            PromptState::Sent => STALE,
            PromptState::Started => RUNNING,
            PromptState::Ended => return false,
        };
        prompt.session_id == *agent && now.duration_since(prompt.sent_at) < patience
    };
    if prompts.iter().any(waiting) {
        return Ok(None);
    }
    if prompts.is_empty() {
        return Ok(None);
    }
    let ledger = store.ledger(&UserId::new(person.as_str()))?;
    let covered = |prompt: &AgentPrompt| {
        ledger
            .iter()
            .any(|entry| entry.spec.from.contains(&prompt.prompt_id))
    };
    let uncovered: Vec<&AgentPrompt> = prompts.iter().filter(|p| !covered(p)).collect();
    let note = uncovered.first().map(|first| {
        let mut text =
            String::from("[herder] No task came from these messages of your person's yet:");
        for prompt in &uncovered {
            text.push_str(&format!("\n- {}: \"{}\"", prompt.prompt_id, prompt.text));
        }
        text.push_str(
            "\nGo through the whole of each: add a task for every request in it, with the \
             message's id in `from`, and answer each request with a `reply` to its task, \
             quoting the words that ask for it, then end with `(quiet)`. When a message needs \
             no task, answer only `(quiet)`.",
        );
        let line = match uncovered.len() {
            1 => "A message without a task".to_owned(),
            n => format!("{n} messages without a task"),
        };
        AgentNote {
            text,
            message: AgentMessage {
                note: Some(Box::new(NoteAbout {
                    line,
                    request: None,
                })),
                sender_session_id: agent.clone(),
                message_id: format!("herder-capture:{}", first.prompt_id),
                hop_count: 1,
                permission_ceiling: PermissionMode::FullAccess,
            },
        }
    });
    // The note is kept before the messages are forgotten: a restart between the two sends it
    // again under the same key, which the agent's machine takes once.
    if let Some(note) = &note {
        store.put_agent_note(person, note)?;
    }
    let checked: Vec<PromptId> = prompts.into_iter().map(|p| p.prompt_id).collect();
    store.forget_agent_prompts(person, &checked)?;
    Ok(note)
}

/// What one look at a person's tasks found.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Swept {
    /// The notes the agent is owed, kept already.
    pub notes: Vec<AgentNote>,
    /// The tasks that became stalled.
    pub stalled: Vec<LedgerEntry>,
    /// The tasks that became blocked on their person, with the question they wait for.
    pub need_person: Vec<(LedgerEntry, QuestionId)>,
}

/// Looks at each task of `person`, whose agent is `agent`, at `now`: the notes it is owed,
/// and the tasks that just stalled or became blocked on their person.
pub(crate) fn sweep(
    store: &mut HubStore,
    person: &PersonId,
    agent: &SessionId,
    now: Timestamp,
) -> Result<Swept> {
    let user = UserId::new(person.as_str());
    store.prune_todo_watches(&user)?;
    let mut watches = store.todo_watches(&user)?;
    let hour_ago = now
        .saturating_sub(SignedDuration::from_hours(1))
        .unwrap_or(now);
    let mut reminded = watches
        .values()
        .filter(|watch| watch.noted_at.is_some_and(|at| at > hour_ago))
        .count();
    let mut swept = Swept::default();
    // What changed, written once the notes are kept: a crash between the two sends the same
    // notes again, under the same keys, which the agent's machine takes once.
    let mut changed: Vec<(LedgerEntryId, TodoWatch)> = Vec::new();
    let mut stalled: Vec<LedgerEntryId> = Vec::new();
    // Those reminded least, then longest ago, first: over the budget, the rest wait, and none
    // waits behind another's later reminders for ever.
    let mut ledger = store.ledger(&user)?;
    ledger.sort_by_key(|entry| {
        let watch = watches
            .get(&entry.entry_id)
            .filter(|watch| watch.changed_at == entry.updated_at);
        let notes = watch.map_or(0, |watch| watch.notes);
        let last = watch
            .and_then(|watch| watch.noted_at)
            .unwrap_or(entry.updated_at);
        (notes, last)
    });
    for entry in ledger {
        let before = watches.remove(&entry.entry_id);
        let kept = before
            .clone()
            .filter(|watch| watch.changed_at == entry.updated_at);
        let mut watch = kept.clone().unwrap_or_else(|| TodoWatch {
            // Which question it was blocked on carries over a change, so the person hears of
            // each question once.
            asked: before.and_then(|watch| watch.asked),
            ..TodoWatch::new(entry.updated_at)
        });
        let full = swept.notes.len() >= NOTES_PER_SWEEP;
        // A reminder counts towards stalling; a wake-up comes once.
        let mut looked = watch.clone();
        let (note, reminder) = match (&entry.spec.status, entry.spec.blocked_on.as_deref()) {
            // A checking task nobody checks is idle too: the agent looks at its checker.
            (LedgerStatus::Open | LedgerStatus::Active | LedgerStatus::Checking, _) => {
                (pick_up(store, &entry, &watch, now)?, true)
            }
            (LedgerStatus::Blocked, wait) => match wake(store, &entry, &mut looked)? {
                Some(text) => (Some(text), false),
                None => (still_waiting(&entry, wait, &watch, now), true),
            },
            (LedgerStatus::Done | LedgerStatus::Dropped, _) => (None, false),
        };
        // Due, but over the budget: it waits, as it is, for a later look.
        let deferred = note.is_some() && (full || (reminder && reminded >= REMINDERS_PER_HOUR));
        if !deferred {
            watch = looked;
        } else if reminder {
            // A deferred reminder still keeps the PR's state as first seen, so that a move
            // before the next look wakes the task; a deferred wake-up keeps nothing, and comes
            // again.
            watch.pr = looked.pr;
        }
        if let (Some(mut text), false) = (note, deferred) {
            let mut line = match (reminder, entry.spec.blocked_on.as_deref()) {
                (false, _) => "Moved on",
                (true, Some(_)) => "Still waiting",
                (true, None) => "Reminded",
            };
            let key = if reminder {
                reminded += 1;
                watch.notes += 1;
                watch.noted_at = Some(now);
                watch.notes.to_string()
            } else {
                watch.woke = true;
                "wake".to_owned()
            };
            if reminder && watch.notes as usize == GAPS.len() {
                text.push_str(
                    " This is the last reminder: it shows as stalled to your person until it \
                     changes.",
                );
                stalled.push(entry.entry_id.clone());
                swept.stalled.push(entry.clone());
                line = "Stalled";
            }
            swept.notes.push(todo_note(&entry, agent, &key, line, text));
        }
        if let (LedgerStatus::Blocked, Some(LedgerWait::Question { question_id, .. })) =
            (&entry.spec.status, entry.spec.blocked_on.as_deref())
            && watch.asked.as_ref() != Some(question_id)
        {
            watch.asked = Some(question_id.clone());
            swept.need_person.push((entry.clone(), question_id.clone()));
        }
        if kept.as_ref() != Some(&watch) {
            changed.push((entry.entry_id.clone(), watch));
        }
    }
    for note in &swept.notes {
        store.put_agent_note(person, note)?;
    }
    for (entry_id, watch) in &changed {
        store.put_todo_watch(&user, entry_id, watch)?;
    }
    for entry_id in &stalled {
        store.set_ledger_stalled(&user, entry_id, true)?;
    }
    Ok(swept)
}

/// The note to pick an open or active `entry` back up, if one is due.
fn pick_up(
    store: &HubStore,
    entry: &LedgerEntry,
    watch: &TodoWatch,
    now: Timestamp,
) -> Result<Option<String>> {
    let Some(gap) = GAPS.get(watch.notes as usize) else {
        return Ok(None);
    };
    let mut since = entry
        .updated_at
        .max(watch.noted_at.unwrap_or(entry.updated_at));
    for session in &entry.spec.sessions {
        let Some(summary) = store.current_summary(&session.session_id)? else {
            continue;
        };
        if running(summary.status) {
            return Ok(None);
        }
        since = since.max(summary.updated_at);
    }
    let idle = now.duration_since(since);
    if idle < *gap {
        return Ok(None);
    }
    Ok(Some(format!(
        "[herder] Pick this task back up: \"{}\" ({}). Nothing on it changed for {} minutes \
         and none of its sessions is running. Work on it now, or `put` it blocked with what it \
         waits for in `blocked_on`, done with its `evidence`, or dropped.",
        entry.spec.goal,
        entry.entry_id,
        idle.as_mins()
    )))
}

/// The note to look again at the blocked `entry`, which waits on `wait`, if one is due: every
/// [`TEXT_WAIT`], three times.
fn still_waiting(
    entry: &LedgerEntry,
    wait: Option<&LedgerWait>,
    watch: &TodoWatch,
    now: Timestamp,
) -> Option<String> {
    if watch.notes as usize >= GAPS.len() {
        return None;
    }
    let since = entry
        .updated_at
        .max(watch.noted_at.unwrap_or(entry.updated_at));
    if now.duration_since(since) < TEXT_WAIT {
        return None;
    }
    let what = match wait {
        Some(LedgerWait::Text { text }) => text.clone(),
        Some(LedgerWait::Session { session_id, .. }) => format!("the session {session_id}"),
        Some(LedgerWait::Question {
            session_id,
            question_id,
        }) => format!("the question {question_id} in the session {session_id}"),
        Some(LedgerWait::Pr { url }) => format!("the pull request {url}"),
        Some(LedgerWait::Unknown) | None => "something it does not name".to_owned(),
    };
    Some(format!(
        "[herder] The task \"{}\" ({}) has waited {} hours on: {what}. Look at it again: is it \
         still blocked?",
        entry.spec.goal,
        entry.entry_id,
        now.duration_since(entry.updated_at).as_hours()
    ))
}

/// The one note a blocked `entry` gets when what it waits for moved, if it moved now.
fn wake(store: &HubStore, entry: &LedgerEntry, watch: &mut TodoWatch) -> Result<Option<String>> {
    if watch.woke {
        return Ok(None);
    }
    let todo = format!("\"{}\" ({})", entry.spec.goal, entry.entry_id);
    let text = match entry.spec.blocked_on.as_deref() {
        // Also one that stopped before the task was blocked on it: nothing else would wake it.
        Some(LedgerWait::Session { session_id, .. }) => match store.current_summary(session_id)? {
            Some(summary) if !running(summary.status) => Some(format!(
                "[herder] The session {session_id} that the task {todo} waits on is \
                         no longer running ({}). Look at what it did and move the task on.",
                status_name(summary.status)
            )),
            _ => None,
        },
        // Answered as it happens (see [`answered`]), or before the hub first looked.
        Some(LedgerWait::Question {
            session_id,
            question_id,
        }) => store
            .question_answered(session_id, question_id)?
            .then(|| answered_text(question_id, &todo)),
        Some(LedgerWait::Pr { url }) => match store.tracked_pr(url)? {
            Some(pr) => {
                let seen = PrSeen::from(&pr);
                match watch.pr {
                    // Merged or closed already: nothing more will move it.
                    None if matches!(seen.state, PrState::Merged | PrState::Closed) => {
                        watch.pr = Some(seen);
                        Some(format!(
                            "[herder] The pull request {url} that the task {todo} waits on is \
                             {} already. Move the task on.",
                            pr_state_name(seen.state),
                        ))
                    }
                    None => {
                        watch.pr = Some(seen);
                        None
                    }
                    Some(before) if moved(before, seen) => Some(format!(
                        "[herder] The pull request {url} that the task {todo} waits on \
                         changed: it is {}, its checks {}, its review {}. Move the task on.",
                        pr_state_name(seen.state),
                        ci_name(seen.ci),
                        review_name(seen.review),
                    )),
                    Some(_) => None,
                }
            }
            // Looked at again every day, as any blocked task: see [`still_waiting`].
            None => None,
        },
        // Looked at again every day: see [`still_waiting`].
        Some(LedgerWait::Text { .. } | LedgerWait::Unknown) | None => None,
    };
    Ok(text)
}

/// The notes for each blocked task of any person that waited for `question` of `session`,
/// just answered, for the agents `agent_of` gives. Each task is woken once.
pub(crate) fn answered(
    store: &mut HubStore,
    session: &SessionId,
    question: &QuestionId,
    agent_of: impl Fn(&PersonId) -> Option<SessionId>,
) -> Result<Vec<(PersonId, AgentNote)>> {
    let mut notes = Vec::new();
    for (user, entry) in store.waiting_on_question(session, question)? {
        let person = PersonId::new(user.as_str());
        let Some(agent) = agent_of(&person) else {
            continue;
        };
        // The question it was last found blocked on outlives a change, as in [`sweep`].
        let kept = store.todo_watch(&user, &entry.entry_id)?;
        let asked = kept.as_ref().and_then(|watch| watch.asked.clone());
        let mut watch = kept
            .filter(|watch| watch.changed_at == entry.updated_at)
            .unwrap_or_else(|| TodoWatch {
                asked,
                ..TodoWatch::new(entry.updated_at)
            });
        if watch.woke {
            continue;
        }
        watch.woke = true;
        let todo = format!("\"{}\" ({})", entry.spec.goal, entry.entry_id);
        let text = answered_text(question, &todo);
        let note = todo_note(&entry, &agent, "wake", "Answered", text);
        // The note is kept before the wake is: a stop between the two sends it twice, not never.
        store.put_agent_note(&person, &note)?;
        store.put_todo_watch(&user, &entry.entry_id, &watch)?;
        notes.push((person, note));
    }
    Ok(notes)
}

/// The note that the question `question` a task `todo` waits on was answered.
fn answered_text(question: &QuestionId, todo: &str) -> String {
    format!(
        "[herder] Your person answered the question {question} that the task {todo} waits on. \
         Move the task on."
    )
}

/// A note about `entry`, keyed by its last change and `key`: from its first session, else
/// from the agent. The person reads it, folded, as `what` and the task's goal.
fn todo_note(
    entry: &LedgerEntry,
    agent: &SessionId,
    key: &str,
    what: &str,
    text: String,
) -> AgentNote {
    let sender = entry
        .spec
        .sessions
        .first()
        .map_or_else(|| agent.clone(), |session| session.session_id.clone());
    AgentNote {
        text: format!(
            "{text} When your person need hear nothing of it, answer only `{QUIET_REPLY}`."
        ),
        message: AgentMessage {
            note: Some(Box::new(NoteAbout {
                line: format!("{what}: {}", short(&entry.spec.goal)),
                request: None,
            })),
            sender_session_id: sender,
            message_id: format!(
                "herder-task:{}:{}:{key}",
                entry.entry_id,
                entry.updated_at.as_millisecond()
            ),
            hop_count: 1,
            permission_ceiling: PermissionMode::FullAccess,
        },
    }
}

/// The note telling `person`'s agent, `agent`, that its person started `entry`, a new
/// native task that completes a tracker item.
pub(crate) fn started_note(entry: &LedgerEntry, agent: &SessionId) -> AgentNote {
    let item = entry
        .spec
        .refs
        .iter()
        .find_map(|r| match &r.target {
            herder_protocol::LedgerRefTarget::Task(task) => Some(task.url.as_str()),
            herder_protocol::LedgerRefTarget::Url(_) => None,
        })
        .unwrap_or_default();
    todo_note(
        entry,
        agent,
        "start",
        "Started",
        format!(
            "[herder] Your person pressed Start on {item}, so it is your task {} now, open, \
             with the item as the ref it completes. Run it as you run any task, and set it done \
             with its evidence once it is.",
            entry.entry_id
        ),
    )
}

/// The note telling the agent how the check of `entry` ended, keyed by when it ended.
pub(crate) fn checked_note(entry: &LedgerEntry, agent: &SessionId) -> AgentNote {
    use herder_protocol::LedgerCriterionState;
    let spec = &entry.spec;
    let passed = spec
        .criteria
        .iter()
        .filter(|c| c.state == LedgerCriterionState::Passed)
        .count();
    let total = spec.criteria.len();
    let listed = |state: LedgerCriterionState| {
        spec.criteria
            .iter()
            .filter(|c| c.state == state)
            .map(|c| match &c.evidence {
                Some(evidence) => format!("\n- {} ({evidence})", c.text),
                None => format!("\n- {}", c.text),
            })
            .collect::<String>()
    };
    let text = match spec.status {
        LedgerStatus::Done => format!(
            "[herder] The checker passed all {total} criteria of your task {}, so it is done.",
            entry.entry_id
        ),
        LedgerStatus::Active => format!(
            "[herder] The checker failed your task {} ({passed} of {total} passed), so it is \
             active again; this is its failure {} in a row. Fix what failed, then set it \
             checking again for a new check:{}",
            entry.entry_id,
            entry.check_failures,
            listed(LedgerCriterionState::Failed)
        ),
        _ if spec
            .criteria
            .iter()
            .any(|c| c.state == LedgerCriterionState::NeedsPerson) =>
        {
            format!(
                "[herder] The checker passed {passed} of {total} criteria of your task {}; \
                 these need your person, who sees them under Needs you. Ask them if they need \
                 more from you:{}",
                entry.entry_id,
                listed(LedgerCriterionState::NeedsPerson)
            )
        }
        _ => format!(
            "[herder] The checker passed all {total} criteria of your task {}; it stays \
             checking until the PR given as its evidence merges, which your person sees as \
             ready to merge. Set it done once it has.",
            entry.entry_id
        ),
    };
    todo_note(entry, agent, "check", "Checked", text)
}

/// `text` cut to a short line for the person.
fn short(text: &str) -> String {
    match text.char_indices().nth(80) {
        Some((cut, _)) => format!("{}…", &text[..cut]),
        None => text.to_owned(),
    }
}

/// Whether a session with `status` is running: its tasks are not idle.
fn running(status: SessionStatus) -> bool {
    matches!(
        status,
        SessionStatus::Running | SessionStatus::WaitingForCapacity
    )
}

/// Whether a pull request seen as `before` moved by `now`: its state or review changed, or
/// its checks finished differently.
fn moved(before: PrSeen, now: PrSeen) -> bool {
    before.state != now.state
        || before.review != now.review
        || (before.ci != now.ci && now.ci != CiStatus::Pending)
}

fn status_name(status: SessionStatus) -> &'static str {
    match status {
        SessionStatus::Idle => "idle",
        SessionStatus::Running => "running",
        SessionStatus::WaitingForCapacity => "waiting for capacity",
        SessionStatus::NeedsYou => "waiting for an answer",
        SessionStatus::NeedsLogin => "waiting for a login",
        SessionStatus::Error => "failed",
        SessionStatus::Archived => "archived",
        SessionStatus::Moved => "moved",
        SessionStatus::Unknown => "in an unknown state",
    }
}

fn pr_state_name(state: PrState) -> &'static str {
    match state {
        PrState::Draft => "a draft",
        PrState::Open => "open",
        PrState::Merged => "merged",
        PrState::Closed => "closed",
    }
}

fn ci_name(ci: CiStatus) -> &'static str {
    match ci {
        CiStatus::None => "none",
        CiStatus::Pending => "running",
        CiStatus::Passing => "passing",
        CiStatus::Failing => "failing",
    }
}

fn review_name(review: herder_protocol::ReviewStatus) -> &'static str {
    use herder_protocol::ReviewStatus;
    match review {
        ReviewStatus::None => "none",
        ReviewStatus::Required => "waiting",
        ReviewStatus::Approved => "approved",
        ReviewStatus::ChangesRequested => "changes requested",
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use herder_protocol::{
        HostId, LedgerEntryId, LedgerEntrySpec, Mergeable, ProjectId, PullRequest, ReviewStatus,
        SessionSummary,
    };

    use super::*;

    pub(crate) const PR: &str = "https://github.com/org/app/pull/7";

    fn ada() -> PersonId {
        PersonId::new("4f1c2b0e-0000-4000-8000-00000000000a")
    }

    pub(crate) fn pr(state: PrState, ci: CiStatus, review: ReviewStatus) -> PullRequest {
        PullRequest {
            number: 7,
            url: PR.into(),
            title: "Fix the padding".into(),
            head_branch: None,
            head_sha: None,
            unresolved_threads: None,
            state,
            ci,
            review,
            mergeable: Mergeable::Unknown,
        }
    }

    /// The session `work` on the mac, tracking `prs`, as the hub's index has it.
    pub(crate) fn tracks(store: &mut HubStore, prs: Vec<PullRequest>, at: Timestamp) {
        let summary = SessionSummary {
            session_id: SessionId::new("work"),
            project_id: ProjectId::new("github.com/org/app"),
            repo: "/app".into(),
            branch: None,
            status: SessionStatus::Idle,
            prs,
            parent: None,
            parent_host: None,
            task: None,
            title: None,
            summary: None,
            head_seq: 1,
            updated_at: at,
            chat: false,
            origin: None,
            personal_agent: None,
            schedule_run: None,
        };
        store.put_summary(&HostId::new("mac"), &summary).unwrap();
    }

    /// Puts ada's task `id`, with `status` and what it waits for, as changed `at`.
    fn task(
        store: &mut HubStore,
        id: &str,
        status: LedgerStatus,
        wait: Option<LedgerWait>,
        at: Timestamp,
    ) {
        let entry = LedgerEntry {
            entry_id: LedgerEntryId::new(id),
            spec: LedgerEntrySpec {
                goal: format!("Task {id}"),
                sessions: Vec::new(),
                status,
                decisions: Vec::new(),
                prs: Vec::new(),
                open_questions: Vec::new(),
                from: Vec::new(),
                refs: Vec::new(),
                evidence: Vec::new(),
                blocked_on: wait.map(Box::new),
                kind: herder_protocol::LedgerKind::Work,
                answer: None,
                tasks: true,
                checks: true,
                criteria: Vec::new(),
                area: None,
            },
            created_at: at,
            updated_at: at,
            stalled: false,
            write_backs: Vec::new(),
            answered_at: None,
            seen_at: None,
            checked_by: None,
            check_failures: 0,
        };
        let user = UserId::new(ada().as_str());
        assert!(store.put_ledger_entry(&user, &entry).unwrap());
    }

    #[test]
    fn a_blocked_task_whose_wait_is_over_already_wakes_and_any_other_is_looked_at_daily() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = HubStore::open(dir.path().join("hub.db")).unwrap();
        let agent = SessionId::new("agent");
        let t0: Timestamp = "2027-01-15T08:00:00Z".parse().unwrap();
        let hours = |n: i64| t0.checked_add(SignedDuration::from_hours(n)).unwrap();
        // The session "work" stopped, and its PR merged, before the tasks were blocked on them.
        let merged = pr(PrState::Merged, CiStatus::Passing, ReviewStatus::Approved);
        tracks(&mut store, vec![merged], t0);
        let session = LedgerWait::Session {
            session_id: SessionId::new("work"),
            host_id: HostId::new("mac"),
        };
        task(
            &mut store,
            "session",
            LedgerStatus::Blocked,
            Some(session),
            hours(1),
        );
        let on_pr = LedgerWait::Pr { url: PR.into() };
        task(
            &mut store,
            "pr",
            LedgerStatus::Blocked,
            Some(on_pr),
            hours(1),
        );
        let untracked = LedgerWait::Pr {
            url: "https://github.com/org/app/pull/99".into(),
        };
        task(
            &mut store,
            "far",
            LedgerStatus::Blocked,
            Some(untracked),
            hours(1),
        );
        let look = |store: &mut HubStore, at| sweep(store, &ada(), &agent, at).unwrap();

        let first = look(&mut store, hours(1));
        let woke: Vec<&str> = first
            .notes
            .iter()
            .map(|n| n.message.message_id.as_str())
            .collect();
        assert_eq!(woke.len(), 2, "{woke:?}");
        assert!(woke.iter().any(|id| id.starts_with("herder-task:session:")));
        assert!(woke.iter().any(|id| id.starts_with("herder-task:pr:")));
        assert!(
            look(&mut store, hours(2)).notes.is_empty(),
            "each wakes once"
        );

        // Every blocked task is looked at again each day, and stalls after the third time.
        for day in 1..=3 {
            let swept = look(&mut store, hours(1 + 24 * day));
            assert_eq!(swept.notes.len(), 3, "day {day}: {:?}", swept.notes);
            assert_eq!(swept.stalled.len(), if day == 3 { 3 } else { 0 });
        }
        assert!(look(&mut store, hours(1 + 24 * 5)).notes.is_empty());
        let user = UserId::new(ada().as_str());
        assert!(
            store
                .ledger(&user)
                .unwrap()
                .iter()
                .all(|entry| entry.stalled)
        );
    }

    #[test]
    fn reminders_come_a_few_at_a_time_and_none_is_lost() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = HubStore::open(dir.path().join("hub.db")).unwrap();
        let agent = SessionId::new("agent");
        let t0: Timestamp = "2027-01-15T08:00:00Z".parse().unwrap();
        let minutes = |n: i64| t0.checked_add(SignedDuration::from_mins(n)).unwrap();
        // Twelve idle tasks, all due their first reminder at once.
        for n in 0..12 {
            task(
                &mut store,
                &format!("t{n:02}"),
                LedgerStatus::Open,
                None,
                t0,
            );
        }
        // A look a minute, for two hours: at most three notes a look and ten in any hour, and
        // every task gets its first reminder.
        let mut sent: Vec<(i64, String)> = Vec::new();
        for at in 15..135 {
            let notes = sweep(&mut store, &ada(), &agent, minutes(at))
                .unwrap()
                .notes;
            assert!(notes.len() <= NOTES_PER_SWEEP, "{notes:?}");
            sent.extend(notes.into_iter().map(|note| (at, note.message.message_id)));
        }
        for start in 15..75 {
            let within = sent
                .iter()
                .filter(|(at, _)| (start..start + 60).contains(at))
                .count();
            assert!(
                within <= REMINDERS_PER_HOUR,
                "{within} from minute {start}: {sent:?}"
            );
        }
        let first: std::collections::HashSet<&str> = sent
            .iter()
            .filter(|(_, id)| id.ends_with(":1"))
            .map(|(_, id)| id.as_str())
            .collect();
        assert_eq!(first.len(), 12, "{sent:?}");
        assert_eq!(
            sent.iter().filter(|(_, id)| id.ends_with(":1")).count(),
            12,
            "each once"
        );
    }

    fn blocked_on_pr(store: &mut HubStore, at: Timestamp) -> LedgerEntryId {
        let entry = LedgerEntry {
            entry_id: LedgerEntryId::new("todo"),
            spec: LedgerEntrySpec {
                goal: "Land the fix".into(),
                sessions: Vec::new(),
                status: LedgerStatus::Blocked,
                decisions: Vec::new(),
                prs: Vec::new(),
                open_questions: Vec::new(),
                from: Vec::new(),
                refs: Vec::new(),
                evidence: Vec::new(),
                blocked_on: Some(Box::new(LedgerWait::Pr { url: PR.into() })),
                kind: herder_protocol::LedgerKind::Work,
                answer: None,
                tasks: true,
                checks: true,
                criteria: Vec::new(),
                area: None,
            },
            created_at: at,
            updated_at: at,
            stalled: false,
            write_backs: Vec::new(),
            answered_at: None,
            seen_at: None,
            checked_by: None,
            check_failures: 0,
        };
        let user = UserId::new(ada().as_str());
        assert!(store.put_ledger_entry(&user, &entry).unwrap());
        entry.entry_id
    }

    #[test]
    fn a_to_do_blocked_on_a_pr_wakes_once_when_it_moves() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = HubStore::open(dir.path().join("hub.db")).unwrap();
        let agent = SessionId::new("agent");
        let t0: Timestamp = "2027-01-15T08:00:00Z".parse().unwrap();
        let minutes = |n: i64| t0.checked_add(SignedDuration::from_mins(n)).unwrap();
        let open = pr(PrState::Open, CiStatus::Pending, ReviewStatus::Required);
        tracks(&mut store, vec![open.clone()], t0);
        blocked_on_pr(&mut store, t0);
        let look = |store: &mut HubStore, at| sweep(store, &ada(), &agent, at).unwrap().notes;

        // First seen; then a new push restarts its checks: nothing moved.
        assert!(look(&mut store, minutes(1)).is_empty());
        let restarted = pr(PrState::Open, CiStatus::Pending, ReviewStatus::Required);
        tracks(&mut store, vec![restarted], minutes(2));
        assert!(look(&mut store, minutes(3)).is_empty());

        // Its checks finish: one note, and no more however it moves after.
        let passed = pr(PrState::Open, CiStatus::Passing, ReviewStatus::Required);
        tracks(&mut store, vec![passed], minutes(4));
        let notes = look(&mut store, minutes(5));
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(
            notes[0].text.contains("its checks passing"),
            "{}",
            notes[0].text
        );
        let about = notes[0].message.note.as_ref().unwrap();
        assert_eq!(
            about.line, "Moved on: Land the fix",
            "the person's line has no ids"
        );
        assert_eq!(
            store.agent_notes(&ada()).unwrap(),
            notes,
            "kept until taken"
        );
        let merged = pr(PrState::Merged, CiStatus::Passing, ReviewStatus::Approved);
        tracks(&mut store, vec![merged], minutes(6));
        assert!(look(&mut store, minutes(7)).is_empty());
        // Still blocked a day on, it is looked at again, as any blocked task.
        let again = look(&mut store, minutes(7 + 24 * 60));
        assert_eq!(again.len(), 1, "{again:?}");
        assert!(
            again[0].text.contains("Look at it again"),
            "{}",
            again[0].text
        );
    }

    #[test]
    fn a_task_blocked_on_its_person_is_reported_once_per_question() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = HubStore::open(dir.path().join("hub.db")).unwrap();
        let agent = SessionId::new("agent");
        let user = UserId::new(ada().as_str());
        let t0: Timestamp = "2027-01-15T08:00:00Z".parse().unwrap();
        let put = |store: &mut HubStore, question: &str, at: Timestamp| {
            let mut entry = store
                .ledger_entry(&user, &LedgerEntryId::new("todo"))
                .unwrap();
            if entry.is_none() {
                blocked_on_pr(store, t0);
                entry = store
                    .ledger_entry(&user, &LedgerEntryId::new("todo"))
                    .unwrap();
            }
            let mut entry = entry.unwrap();
            entry.spec.blocked_on = Some(Box::new(LedgerWait::Question {
                session_id: agent.clone(),
                question_id: QuestionId::new(question),
            }));
            entry.updated_at = at;
            assert!(store.put_ledger_entry(&user, &entry).unwrap());
        };
        let asked = |store: &mut HubStore, at| {
            sweep(store, &ada(), &agent, at)
                .unwrap()
                .need_person
                .into_iter()
                .map(|(_, question)| question.as_str().to_owned())
                .collect::<Vec<_>>()
        };
        put(&mut store, "q1", t0);
        assert_eq!(asked(&mut store, t0), ["q1"]);
        assert!(asked(&mut store, t0).is_empty());
        // Changed, still on the same question: not again.
        let later = t0.checked_add(SignedDuration::from_mins(5)).unwrap();
        put(&mut store, "q1", later);
        assert!(asked(&mut store, later).is_empty());
        put(
            &mut store,
            "q2",
            later.checked_add(SignedDuration::from_mins(1)).unwrap(),
        );
        assert_eq!(asked(&mut store, later), ["q2"]);
    }

    #[test]
    fn a_review_or_a_merge_moves_a_pr() {
        let open = PrSeen::from(&pr(
            PrState::Open,
            CiStatus::Passing,
            ReviewStatus::Required,
        ));
        let review = PrSeen {
            review: ReviewStatus::ChangesRequested,
            ..open
        };
        let merged = PrSeen {
            state: PrState::Merged,
            ..open
        };
        let failing = PrSeen {
            ci: CiStatus::Failing,
            ..open
        };
        let pending = PrSeen {
            ci: CiStatus::Pending,
            ..open
        };
        for now in [review, merged, failing] {
            assert!(moved(open, now), "{now:?}");
        }
        assert!(!moved(open, pending));
        assert!(!moved(open, open));
    }

    #[test]
    fn capture_waits_for_the_turn_that_goes_on_with_a_message_set_aside() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = HubStore::open(dir.path().join("hub.db")).unwrap();
        let agent = SessionId::new("agent");
        let t0: Timestamp = "2027-01-15T08:00:00Z".parse().unwrap();
        let mut prompt = kept_prompt(PromptId::new("p1"), agent.clone(), "Fix it.", t0);
        prompt.state = PromptState::Started;
        store.put_agent_prompt(&ada(), &prompt).unwrap();
        // Its turn ran for longer than a message may wait for one when it was set aside.
        let aside = t0.checked_add(STALE * 2).unwrap();
        store.agent_prompts_aside(&agent, aside).unwrap();
        assert!(
            capture(&mut store, &ada(), &agent, aside)
                .unwrap()
                .is_none()
        );
        let later = aside.checked_add(STALE).unwrap();
        assert!(
            capture(&mut store, &ada(), &agent, later)
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn capture_waits_for_the_burst_and_notes_each_message_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = HubStore::open(dir.path().join("hub.db")).unwrap();
        let agent = SessionId::new("agent");
        let t0: Timestamp = "2027-01-15T08:00:00Z".parse().unwrap();
        for (id, state) in [("p1", PromptState::Ended), ("p2", PromptState::Sent)] {
            let mut prompt = kept_prompt(PromptId::new(id), agent.clone(), "Fix it.", t0);
            prompt.state = state;
            store.put_agent_prompt(&ada(), &prompt).unwrap();
        }
        // One message's turn has not started: nothing yet.
        assert!(capture(&mut store, &ada(), &agent, t0).unwrap().is_none());
        // It never does: within the hour it counts as lost, and both are noted, once.
        let later = t0.checked_add(STALE).unwrap();
        let note = capture(&mut store, &ada(), &agent, later).unwrap().unwrap();
        assert!(
            note.text.contains("p1") && note.text.contains("p2"),
            "{}",
            note.text
        );
        assert_eq!(note.message.message_id, "herder-capture:p1");
        assert!(
            capture(&mut store, &ada(), &agent, later)
                .unwrap()
                .is_none()
        );
        assert!(store.agent_prompts(&ada()).unwrap().is_empty());
    }

    #[test]
    fn a_long_turn_keeps_its_message_for_a_day() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = HubStore::open(dir.path().join("hub.db")).unwrap();
        let agent = SessionId::new("agent");
        let t0: Timestamp = "2027-01-15T08:00:00Z".parse().unwrap();
        let mut prompt = kept_prompt(PromptId::new("p1"), agent.clone(), "Port the app.", t0);
        prompt.state = PromptState::Started;
        store.put_agent_prompt(&ada(), &prompt).unwrap();
        // Its turn runs for hours, or waits for a limit to reset: the agent may still add
        // the task.
        let hours = |n| t0.checked_add(SignedDuration::from_hours(n)).unwrap();
        assert!(
            capture(&mut store, &ada(), &agent, hours(5))
                .unwrap()
                .is_none()
        );
        assert_eq!(store.agent_prompts(&ada()).unwrap().len(), 1);
        // A day on, it is checked anyway.
        let note = capture(&mut store, &ada(), &agent, hours(24))
            .unwrap()
            .unwrap();
        assert!(note.text.contains("p1"), "{}", note.text);
    }

    #[test]
    fn a_pr_first_seen_as_its_reminder_waits_still_wakes_its_task() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = HubStore::open(dir.path().join("hub.db")).unwrap();
        let agent = SessionId::new("agent");
        let t0: Timestamp = "2027-01-15T08:00:00Z".parse().unwrap();
        let minutes = |n: i64| t0.checked_add(SignedDuration::from_mins(n)).unwrap();
        // Three idle tasks fill a look, and come first, being older than the one on a PR no
        // session tracked until now.
        for id in ["a", "b", "c"] {
            task(&mut store, id, LedgerStatus::Open, None, minutes(-1));
        }
        blocked_on_pr(&mut store, t0);
        let open = pr(PrState::Open, CiStatus::Pending, ReviewStatus::Required);
        tracks(&mut store, vec![open], minutes(24 * 60));
        let day = 24 * 60 + 1;
        let first = sweep(&mut store, &ada(), &agent, minutes(day))
            .unwrap()
            .notes;
        assert_eq!(first.len(), NOTES_PER_SWEEP, "{first:?}");
        assert!(first.iter().all(|note| !note.text.contains("pull request")));

        // The PR moves before the next look: the task wakes.
        let passed = pr(PrState::Open, CiStatus::Passing, ReviewStatus::Required);
        tracks(&mut store, vec![passed], minutes(day + 1));
        let next = sweep(&mut store, &ada(), &agent, minutes(day + 2))
            .unwrap()
            .notes;
        assert!(
            next.iter()
                .any(|note| note.text.contains("its checks passing")),
            "{next:?}"
        );
    }

    #[test]
    fn a_question_answered_after_a_change_is_not_asked_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = HubStore::open(dir.path().join("hub.db")).unwrap();
        let agent = SessionId::new("agent");
        let t0: Timestamp = "2027-01-15T08:00:00Z".parse().unwrap();
        let minutes = |n: i64| t0.checked_add(SignedDuration::from_mins(n)).unwrap();
        let wait = || LedgerWait::Question {
            session_id: agent.clone(),
            question_id: QuestionId::new("q1"),
        };
        let asked =
            |store: &mut HubStore, at| sweep(store, &ada(), &agent, at).unwrap().need_person.len();
        task(&mut store, "t", LedgerStatus::Blocked, Some(wait()), t0);
        assert_eq!(asked(&mut store, minutes(1)), 1);
        // The agent changes the task; then the person answers, before the next look.
        task(
            &mut store,
            "t",
            LedgerStatus::Blocked,
            Some(wait()),
            minutes(2),
        );
        let woke = answered(&mut store, &agent, &QuestionId::new("q1"), |_| {
            Some(agent.clone())
        })
        .unwrap();
        assert_eq!(woke.len(), 1);
        assert_eq!(
            asked(&mut store, minutes(3)),
            0,
            "the person heard of it once"
        );
    }
}
