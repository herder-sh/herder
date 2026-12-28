//! What the hub keeps to hold each person's agent to its tasks (`docs/specs/agent-todos.md`,
//! Decided in P43.2), across its own restarts and the agent's moves: the messages it forwarded
//! to the agent and has not checked for a task yet, and what it last told the agent about each
//! task.
//!
//! Every read and write of one person's rows takes the person.

use std::collections::HashMap;

use herder_protocol::{
    CiStatus, HostId, LedgerEntry, LedgerEntryId, PersonId, PrState, PromptId, PullRequest,
    QuestionId, ReviewStatus, SessionId, SessionSummary, Timestamp, Tracker, UserId,
};
use herder_store::SqlTime;
use rusqlite::types::Type;
use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use super::{CURRENT, HubStore, Result};

/// A message the hub forwarded to a person's agent, not checked for a task yet.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentPrompt {
    /// The id its `user_message` item carries.
    pub prompt_id: PromptId,
    /// The agent session it went to.
    pub session_id: SessionId,
    /// The start of what it says, for the note.
    pub text: String,
    /// When it was forwarded.
    pub sent_at: Timestamp,
    /// How far its turn got.
    pub state: PromptState,
}

/// How far the turn of a forwarded message got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptState {
    /// Forwarded; its turn has not started.
    Sent,
    /// Its turn runs.
    Started,
    /// Its turn ended.
    Ended,
}

impl PromptState {
    fn name(self) -> &'static str {
        match self {
            Self::Sent => "sent",
            Self::Started => "started",
            Self::Ended => "ended",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "sent" => Self::Sent,
            "started" => Self::Started,
            "ended" => Self::Ended,
            _ => return None,
        })
    }
}

/// What the hub told the agent about one task since the task last changed.
#[derive(Clone, Debug, PartialEq)]
pub struct TodoWatch {
    /// The task's `updated_at` this counts from: a task changed since starts afresh.
    pub changed_at: Timestamp,
    /// Pick-up notes sent.
    pub notes: u32,
    /// When the last one went.
    pub noted_at: Option<Timestamp>,
    /// Whether a blocked task was woken.
    pub woke: bool,
    /// The state of the pull request it waits on, as first seen; none while the hub tracks it
    /// in no session.
    pub pr: Option<PrSeen>,
    /// The question to its person it was last found blocked on, kept across changes.
    pub asked: Option<QuestionId>,
}

impl TodoWatch {
    /// Nothing told yet about a task last changed at `changed_at`.
    pub fn new(changed_at: Timestamp) -> Self {
        Self {
            changed_at,
            notes: 0,
            noted_at: None,
            woke: false,
            pr: None,
            asked: None,
        }
    }
}

/// What of a pull request's state wakes a task waiting on it when it changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrSeen {
    /// Open, merged, closed.
    pub state: PrState,
    /// Its checks.
    pub ci: CiStatus,
    /// Its review.
    pub review: ReviewStatus,
}

impl From<&PullRequest> for PrSeen {
    fn from(pr: &PullRequest) -> Self {
        Self {
            state: pr.state,
            ci: pr.ci,
            review: pr.review,
        }
    }
}

impl HubStore {
    /// Keeps `prompt`, just forwarded to `person`'s agent.
    pub fn put_agent_prompt(&mut self, person: &PersonId, prompt: &AgentPrompt) -> Result<()> {
        self.conn
            .prepare_cached(
                "INSERT INTO agent_prompts (prompt_id, person_id, session_id, text, sent_at, state)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (prompt_id) DO NOTHING",
            )?
            .execute(params![
                prompt.prompt_id.as_str(),
                person.as_str(),
                prompt.session_id.as_str(),
                prompt.text,
                SqlTime(prompt.sent_at),
                prompt.state.name(),
            ])?;
        Ok(())
    }

    /// Forgets the forwarded message `prompt_id`: no turn of its own will start.
    pub fn forget_agent_prompt(&mut self, prompt_id: &PromptId) -> Result<()> {
        self.conn
            .prepare_cached("DELETE FROM agent_prompts WHERE prompt_id = ?1")?
            .execute([prompt_id.as_str()])?;
        Ok(())
    }

    /// Notes that a person's message started a turn of `session`: the forwarded message
    /// `prompt_id`, or one its person typed in the app, which the hub keeps here as it keeps
    /// a forwarded one. A message is the person's when `by` is the person whose agent
    /// `session` is; the session's first, the hub's own prompt that starts the agent, and the
    /// daemon's follow-ups are none.
    pub fn agent_prompt_started(
        &mut self,
        session: &SessionId,
        typed: &AgentPrompt,
        by: Option<&str>,
        seq: u64,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        let known: bool = tx
            .prepare_cached("SELECT EXISTS (SELECT 1 FROM agent_prompts WHERE prompt_id = ?1)")?
            .query_row([typed.prompt_id.as_str()], |row| row.get(0))?;
        if known {
            tx.prepare_cached(
                "UPDATE agent_prompts SET state = 'started'
                 WHERE prompt_id = ?1 AND session_id = ?2 AND state = 'sent'",
            )?
            .execute([typed.prompt_id.as_str(), session.as_str()])?;
            return Ok(tx.commit()?);
        }
        let person: Option<String> = tx
            .prepare_cached(&format!(
                "SELECT summary ->> 'personal_agent' FROM sessions s
                 WHERE session_id = ?1 AND {CURRENT} LIMIT 1"
            ))?
            .query_row([session.as_str()], |row| row.get(0))
            .optional()?
            .flatten();
        let Some(person) = person.filter(|person| Some(person.as_str()) == by) else {
            return Ok(());
        };
        let first: bool = tx
            .prepare_cached(
                "SELECT NOT EXISTS (SELECT 1 FROM events
                     WHERE session_id = ?1 AND seq < ?2 AND event_type = 'item_added'
                         AND body ->> '$.item.body.type' = 'user_message'
                         AND body ->> '$.item.parent_call_id' IS NULL)",
            )?
            .query_row(params![session.as_str(), seq], |row| row.get(0))?;
        if !first {
            tx.prepare_cached(
                "INSERT INTO agent_prompts (prompt_id, person_id, session_id, text, sent_at, state)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'started') ON CONFLICT (prompt_id) DO NOTHING",
            )?
            .execute(params![
                typed.prompt_id.as_str(),
                person,
                session.as_str(),
                typed.text,
                SqlTime(typed.sent_at),
            ])?;
        }
        Ok(tx.commit()?)
    }

    /// Notes that the agent session `session`'s turn ended: so did those of the messages that
    /// started in it. The people whose messages those were.
    /// When the turn was `stopped`, its person stopped them, and they are let go instead.
    pub fn agent_prompts_ended(
        &mut self,
        session: &SessionId,
        stopped: bool,
    ) -> Result<Vec<PersonId>> {
        let tx = self.conn.transaction()?;
        let people = tx
            .prepare_cached(
                "SELECT DISTINCT person_id FROM agent_prompts
                 WHERE session_id = ?1 AND state = 'started' ORDER BY person_id",
            )?
            .query_map([session.as_str()], |row| {
                Ok(PersonId::new(row.get::<_, String>(0)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let ended = if stopped {
            "DELETE FROM agent_prompts WHERE session_id = ?1 AND state = 'started'"
        } else {
            "UPDATE agent_prompts SET state = 'ended' WHERE session_id = ?1 AND state = 'started'"
        };
        tx.prepare_cached(ended)?.execute([session.as_str()])?;
        tx.commit()?;
        Ok(people)
    }

    /// Notes that the turn the agent session `session` runs is set aside: its messages wait
    /// again, from `at`, for the turn that goes on with them.
    pub fn agent_prompts_aside(&mut self, session: &SessionId, at: Timestamp) -> Result<()> {
        self.conn
            .prepare_cached(
                "UPDATE agent_prompts SET state = 'sent', sent_at = ?2
                 WHERE session_id = ?1 AND state = 'started'",
            )?
            .execute(params![session.as_str(), SqlTime(at)])?;
        Ok(())
    }

    /// Notes that a turn of the agent session `session` goes on with the message `prompt`.
    pub fn agent_prompt_resumed(&mut self, session: &SessionId, prompt: &PromptId) -> Result<()> {
        self.conn
            .prepare_cached(
                "UPDATE agent_prompts SET state = 'started'
                 WHERE prompt_id = ?1 AND session_id = ?2 AND state = 'sent'",
            )?
            .execute([prompt.as_str(), session.as_str()])?;
        Ok(())
    }

    /// The messages forwarded to `person`'s agent not checked yet, oldest first.
    pub fn agent_prompts(&self, person: &PersonId) -> Result<Vec<AgentPrompt>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT prompt_id, session_id, text, sent_at, state FROM agent_prompts
                 WHERE person_id = ?1 ORDER BY sent_at, rowid",
            )?
            .query_map([person.as_str()], |row| {
                let state: String = row.get(4)?;
                Ok(AgentPrompt {
                    prompt_id: PromptId::new(row.get::<_, String>(0)?),
                    session_id: SessionId::new(row.get::<_, String>(1)?),
                    text: row.get(2)?,
                    sent_at: row.get::<_, SqlTime>(3)?.0,
                    // The table's check keeps the state one of these.
                    state: PromptState::from_name(&state).ok_or_else(|| {
                        rusqlite::Error::InvalidColumnType(4, "state".into(), Type::Text)
                    })?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Forgets the messages `prompts` of `person`'s agent, checked now.
    pub fn forget_agent_prompts(&mut self, person: &PersonId, prompts: &[PromptId]) -> Result<()> {
        let tx = self.conn.transaction()?;
        for prompt in prompts {
            tx.prepare_cached("DELETE FROM agent_prompts WHERE person_id = ?1 AND prompt_id = ?2")?
                .execute([person.as_str(), prompt.as_str()])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// What the hub told `person`'s agent about each of its tasks, by entry.
    pub fn todo_watches(&self, person: &UserId) -> Result<HashMap<LedgerEntryId, TodoWatch>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT entry_id, changed_at, notes, noted_at, woke, pr, asked FROM todo_watch
                 WHERE person_id = ?1",
            )?
            .query_map([person.as_str()], |row| {
                Ok((
                    LedgerEntryId::new(row.get::<_, String>(0)?),
                    watch_from_row(row)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// What the hub told `person`'s agent about its task `entry`, if anything.
    pub fn todo_watch(&self, person: &UserId, entry: &LedgerEntryId) -> Result<Option<TodoWatch>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT entry_id, changed_at, notes, noted_at, woke, pr, asked FROM todo_watch
                 WHERE person_id = ?1 AND entry_id = ?2",
            )?
            .query_row([person.as_str(), entry.as_str()], watch_from_row)
            .optional()?)
    }

    /// Keeps what the hub told `person`'s agent about its task `entry`.
    pub fn put_todo_watch(
        &mut self,
        person: &UserId,
        entry: &LedgerEntryId,
        watch: &TodoWatch,
    ) -> Result<()> {
        self.conn
            .prepare_cached(
                "INSERT INTO todo_watch (entry_id, person_id, changed_at, notes, noted_at, woke, pr,
                     asked)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT (entry_id) DO UPDATE SET changed_at = excluded.changed_at,
                     notes = excluded.notes, noted_at = excluded.noted_at,
                     woke = excluded.woke, pr = excluded.pr, asked = excluded.asked
                 WHERE person_id = excluded.person_id",
            )?
            .execute(params![
                entry.as_str(),
                person.as_str(),
                SqlTime(watch.changed_at),
                watch.notes,
                watch.noted_at.map(SqlTime),
                watch.woke,
                watch.pr.as_ref().map(serde_json::to_string).transpose()?,
                watch.asked.as_ref().map(QuestionId::as_str),
            ])?;
        Ok(())
    }

    /// Forgets what the hub told `person`'s agent about tasks that are no longer in its
    /// ledger.
    pub fn prune_todo_watches(&mut self, person: &UserId) -> Result<()> {
        self.conn
            .prepare_cached(
                "DELETE FROM todo_watch WHERE person_id = ?1 AND NOT EXISTS
                     (SELECT 1 FROM ledger_entries e
                      WHERE e.entry_id = todo_watch.entry_id AND e.person_id = ?1)",
            )?
            .execute([person.as_str()])?;
        Ok(())
    }

    /// Every person's blocked task that waits for the person to answer `question`, asked in
    /// `session`.
    pub fn waiting_on_question(
        &self,
        session: &SessionId,
        question: &QuestionId,
    ) -> Result<Vec<(UserId, LedgerEntry)>> {
        let people: Vec<String> = self
            .conn
            .prepare_cached(
                "SELECT DISTINCT person_id FROM ledger_entries
                 WHERE status = 'blocked' AND blocked_on ->> 'kind' = 'question'
                     AND blocked_on ->> 'session_id' = ?1 AND blocked_on ->> 'question_id' = ?2",
            )?
            .query_map([session.as_str(), question.as_str()], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mut found = Vec::new();
        for person in people {
            let person = UserId::new(person);
            for entry in self.ledger(&person)? {
                let waits = matches!(entry.spec.blocked_on.as_deref(),
                    Some(herder_protocol::LedgerWait::Question { session_id, question_id })
                        if session_id == session && question_id == question);
                if waits && entry.spec.status == herder_protocol::LedgerStatus::Blocked {
                    found.push((person.clone(), entry));
                }
            }
        }
        Ok(found)
    }

    /// Notes that the hub followed `host`'s `session` for the tasks up to `seq`.
    pub fn set_todo_followed(
        &mut self,
        host: &HostId,
        session: &SessionId,
        seq: u64,
    ) -> Result<()> {
        self.conn
            .prepare_cached(
                "INSERT INTO todo_followed (host_id, session_id, seq) VALUES (?1, ?2, ?3)
                 ON CONFLICT (host_id, session_id) DO UPDATE SET seq = MAX(seq, excluded.seq)",
            )?
            .execute(params![host.as_str(), session.as_str(), seq])?;
        Ok(())
    }

    /// The agent sessions with events the hub has not followed for the tasks: each with the
    /// last it followed, 0 for one it never did.
    pub fn todo_unfollowed(&self) -> Result<Vec<(HostId, SessionId, u64)>> {
        let sessions: Vec<(String, String, u64)> = self
            .conn
            .prepare_cached(
                "SELECT s.host_id, s.session_id, COALESCE(f.seq, 0) FROM sessions s
                 LEFT JOIN todo_followed f
                     ON f.host_id = s.host_id AND f.session_id = s.session_id
                 WHERE s.summary ->> 'personal_agent' IS NOT NULL",
            )?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut unfollowed = Vec::new();
        for (host, session, seq) in sessions {
            let (host, session) = (HostId::new(host), SessionId::new(session));
            if self.held(&host, &session)? > seq {
                unfollowed.push((host, session, seq));
            }
        }
        Ok(unfollowed)
    }

    /// Whether `question`, asked in `session`, was answered.
    pub fn question_answered(&self, session: &SessionId, question: &QuestionId) -> Result<bool> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM events
                     WHERE session_id = ?1 AND event_type = 'question_answered'
                         AND body ->> '$.question_id' = ?2)",
            )?
            .query_row([session.as_str(), question.as_str()], |row| row.get(0))?)
    }

    /// `session` where it is now, whichever host has it.
    pub fn current_summary(&self, session: &SessionId) -> Result<Option<SessionSummary>> {
        let text: Option<String> = self
            .conn
            .prepare_cached(&format!(
                "SELECT summary FROM sessions s WHERE session_id = ?1 AND {CURRENT} LIMIT 1"
            ))?
            .query_row([session.as_str()], |row| row.get(0))
            .optional()?;
        Ok(text.map(|text| serde_json::from_str(&text)).transpose()?)
    }

    /// The native tasks that complete the tracker item `tracker`'s `task_id` and are not
    /// dropped, with whose they are, newest first.
    pub fn completing(
        &self,
        tracker: Tracker,
        task_id: &str,
    ) -> Result<Vec<(PersonId, LedgerEntry)>> {
        let ids: Vec<(String, String)> = self
            .conn
            .prepare_cached(
                "SELECT DISTINCT e.person_id, e.entry_id FROM ledger_entries e, json_each(e.refs) r
                 WHERE e.status != 'dropped' AND r.value ->> 'role' = 'completes'
                     AND r.value -> 'task' ->> 'tracker' = ?1
                     AND r.value -> 'task' ->> 'task_id' = ?2
                 ORDER BY e.updated_at DESC",
            )?
            .query_map([tracker.as_str(), task_id], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut found = Vec::new();
        for (person, entry) in ids {
            let user = UserId::new(person.as_str());
            if let Some(entry) = self.ledger_entry(&user, &LedgerEntryId::new(entry))? {
                found.push((PersonId::new(person), entry));
            }
        }
        Ok(found)
    }

    /// The pull request at `url` as the sessions that track it last saw it: merged when any
    /// saw it merged, else the one seen last. None when no session tracks it.
    pub fn tracked_pr(&self, url: &str) -> Result<Option<PullRequest>> {
        let found: Vec<(String, String)> = self
            .conn
            .prepare_cached(&format!(
                "SELECT p.value, s.summary ->> 'updated_at' FROM sessions s, json_each(s.summary, '$.prs') p
                 WHERE p.value ->> 'url' = ?1 AND {CURRENT}"
            ))?
            .query_map([url], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut prs = Vec::new();
        for (pr, at) in found {
            prs.push((serde_json::from_str::<PullRequest>(&pr)?, at));
        }
        // RFC 3339 times in UTC sort as text.
        prs.sort_by(|(a, at_a), (b, at_b)| {
            (a.state == PrState::Merged, at_a).cmp(&(b.state == PrState::Merged, at_b))
        });
        Ok(prs.pop().map(|(pr, _)| pr))
    }
}

fn watch_from_row(row: &Row<'_>) -> rusqlite::Result<TodoWatch> {
    let pr: Option<String> = row.get(5)?;
    Ok(TodoWatch {
        changed_at: row.get::<_, SqlTime>(1)?.0,
        notes: row.get(2)?,
        noted_at: row.get::<_, Option<SqlTime>>(3)?.map(|at| at.0),
        woke: row.get(4)?,
        pr: pr
            .map(|pr| serde_json::from_str(&pr))
            .transpose()
            .map_err(|e| rusqlite::Error::FromSqlConversionFailure(5, Type::Text, Box::new(e)))?,
        asked: row.get::<_, Option<String>>(6)?.map(QuestionId::new),
    })
}
