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
//! Every [`SWEEP`] the hub looks at each task of every person whose agent runs ([`sweep`]).
//! An open or active task is idle while none of its sessions runs. Once it is idle and nothing
//! changed for the next of [`GAPS`] (counted from its last change, the last time one of its
//! sessions changed, and the last note), the agent gets a note to pick it back up. The third
//! note marks it stalled, and no more go. A task blocked on text outside herder gets the same
//! three notes, every [`TEXT_WAIT`], and stalls the same way. A task blocked on a session, a
//! question or a pull request gets none, and is never stalled: it gets one note when what it
//! waits for moves. A session it waits on that changed since the task and no longer runs; a
//! question its person answered ([`answered`]); a pull request whose state, checks or review
//! changed since the hub first saw it; or [`TEXT_WAIT`] after the task changed, for a pull
//! request no session tracks. What the hub told the agent about each task is kept
//! ([`TodoWatch`]), counted from the task's `updated_at`: any change the agent makes starts it
//! afresh, and the hub's own writes (`stalled`) change no `updated_at`.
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
    AgentMessage, CiStatus, LedgerEntry, LedgerStatus, LedgerWait, NoteAbout, PermissionMode,
    PersonId, PrState, PromptId, QUIET_REPLY, QuestionId, SessionId, SessionStatus, Timestamp,
    UserId,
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

/// How long a blocked task waits on text, or on a pull request no session tracks, before the
/// agent is told to look at it again.
pub(crate) const TEXT_WAIT: SignedDuration = SignedDuration::from_hours(24);

/// How long a forwarded message's turn may take to start before it is checked anyway.
pub(crate) const STALE: SignedDuration = SignedDuration::from_hours(1);

/// How often the tasks are looked at.
pub(crate) const SWEEP: Duration = Duration::from_secs(5);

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
        prompt.session_id == *agent
            && prompt.state != PromptState::Ended
            && now.duration_since(prompt.sent_at) < STALE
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
             message's id in `from`, and tell your person the tasks, one line each. When a \
             message needs none, answer only `(quiet)`.",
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
    let mut swept = Swept::default();
    for entry in store.ledger(&user)? {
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
        // A reminder counts towards stalling; a wake-up comes once.
        let (note, reminder) = match (&entry.spec.status, entry.spec.blocked_on.as_deref()) {
            (LedgerStatus::Open | LedgerStatus::Active, _) => {
                (pick_up(store, &entry, &watch, now)?, true)
            }
            (LedgerStatus::Blocked, Some(LedgerWait::Text { text })) => {
                (still_waiting(&entry, text, &watch, now), true)
            }
            (LedgerStatus::Blocked, _) => (wake(store, &entry, &mut watch, now)?, false),
            (LedgerStatus::Done | LedgerStatus::Dropped, _) => (None, false),
        };
        if let Some(mut text) = note {
            let mut line = match (reminder, entry.spec.blocked_on.as_deref()) {
                (false, _) => "Moved on",
                (true, Some(LedgerWait::Text { .. })) => "Still waiting",
                (true, _) => "Reminded",
            };
            let key = if reminder {
                watch.notes += 1;
                watch.noted_at = Some(now);
                watch.notes.to_string()
            } else {
                watch.woke = true;
                "wake".to_owned()
            };
            if reminder && watch.notes as usize == GAPS.len() {
                store.set_ledger_stalled(&user, &entry.entry_id, true)?;
                text.push_str(
                    " This is the last reminder: it shows as stalled to your person until it \
                     changes.",
                );
                swept.stalled.push(entry.clone());
                line = "Stalled";
            }
            swept.notes.push(todo_note(&entry, agent, &key, line, text));
        }
        if let (LedgerStatus::Blocked, Some(LedgerWait::Question { question_id })) =
            (&entry.spec.status, entry.spec.blocked_on.as_deref())
            && watch.asked.as_ref() != Some(question_id)
        {
            watch.asked = Some(question_id.clone());
            swept.need_person.push((entry.clone(), question_id.clone()));
        }
        if kept.as_ref() != Some(&watch) {
            store.put_todo_watch(&user, &entry.entry_id, &watch)?;
        }
    }
    for note in &swept.notes {
        store.put_agent_note(person, note)?;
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

/// The note to look again at `entry`, blocked on `text` outside herder, if one is due: every
/// [`TEXT_WAIT`], three times.
fn still_waiting(
    entry: &LedgerEntry,
    text: &str,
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
    Some(format!(
        "[herder] The task \"{}\" ({}) has waited {} hours on: {text}. Look at it again: is it \
         still blocked?",
        entry.spec.goal,
        entry.entry_id,
        now.duration_since(entry.updated_at).as_hours()
    ))
}

/// The one note a blocked `entry` gets when what it waits for moved, if it moved now.
fn wake(
    store: &HubStore,
    entry: &LedgerEntry,
    watch: &mut TodoWatch,
    now: Timestamp,
) -> Result<Option<String>> {
    if watch.woke {
        return Ok(None);
    }
    let waited = now.duration_since(entry.updated_at);
    let todo = format!("\"{}\" ({})", entry.spec.goal, entry.entry_id);
    let text = match entry.spec.blocked_on.as_deref() {
        Some(LedgerWait::Session { session_id, .. }) => match store.current_summary(session_id)? {
            Some(summary) if !running(summary.status) && summary.updated_at > entry.updated_at => {
                Some(format!(
                    "[herder] The session {session_id} that the task {todo} waits on is \
                         no longer running ({}). Look at what it did and move the task on.",
                    status_name(summary.status)
                ))
            }
            _ => None,
        },
        // Answered as it happens: see [`answered`].
        Some(LedgerWait::Question { .. }) => None,
        Some(LedgerWait::Pr { url }) => match store.tracked_pr(url)? {
            Some(pr) => {
                let seen = PrSeen::from(&pr);
                match watch.pr {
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
            None if waited >= TEXT_WAIT => Some(format!(
                "[herder] The task {todo} has waited {} hours on the pull request {url}, \
                 which no session of this hub tracks. Look at it again: is it still blocked?",
                waited.as_hours()
            )),
            None => None,
        },
        // Looked at again every day: see [`still_waiting`].
        Some(LedgerWait::Text { .. } | LedgerWait::Unknown) | None => None,
    };
    Ok(text)
}

/// The notes for each blocked task of any person that waited for `question`, just answered,
/// for the agents `agent_of` gives. Each task is woken once.
pub(crate) fn answered(
    store: &mut HubStore,
    question: &QuestionId,
    agent_of: impl Fn(&PersonId) -> Option<SessionId>,
) -> Result<Vec<(PersonId, AgentNote)>> {
    let mut notes = Vec::new();
    for (user, entry) in store.waiting_on_question(question)? {
        let person = PersonId::new(user.as_str());
        let Some(agent) = agent_of(&person) else {
            continue;
        };
        let mut watch = store
            .todo_watch(&user, &entry.entry_id)?
            .filter(|watch| watch.changed_at == entry.updated_at)
            .unwrap_or_else(|| TodoWatch::new(entry.updated_at));
        if watch.woke {
            continue;
        }
        watch.woke = true;
        store.put_todo_watch(&user, &entry.entry_id, &watch)?;
        let text = format!(
            "[herder] Your person answered the question {question} that the task \"{}\" ({}) \
             waits on. Move the task on.",
            entry.spec.goal, entry.entry_id
        );
        let note = todo_note(&entry, &agent, "wake", "Answered", text);
        store.put_agent_note(&person, &note)?;
        notes.push((person, note));
    }
    Ok(notes)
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
            },
            created_at: at,
            updated_at: at,
            stalled: false,
            write_backs: Vec::new(),
            answered_at: None,
            seen_at: None,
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
        assert!(look(&mut store, minutes(7 + 48 * 60)).is_empty());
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
}
