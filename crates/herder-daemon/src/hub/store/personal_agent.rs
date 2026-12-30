//! The personal agents' state in the hub's database (`docs/specs/personal-agent.md`): the
//! hub's default name and agent prompt, and per person their agent's name, ledger and memory.
//!
//! Every per-person read and write takes the person and touches only their rows: an entry or
//! fact id of another person's is as unknown as one that never existed. What a change may
//! hold is checked before it gets here ([`crate::hub::personal_agent`]).

use herder_protocol::{
    AreaId, DEFAULT_AGENT_NAME, FactId, LedgerEntry, LedgerEntryId, LedgerEntrySpec, LedgerKind,
    LedgerStatus, LedgerWriteBack, LedgerWriteBackState, PersonalFact, SessionId, TaskRef,
    Timestamp, UserId,
};
use herder_store::SqlTime;
use rusqlite::types::Type;
use rusqlite::{OptionalExtension, Row, params};

use super::trackers::tracker_from_row;
use super::{HubStore, Result};

/// An entry's columns, in the order [`entry_from_row`] reads them.
const ENTRY: &str = "SELECT entry_id, goal, sessions, status, decisions, prs, open_questions,
       from_prompts, refs, evidence, blocked_on, kind, answer, created_at, updated_at, stalled,
       answered_at, seen_at, checking, criteria, area_id, checked_by, check_failures
     FROM ledger_entries";

impl HubStore {
    /// The hub's default agent name and agent prompt: [`DEFAULT_AGENT_NAME`] and none until
    /// an owner sets them.
    pub fn agent_defaults(&self) -> Result<(String, String)> {
        Ok(self
            .conn
            .prepare_cached("SELECT default_name, prompt FROM personal_agent_defaults")?
            .query_row([], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?
            .unwrap_or_else(|| (DEFAULT_AGENT_NAME.to_owned(), String::new())))
    }

    /// Replaces the hub's default agent name and agent prompt.
    pub fn set_agent_defaults(&mut self, default_name: &str, prompt: &str) -> Result<()> {
        self.conn
            .prepare_cached(
                "INSERT INTO personal_agent_defaults (id, default_name, prompt) VALUES (1, ?1, ?2)
                 ON CONFLICT (id) DO UPDATE SET default_name = excluded.default_name,
                     prompt = excluded.prompt",
            )?
            .execute([default_name, prompt])?;
        Ok(())
    }

    /// Whether the hub's Personal agent integration is on; off until an owner turns it on.
    pub fn personal_agent_enabled(&self) -> Result<bool> {
        Ok(self
            .conn
            .prepare_cached("SELECT 1 FROM personal_agent_integration")?
            .exists([])?)
    }

    /// Turns the hub's Personal agent integration on or off.
    pub fn set_personal_agent_enabled(&mut self, enabled: bool) -> Result<()> {
        let sql = if enabled {
            "INSERT OR IGNORE INTO personal_agent_integration (id) VALUES (1)"
        } else {
            "DELETE FROM personal_agent_integration"
        };
        self.conn.prepare_cached(sql)?.execute([])?;
        Ok(())
    }

    /// The name `person` gave their agent; `None` while it has the hub's default.
    pub fn agent_name(&self, person: &UserId) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT name FROM personal_agent_names WHERE person_id = ?1")?
            .query_row([person.as_str()], |row| row.get(0))
            .optional()?)
    }

    /// Names `person`'s agent, or with `None` gives it the hub's default again.
    pub fn set_agent_name(&mut self, person: &UserId, name: Option<&str>) -> Result<()> {
        match name {
            Some(name) => self
                .conn
                .prepare_cached(
                    "INSERT INTO personal_agent_names (person_id, name) VALUES (?1, ?2)
                     ON CONFLICT (person_id) DO UPDATE SET name = excluded.name",
                )?
                .execute([person.as_str(), name])?,
            None => self
                .conn
                .prepare_cached("DELETE FROM personal_agent_names WHERE person_id = ?1")?
                .execute([person.as_str()])?,
        };
        Ok(())
    }

    /// `person`'s ledger, most recently changed first.
    pub fn ledger(&self, person: &UserId) -> Result<Vec<LedgerEntry>> {
        self.conn
            .prepare_cached(&format!(
                "{ENTRY} WHERE person_id = ?1
                 ORDER BY unixepoch(updated_at, 'subsec') DESC, rowid DESC"
            ))?
            .query_map([person.as_str()], entry_from_row)?
            .map(|entry| self.with_write_backs(entry?))
            .collect()
    }

    /// The text of each entry of `person`'s ledger, as [`LedgerEntrySpec::text_len`] counts
    /// it, without reading their write-backs.
    pub fn ledger_text_lens(&self, person: &UserId) -> Result<Vec<(LedgerEntryId, usize)>> {
        self.conn
            .prepare_cached(&format!("{ENTRY} WHERE person_id = ?1"))?
            .query_map([person.as_str()], |row| {
                entry_from_row(row).map(|entry| (entry.entry_id, entry.spec.text_len()))
            })?
            .collect::<rusqlite::Result<_>>()
            .map_err(Into::into)
    }

    /// An entry of `person`'s ledger; `None` for one not theirs.
    pub fn ledger_entry(&self, person: &UserId, id: &LedgerEntryId) -> Result<Option<LedgerEntry>> {
        self.conn
            .prepare_cached(&format!("{ENTRY} WHERE entry_id = ?1 AND person_id = ?2"))?
            .query_row([id.as_str(), person.as_str()], entry_from_row)
            .optional()?
            .map(|entry| self.with_write_backs(entry))
            .transpose()
    }

    /// `entry` with its write-backs, begun or ended.
    fn with_write_backs(&self, mut entry: LedgerEntry) -> Result<LedgerEntry> {
        entry.write_backs = self
            .conn
            .prepare_cached(
                "SELECT tracker, task_id, url, made_at, failure FROM ledger_write_backs
                 WHERE entry_id = ?1 ORDER BY rowid",
            )?
            .query_map([entry.entry_id.as_str()], |row| {
                let task = TaskRef {
                    tracker: tracker_from_row(row, 0)?,
                    task_id: row.get(1)?,
                    url: row.get(2)?,
                };
                let made_at: Option<SqlTime> = row.get(3)?;
                let failure: Option<String> = row.get(4)?;
                let state = match (made_at, failure) {
                    (Some(at), _) => LedgerWriteBackState::Made { at: at.0 },
                    (None, Some(reason)) => LedgerWriteBackState::Failed { reason },
                    (None, None) => LedgerWriteBackState::Pending,
                };
                Ok(LedgerWriteBack { task, state })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(entry)
    }

    /// Records that the hub sets out to finish `task` for `person`'s entry `id`, before it
    /// calls the tracker: true the first time, false when it did so before, even if that
    /// never ended, or the entry is not theirs. A write-back runs only on true, so at most
    /// once.
    pub fn begin_write_back(
        &mut self,
        person: &UserId,
        id: &LedgerEntryId,
        task: &TaskRef,
        at: Timestamp,
    ) -> Result<bool> {
        let begun = self
            .conn
            .prepare_cached(
                "INSERT INTO ledger_write_backs (entry_id, tracker, task_id, url, started_at)
                 SELECT entry_id, ?3, ?4, ?5, ?6 FROM ledger_entries
                 WHERE entry_id = ?1 AND person_id = ?2
                 ON CONFLICT DO NOTHING",
            )?
            .execute(params![
                id.as_str(),
                person.as_str(),
                task.tracker.as_str(),
                task.task_id,
                task.url,
                SqlTime(at),
            ])?;
        Ok(begun == 1)
    }

    /// Records how the write-back of `task` begun for `person`'s entry `id` went: made or
    /// failed, with the first [`MAX_FAILURE_BYTES`] of the reason. False when none was begun, or it already ended; `Pending` changes nothing.
    pub fn end_write_back(
        &mut self,
        person: &UserId,
        id: &LedgerEntryId,
        task: &TaskRef,
        state: &LedgerWriteBackState,
    ) -> Result<bool> {
        let (made_at, failure) = match state {
            LedgerWriteBackState::Made { at } => (Some(SqlTime(*at)), None),
            LedgerWriteBackState::Failed { reason } => (None, Some(cut(reason, MAX_FAILURE_BYTES))),
            LedgerWriteBackState::Pending => return Ok(false),
        };
        let ended = self
            .conn
            .prepare_cached(
                "UPDATE ledger_write_backs SET made_at = ?5, failure = ?6
                 WHERE entry_id = ?1 AND tracker = ?3 AND task_id = ?4
                     AND made_at IS NULL AND failure IS NULL
                     AND EXISTS (SELECT 1 FROM ledger_entries
                         WHERE entry_id = ?1 AND person_id = ?2)",
            )?
            .execute(params![
                id.as_str(),
                person.as_str(),
                task.tracker.as_str(),
                task.task_id,
                made_at,
                failure,
            ])?;
        Ok(ended == 1)
    }

    /// Notes that the agent answered `person`'s entry `id` at `at`; false for one not theirs.
    pub fn set_ledger_answered(
        &mut self,
        person: &UserId,
        id: &LedgerEntryId,
        at: Timestamp,
    ) -> Result<bool> {
        self.set_ledger_time("answered_at", person, id, at)
    }

    /// Notes that `person` saw their entry `id` at `at`; false for one not theirs.
    pub fn set_ledger_seen(
        &mut self,
        person: &UserId,
        id: &LedgerEntryId,
        at: Timestamp,
    ) -> Result<bool> {
        self.set_ledger_time("seen_at", person, id, at)
    }

    fn set_ledger_time(
        &mut self,
        column: &str,
        person: &UserId,
        id: &LedgerEntryId,
        at: Timestamp,
    ) -> Result<bool> {
        let set = self
            .conn
            .prepare_cached(&format!(
                "UPDATE ledger_entries SET {column} = ?3 WHERE entry_id = ?1 AND person_id = ?2"
            ))?
            .execute(params![id.as_str(), person.as_str(), SqlTime(at)])?;
        Ok(set == 1)
    }

    /// Marks `person`'s entry `id` stalled or not; false for one not theirs.
    pub fn set_ledger_stalled(
        &mut self,
        person: &UserId,
        id: &LedgerEntryId,
        stalled: bool,
    ) -> Result<bool> {
        let set = self
            .conn
            .prepare_cached(
                "UPDATE ledger_entries SET stalled = ?3 WHERE entry_id = ?1 AND person_id = ?2",
            )?
            .execute(params![id.as_str(), person.as_str(), stalled])?;
        Ok(set == 1)
    }

    /// How many entries `person`'s ledger holds.
    pub fn ledger_len(&self, person: &UserId) -> Result<usize> {
        Ok(self
            .conn
            .prepare_cached("SELECT COUNT(*) FROM ledger_entries WHERE person_id = ?1")?
            .query_row([person.as_str()], |row| row.get(0))?)
    }

    /// Keeps `entry` in `person`'s ledger, replacing theirs of its id; false, keeping nothing,
    /// when its id is another person's entry. What the hub writes, whether it is stalled,
    /// when it was answered and seen, and its write-backs, is kept apart and left as it is:
    /// [`Self::set_ledger_stalled`], [`Self::set_ledger_answered`],
    /// [`Self::set_ledger_seen`], [`Self::begin_write_back`].
    pub fn put_ledger_entry(&mut self, person: &UserId, entry: &LedgerEntry) -> Result<bool> {
        let spec = &entry.spec;
        let kept = self
            .conn
            .prepare_cached(
                "INSERT INTO ledger_entries (entry_id, person_id, goal, sessions, status,
                    decisions, prs, open_questions, from_prompts, refs, evidence, blocked_on,
                    kind, answer, created_at, updated_at, stalled, checking, criteria, area_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, 0,
                     ?17, ?18, ?19)
                 ON CONFLICT (entry_id) DO UPDATE SET goal = excluded.goal,
                     checking = excluded.checking, criteria = excluded.criteria,
                     area_id = excluded.area_id,
                     sessions = excluded.sessions, status = excluded.status,
                     decisions = excluded.decisions, prs = excluded.prs,
                     open_questions = excluded.open_questions,
                     from_prompts = excluded.from_prompts, refs = excluded.refs,
                     evidence = excluded.evidence, blocked_on = excluded.blocked_on,
                     kind = excluded.kind, answer = excluded.answer,
                     created_at = excluded.created_at, updated_at = excluded.updated_at
                 WHERE person_id = excluded.person_id",
            )?
            .execute(params![
                entry.entry_id.as_str(),
                person.as_str(),
                spec.goal,
                serde_json::to_string(&spec.sessions)?,
                status_name(spec.status),
                serde_json::to_string(&spec.decisions)?,
                serde_json::to_string(&spec.prs)?,
                serde_json::to_string(&spec.open_questions)?,
                serde_json::to_string(&spec.from)?,
                serde_json::to_string(&spec.refs)?,
                serde_json::to_string(&spec.evidence)?,
                spec.blocked_on
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
                kind_name(spec.kind),
                spec.answer
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
                SqlTime(entry.created_at),
                SqlTime(entry.updated_at),
                spec.status == LedgerStatus::Checking,
                serde_json::to_string(&spec.criteria)?,
                spec.area.as_ref().map(AreaId::as_str),
            ])?;
        Ok(kept == 1)
    }

    /// Records the checker session whose results `person`'s entry `id` holds, and how many
    /// of its checks failed; false for one not theirs.
    pub fn set_ledger_check(
        &mut self,
        person: &UserId,
        id: &LedgerEntryId,
        checked_by: Option<&SessionId>,
        failures: u32,
    ) -> Result<bool> {
        let set = self
            .conn
            .prepare_cached(
                "UPDATE ledger_entries SET checked_by = ?3, check_failures = ?4
                 WHERE entry_id = ?1 AND person_id = ?2",
            )?
            .execute(params![
                id.as_str(),
                person.as_str(),
                checked_by.map(SessionId::as_str),
                failures,
            ])?;
        Ok(set == 1)
    }

    /// Moves every task in area `from`, anyone's, to `to`, or to no area; how many moved.
    pub fn move_area_tasks(&mut self, from: &AreaId, to: Option<&AreaId>) -> Result<usize> {
        Ok(self
            .conn
            .prepare_cached("UPDATE ledger_entries SET area_id = ?2 WHERE area_id = ?1")?
            .execute(params![from.as_str(), to.map(AreaId::as_str)])?)
    }

    /// The live tasks (open, active, checking or blocked) whose sessions include `session` or
    /// `parent`, each with its person: those naming `session` itself first, then the latest
    /// changed. A checking task's row is `active`, with `checking` set.
    pub fn live_tasks_of(
        &self,
        session: &SessionId,
        parent: Option<&SessionId>,
    ) -> Result<Vec<(UserId, LedgerEntryId)>> {
        let parent = parent.unwrap_or(session);
        Ok(self
            .conn
            .prepare_cached(
                "SELECT person_id, entry_id FROM ledger_entries
                 WHERE status IN ('open', 'active', 'blocked')
                     AND EXISTS (SELECT 1 FROM json_each(sessions)
                         WHERE value ->> 'session_id' IN (?1, ?2))
                 ORDER BY NOT EXISTS (SELECT 1 FROM json_each(sessions)
                         WHERE value ->> 'session_id' = ?1),
                     unixepoch(updated_at, 'subsec') DESC, rowid DESC",
            )?
            .query_map([session.as_str(), parent.as_str()], |row| {
                Ok((
                    UserId::new(row.get::<_, String>(0)?),
                    LedgerEntryId::new(row.get::<_, String>(1)?),
                ))
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// The people whose ledger has `session` among an active or blocked entry's sessions: whose agents
    /// watch it.
    pub fn ledger_watchers(&self, session: &SessionId) -> Result<Vec<UserId>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT DISTINCT person_id FROM ledger_entries
                 WHERE status IN ('open', 'active', 'blocked')
                     AND EXISTS (SELECT 1 FROM json_each(sessions)
                         WHERE value ->> 'session_id' = ?1)
                 ORDER BY person_id",
            )?
            .query_map([session.as_str()], |row| {
                Ok(UserId::new(row.get::<_, String>(0)?))
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Drops an entry of `person`'s ledger; false for one not theirs.
    pub fn delete_ledger_entry(&mut self, person: &UserId, id: &LedgerEntryId) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let deleted = tx
            .prepare_cached("DELETE FROM ledger_entries WHERE entry_id = ?1 AND person_id = ?2")?
            .execute([id.as_str(), person.as_str()])?;
        if deleted == 1 {
            tx.prepare_cached("DELETE FROM ledger_write_backs WHERE entry_id = ?1")?
                .execute([id.as_str()])?;
        }
        tx.commit()?;
        Ok(deleted == 1)
    }

    /// What `person`'s agent remembers about them, oldest first; an edited fact keeps its
    /// place.
    pub fn personal_facts(&self, person: &UserId) -> Result<Vec<PersonalFact>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT fact_id, text, learned_at FROM personal_facts WHERE person_id = ?1
                 ORDER BY rowid",
            )?
            .query_map([person.as_str()], |row| {
                Ok(PersonalFact {
                    id: FactId::new(row.get::<_, String>(0)?),
                    text: row.get(1)?,
                    learned_at: row.get::<_, SqlTime>(2)?.0,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Keeps `fact` in `person`'s memory, replacing theirs of its id in its place; false,
    /// keeping nothing, when its id is another person's fact.
    pub fn put_personal_fact(&mut self, person: &UserId, fact: &PersonalFact) -> Result<bool> {
        let kept = self
            .conn
            .prepare_cached(
                "INSERT INTO personal_facts (fact_id, person_id, text, learned_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (fact_id) DO UPDATE SET text = excluded.text,
                     learned_at = excluded.learned_at
                 WHERE person_id = excluded.person_id",
            )?
            .execute(params![
                fact.id.as_str(),
                person.as_str(),
                fact.text,
                SqlTime(fact.learned_at),
            ])?;
        Ok(kept == 1)
    }

    /// Drops a fact from `person`'s memory; false for one not theirs.
    pub fn delete_personal_fact(&mut self, person: &UserId, id: &FactId) -> Result<bool> {
        let deleted = self
            .conn
            .prepare_cached("DELETE FROM personal_facts WHERE fact_id = ?1 AND person_id = ?2")?
            .execute([id.as_str(), person.as_str()])?;
        Ok(deleted == 1)
    }
}

/// The status column's name for `status`: a checking task is `active`, with its `checking`
/// column set.
fn status_name(status: LedgerStatus) -> &'static str {
    match status {
        LedgerStatus::Open => "open",
        LedgerStatus::Active | LedgerStatus::Checking => "active",
        LedgerStatus::Blocked => "blocked",
        LedgerStatus::Done => "done",
        LedgerStatus::Dropped => "dropped",
    }
}

fn status_from_name(name: &str) -> Option<LedgerStatus> {
    Some(match name {
        "open" => LedgerStatus::Open,
        "active" => LedgerStatus::Active,
        "blocked" => LedgerStatus::Blocked,
        "done" => LedgerStatus::Done,
        "dropped" => LedgerStatus::Dropped,
        _ => return None,
    })
}

fn kind_name(kind: LedgerKind) -> &'static str {
    match kind {
        LedgerKind::Work => "work",
        LedgerKind::Question => "question",
    }
}

/// The kind named `name`; the table's check keeps it one of these.
fn kind_from_name(name: &str) -> LedgerKind {
    match name {
        "question" => LedgerKind::Question,
        _ => LedgerKind::Work,
    }
}

/// The JSON in column `index`: a list, or what an entry waits for, which is `NULL` for none.
fn json<T: serde::de::DeserializeOwned>(row: &Row<'_>, index: usize) -> rusqlite::Result<T> {
    let text: Option<String> = row.get(index)?;
    serde_json::from_str(text.as_deref().unwrap_or("null"))
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(index, Type::Text, Box::new(e)))
}

fn entry_from_row(row: &Row<'_>) -> rusqlite::Result<LedgerEntry> {
    let status: String = row.get(3)?;
    // The table's check keeps the status one of these.
    let status = match status_from_name(&status)
        .ok_or_else(|| rusqlite::Error::InvalidColumnType(3, "status".into(), Type::Text))?
    {
        LedgerStatus::Active if row.get::<_, bool>(18)? => LedgerStatus::Checking,
        status => status,
    };
    Ok(LedgerEntry {
        entry_id: LedgerEntryId::new(row.get::<_, String>(0)?),
        spec: LedgerEntrySpec {
            goal: row.get(1)?,
            sessions: json(row, 2)?,
            status,
            decisions: json(row, 4)?,
            prs: json(row, 5)?,
            open_questions: json(row, 6)?,
            from: json(row, 7)?,
            refs: json(row, 8)?,
            evidence: json(row, 9)?,
            blocked_on: json::<Option<_>>(row, 10)?,
            kind: kind_from_name(&row.get::<_, String>(11)?),
            answer: json::<Option<_>>(row, 12)?,
            criteria: json(row, 19)?,
            area: row.get::<_, Option<String>>(20)?.map(AreaId::new),
            tasks: true,
            checks: true,
        },
        created_at: row.get::<_, SqlTime>(13)?.0,
        updated_at: row.get::<_, SqlTime>(14)?.0,
        stalled: row.get(15)?,
        write_backs: Vec::new(),
        answered_at: row.get::<_, Option<SqlTime>>(16)?.map(|at| at.0),
        seen_at: row.get::<_, Option<SqlTime>>(17)?.map(|at| at.0),
        checked_by: row.get::<_, Option<String>>(21)?.map(SessionId::new),
        check_failures: row.get(22)?,
    })
}

/// Most bytes of a write-back's failure reason the hub keeps: a tracker's error can be a
/// whole page.
const MAX_FAILURE_BYTES: usize = 500;

/// The longest start of `text` within `max` bytes, cut between characters.
fn cut(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_write_back_keeps_only_the_start_of_a_long_failure() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = HubStore::open(dir.path().join("hub.db")).unwrap();
        let entry = entry("01J9ADA", "2027-01-15T09:00:00Z");
        let id = &entry.entry_id;
        assert!(store.put_ledger_entry(&ada(), &entry).unwrap());
        let started = at("2027-01-15T10:00:00Z");
        assert!(
            store
                .begin_write_back(&ada(), id, &jira(), started)
                .unwrap()
        );
        // A tracker's error page, in two-byte characters: 500 bytes would split one.
        let page = format!("x{}", "é".repeat(1000));
        let failed = LedgerWriteBackState::Failed {
            reason: page.clone(),
        };
        assert!(store.end_write_back(&ada(), id, &jira(), &failed).unwrap());
        let kept = &store.ledger(&ada()).unwrap()[0].write_backs[0].state;
        let LedgerWriteBackState::Failed { reason } = kept else {
            panic!("not failed: {kept:?}");
        };
        assert_eq!(reason.len(), 499);
        assert!(page.starts_with(reason.as_str()));
    }

    use herder_protocol::{
        HostId, LedgerAnswer, LedgerEvidence, LedgerRef, LedgerRefRole, LedgerRefTarget,
        LedgerSession, LedgerTurn, LedgerWait, PromptId, Tracker, TurnId,
    };
    use rusqlite::Connection;

    use super::*;
    use crate::hub::store::MIGRATIONS;

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    fn ada() -> UserId {
        UserId::new("4f1c2b0e-0000-4000-8000-00000000000a")
    }

    fn bob() -> UserId {
        UserId::new("4f1c2b0e-0000-4000-8000-00000000000b")
    }

    fn jira() -> TaskRef {
        TaskRef {
            tracker: Tracker::Jira,
            task_id: "HER-12".into(),
            url: "https://example.atlassian.net/browse/HER-12".into(),
        }
    }

    fn entry(id: &str, updated_at: &str) -> LedgerEntry {
        LedgerEntry {
            entry_id: LedgerEntryId::new(id),
            spec: LedgerEntrySpec {
                goal: "Fix the padding on the session list".into(),
                sessions: vec![
                    LedgerSession {
                        session_id: SessionId::new("01J9SESSION"),
                        host_id: HostId::new("01J9MAC"),
                    },
                    LedgerSession {
                        session_id: SessionId::new("01J9REVIEW"),
                        host_id: HostId::new("01J9LINUX"),
                    },
                ],
                status: LedgerStatus::Blocked,
                decisions: vec!["Use the system inset".into()],
                prs: vec!["https://github.com/herder-sh/herder/pull/1300".into()],
                open_questions: vec!["Should the iPad match?".into()],
                from: vec![PromptId::new("01J9PROMPT")],
                refs: vec![LedgerRef {
                    target: LedgerRefTarget::Task(jira()),
                    role: LedgerRefRole::Completes,
                    title: Some("Session list padding".into()),
                }],
                evidence: vec![LedgerEvidence::Pr {
                    url: "https://github.com/herder-sh/herder/pull/1300".into(),
                }],
                blocked_on: Some(Box::new(LedgerWait::Session {
                    session_id: SessionId::new("01J9REVIEW"),
                    host_id: HostId::new("01J9LINUX"),
                })),
                kind: herder_protocol::LedgerKind::Work,
                answer: None,
                tasks: true,
                checks: true,
                criteria: Vec::new(),
                area: None,
            },
            created_at: at("2027-01-15T08:00:00Z"),
            updated_at: at(updated_at),
            stalled: false,
            write_backs: Vec::new(),
            answered_at: None,
            seen_at: None,
            checked_by: None,
            check_failures: 0,
        }
    }

    fn fact(id: &str, text: &str) -> PersonalFact {
        PersonalFact {
            id: FactId::new(id),
            text: text.into(),
            learned_at: at("2027-01-15T08:00:00Z"),
        }
    }

    #[test]
    fn the_state_survives_a_reopen_and_defaults_until_set() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hub.db");
        let mut store = HubStore::open(&path).unwrap();
        assert_eq!(
            store.agent_defaults().unwrap(),
            (DEFAULT_AGENT_NAME.to_owned(), String::new())
        );
        assert_eq!(store.agent_name(&ada()).unwrap(), None);
        assert!(!store.personal_agent_enabled().unwrap());

        store
            .set_agent_defaults("Rex", "Answer in British English.")
            .unwrap();
        store.set_personal_agent_enabled(true).unwrap();
        store.set_personal_agent_enabled(true).unwrap();
        store.set_agent_name(&ada(), Some("Pip")).unwrap();
        let mut bare = entry("01J9BARE", "2027-01-15T10:00:00.5Z");
        bare.spec = LedgerEntrySpec {
            goal: "Why did the nightly run fail?".into(),
            sessions: Vec::new(),
            status: LedgerStatus::Open,
            decisions: Vec::new(),
            prs: Vec::new(),
            open_questions: Vec::new(),
            from: Vec::new(),
            refs: Vec::new(),
            evidence: vec![LedgerEvidence::Answer {
                text: "A flaky test".into(),
            }],
            blocked_on: None,
            kind: LedgerKind::Question,
            answer: Some(Box::new(LedgerAnswer {
                text: "A flaky test in the store suite.".into(),
                links: vec!["https://ci.example.com/run/42".into()],
                turn: Some(LedgerTurn {
                    session_id: SessionId::new("01J9AGENT"),
                    turn_id: TurnId::new("01J9TURN"),
                }),
            })),
            tasks: true,
            checks: true,
            criteria: Vec::new(),
            area: None,
        };
        assert!(store.put_ledger_entry(&ada(), &bare).unwrap());
        let padding = entry("01J9PADDING", "2027-01-15T09:00:00Z");
        assert!(store.put_ledger_entry(&ada(), &padding).unwrap());
        assert!(
            store
                .put_personal_fact(&ada(), &fact("01J9F1", "Squash merges"))
                .unwrap()
        );
        assert!(
            store
                .put_personal_fact(&ada(), &fact("01J9F2", "Vilnius"))
                .unwrap()
        );
        drop(store);

        let mut store = HubStore::open(&path).unwrap();
        assert_eq!(
            store.agent_defaults().unwrap(),
            ("Rex".to_owned(), "Answer in British English.".to_owned())
        );
        assert_eq!(store.agent_name(&ada()).unwrap().as_deref(), Some("Pip"));
        assert!(store.personal_agent_enabled().unwrap());
        store.set_personal_agent_enabled(false).unwrap();
        assert!(!store.personal_agent_enabled().unwrap());
        assert_eq!(
            store.ledger(&ada()).unwrap(),
            vec![bare.clone(), padding.clone()],
            "most recently changed first"
        );
        assert_eq!(store.ledger_len(&ada()).unwrap(), 2);

        let mut done = padding.clone();
        done.spec.status = LedgerStatus::Done;
        done.updated_at = at("2027-01-15T11:00:00Z");
        assert!(store.put_ledger_entry(&ada(), &done).unwrap());
        assert_eq!(store.ledger(&ada()).unwrap(), vec![done.clone(), bare]);

        let edited = fact("01J9F1", "Squash merges, one PR per issue");
        assert!(store.put_personal_fact(&ada(), &edited).unwrap());
        assert_eq!(
            store.personal_facts(&ada()).unwrap(),
            vec![edited, fact("01J9F2", "Vilnius")],
            "an edited fact keeps its place"
        );

        store.set_agent_name(&ada(), None).unwrap();
        assert_eq!(store.agent_name(&ada()).unwrap(), None);
        assert!(store.delete_ledger_entry(&ada(), &done.entry_id).unwrap());
        assert!(
            store
                .delete_personal_fact(&ada(), &FactId::new("01J9F2"))
                .unwrap()
        );
        assert_eq!(store.ledger_len(&ada()).unwrap(), 1);
        assert_eq!(store.personal_facts(&ada()).unwrap().len(), 1);
    }

    #[test]
    fn one_person_never_reads_or_changes_anothers_ledger_or_memory() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = HubStore::open(dir.path().join("hub.db")).unwrap();
        let theirs = entry("01J9ADA", "2027-01-15T09:00:00Z");
        assert!(store.put_ledger_entry(&ada(), &theirs).unwrap());
        assert!(
            store
                .put_personal_fact(&ada(), &fact("01J9FADA", "Squash merges"))
                .unwrap()
        );
        store.set_agent_name(&ada(), Some("Pip")).unwrap();

        assert!(store.ledger(&bob()).unwrap().is_empty());
        assert_eq!(store.ledger_len(&bob()).unwrap(), 0);
        assert_eq!(store.ledger_entry(&bob(), &theirs.entry_id).unwrap(), None);
        assert!(store.personal_facts(&bob()).unwrap().is_empty());
        assert_eq!(store.agent_name(&bob()).unwrap(), None);

        let mut taken = theirs.clone();
        taken.spec.goal = "Taken over".into();
        assert!(
            !store.put_ledger_entry(&bob(), &taken).unwrap(),
            "an entry id of another person's is not replaced"
        );
        assert!(!store.delete_ledger_entry(&bob(), &theirs.entry_id).unwrap());
        assert!(
            !store
                .put_personal_fact(&bob(), &fact("01J9FADA", "Rebase merges"))
                .unwrap()
        );
        assert!(
            !store
                .delete_personal_fact(&bob(), &FactId::new("01J9FADA"))
                .unwrap()
        );
        store.set_agent_name(&bob(), None).unwrap();

        assert_eq!(store.ledger(&ada()).unwrap(), vec![theirs.clone()]);
        assert_eq!(
            store.ledger_entry(&ada(), &theirs.entry_id).unwrap(),
            Some(theirs)
        );
        assert_eq!(
            store.personal_facts(&ada()).unwrap(),
            vec![fact("01J9FADA", "Squash merges")]
        );
        assert_eq!(store.agent_name(&ada()).unwrap().as_deref(), Some("Pip"));
    }

    #[test]
    fn a_hub_from_before_personal_agents_migrates_with_its_jobs_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hub.db");
        let conn = Connection::open(&path).unwrap();
        let before = MIGRATIONS
            .iter()
            .position(|sql| sql.contains("CREATE TABLE personal_agent_defaults"))
            .unwrap();
        for sql in &MIGRATIONS[..before] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", before as u32)
            .unwrap();
        conn.execute_batch(
            "INSERT INTO scheduled_jobs (id, enabled_at) VALUES (1, '2027-01-15T08:00:00Z');",
        )
        .unwrap();
        drop(conn);

        let mut store = HubStore::open(&path).unwrap();
        assert!(store.scheduled_jobs().unwrap().is_some());
        assert!(!store.personal_agent_enabled().unwrap());
        assert_eq!(store.agent_defaults().unwrap().0, DEFAULT_AGENT_NAME);
        assert!(store.ledger(&ada()).unwrap().is_empty());
        assert!(
            store
                .put_ledger_entry(&ada(), &entry("01J9ADA", "2027-01-15T09:00:00Z"))
                .unwrap()
        );
    }

    #[test]
    fn a_ledger_from_before_checking_migrates_and_keeps_checking_apart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hub.db");
        let conn = Connection::open(&path).unwrap();
        let before = MIGRATIONS
            .iter()
            .position(|sql| sql.contains("CREATE TABLE project_areas"))
            .unwrap();
        for sql in &MIGRATIONS[..before] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", before as u32)
            .unwrap();
        drop(conn);
        {
            let mut store = HubStore::open(&path).unwrap();
            assert!(
                store
                    .put_ledger_entry(&ada(), &entry("01J9OLD", "2027-01-15T09:00:00Z"))
                    .unwrap()
            );
        }
        let mut store = HubStore::open(&path).unwrap();
        let old = store.ledger(&ada()).unwrap().remove(0);
        assert!(old.spec.criteria.is_empty());
        assert_eq!(
            (old.spec.area, old.checked_by, old.check_failures),
            (None, None, 0)
        );
        // A checking task keeps status `active` in its row, with `checking` set.
        let mut checking = entry("01J9CHECK", "2027-01-15T10:00:00Z");
        checking.spec.status = LedgerStatus::Checking;
        checking.spec.area = Some(AreaId::new("01J9AREA"));
        checking.spec.criteria = vec![herder_protocol::LedgerCriterion {
            text: "Words keep their spaces".into(),
            state: herder_protocol::LedgerCriterionState::Failed,
            evidence: Some("one run of five".into()),
        }];
        assert!(store.put_ledger_entry(&ada(), &checking).unwrap());
        assert!(
            store
                .set_ledger_check(
                    &ada(),
                    &checking.entry_id,
                    Some(&SessionId::new("checker")),
                    2
                )
                .unwrap()
        );
        let read = store
            .ledger_entry(&ada(), &checking.entry_id)
            .unwrap()
            .unwrap();
        assert_eq!(read.spec, checking.spec);
        assert_eq!(read.checked_by, Some(SessionId::new("checker")));
        assert_eq!(read.check_failures, 2);
        let status: String = store
            .conn
            .query_row(
                "SELECT status FROM ledger_entries WHERE entry_id = '01J9CHECK'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(status, "active");
        assert_eq!(
            store.ledger_watchers(&SessionId::new("none")).unwrap(),
            Vec::<UserId>::new()
        );
    }

    #[test]
    fn ledger_entries_from_before_to_dos_keep_their_session_first() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hub.db");
        let conn = Connection::open(&path).unwrap();
        let before = MIGRATIONS
            .iter()
            .position(|sql| sql.contains("ledger_entries_new"))
            .unwrap();
        for sql in &MIGRATIONS[..before] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", before as u32)
            .unwrap();
        conn.execute_batch(
            "INSERT INTO ledger_entries VALUES ('01J9OLD', '4f1c2b0e-0000-4000-8000-00000000000a',
                 'Fix the padding', '01J9SESSION', '01J9MAC', 'blocked', '[\"Use the inset\"]',
                 '[]', '[\"Should the iPad match?\"]', '2027-01-15T08:00:00Z',
                 '2027-01-15T09:00:00Z');
             INSERT INTO ledger_entries VALUES ('01J9BARE', '4f1c2b0e-0000-4000-8000-00000000000a',
                 'Find out why', NULL, NULL, 'done', '[]', '[]', '[]', '2027-01-15T08:00:00Z',
                 '2027-01-15T09:00:00Z');",
        )
        .unwrap();
        drop(conn);

        let store = HubStore::open(&path).unwrap();
        let ledger = store.ledger(&ada()).unwrap();
        let session = LedgerSession {
            session_id: SessionId::new("01J9SESSION"),
            host_id: HostId::new("01J9MAC"),
        };
        assert_eq!(
            ledger,
            vec![
                LedgerEntry {
                    entry_id: LedgerEntryId::new("01J9BARE"),
                    spec: LedgerEntrySpec {
                        goal: "Find out why".into(),
                        sessions: Vec::new(),
                        status: LedgerStatus::Done,
                        decisions: Vec::new(),
                        prs: Vec::new(),
                        open_questions: Vec::new(),
                        from: Vec::new(),
                        refs: Vec::new(),
                        evidence: Vec::new(),
                        blocked_on: None,
                        kind: herder_protocol::LedgerKind::Work,
                        answer: None,
                        tasks: true,
                        checks: true,
                        criteria: Vec::new(),
                        area: None,
                    },
                    created_at: at("2027-01-15T08:00:00Z"),
                    updated_at: at("2027-01-15T09:00:00Z"),
                    stalled: false,
                    write_backs: Vec::new(),
                    answered_at: None,
                    seen_at: None,
                    checked_by: None,
                    check_failures: 0,
                },
                LedgerEntry {
                    entry_id: LedgerEntryId::new("01J9OLD"),
                    spec: LedgerEntrySpec {
                        goal: "Fix the padding".into(),
                        sessions: vec![session],
                        status: LedgerStatus::Blocked,
                        decisions: vec!["Use the inset".into()],
                        prs: Vec::new(),
                        open_questions: vec!["Should the iPad match?".into()],
                        from: Vec::new(),
                        refs: Vec::new(),
                        evidence: Vec::new(),
                        blocked_on: None,
                        kind: herder_protocol::LedgerKind::Work,
                        answer: None,
                        tasks: true,
                        checks: true,
                        criteria: Vec::new(),
                        area: None,
                    },
                    created_at: at("2027-01-15T08:00:00Z"),
                    updated_at: at("2027-01-15T09:00:00Z"),
                    stalled: false,
                    write_backs: Vec::new(),
                    answered_at: None,
                    seen_at: None,
                    checked_by: None,
                    check_failures: 0,
                },
            ],
            "entries changed at the same time keep their order, the later written first"
        );
        assert_eq!(
            store
                .ledger_watchers(&SessionId::new("01J9SESSION"))
                .unwrap(),
            vec![ada()]
        );
    }

    #[test]
    fn any_of_an_entrys_sessions_is_watched() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = HubStore::open(dir.path().join("hub.db")).unwrap();
        let blocked = entry("01J9ADA", "2027-01-15T09:00:00Z");
        assert!(store.put_ledger_entry(&ada(), &blocked).unwrap());
        for session in ["01J9SESSION", "01J9REVIEW"] {
            assert_eq!(
                store.ledger_watchers(&SessionId::new(session)).unwrap(),
                vec![ada()]
            );
        }
        assert!(
            store
                .ledger_watchers(&SessionId::new("01J9OTHER"))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_write_back_begins_once_and_ends_once_across_a_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hub.db");
        let mut store = HubStore::open(&path).unwrap();
        let entry = entry("01J9ADA", "2027-01-15T09:00:00Z");
        let id = &entry.entry_id;
        assert!(store.put_ledger_entry(&ada(), &entry).unwrap());
        let basecamp = TaskRef {
            tracker: Tracker::Basecamp,
            task_id: "9001".into(),
            url: "https://3.basecamp.com/1/buckets/2/todos/9001".into(),
        };
        let started = at("2027-01-15T10:00:00Z");

        assert!(
            !store
                .begin_write_back(&bob(), id, &jira(), started)
                .unwrap(),
            "never for another person's entry"
        );
        assert!(
            store
                .begin_write_back(&ada(), id, &jira(), started)
                .unwrap()
        );
        assert!(
            store
                .begin_write_back(&ada(), id, &basecamp, started)
                .unwrap()
        );
        let pending = |task: &TaskRef| LedgerWriteBack {
            task: task.clone(),
            state: LedgerWriteBackState::Pending,
        };
        assert_eq!(
            store.ledger(&ada()).unwrap()[0].write_backs,
            vec![pending(&jira()), pending(&basecamp)]
        );
        assert!(
            !store
                .end_write_back(&ada(), id, &jira(), &LedgerWriteBackState::Pending)
                .unwrap()
        );
        drop(store);

        let mut store = HubStore::open(&path).unwrap();
        assert!(
            !store
                .begin_write_back(&ada(), id, &jira(), started)
                .unwrap(),
            "a write-back begun before a restart is never begun again"
        );
        let done = LedgerWriteBackState::Made {
            at: at("2027-01-15T10:00:05Z"),
        };
        let failed = LedgerWriteBackState::Failed {
            reason: "you have no Basecamp connection".into(),
        };
        assert!(!store.end_write_back(&bob(), id, &jira(), &done).unwrap());
        assert!(store.end_write_back(&ada(), id, &jira(), &done).unwrap());
        assert!(
            store
                .end_write_back(&ada(), id, &basecamp, &failed)
                .unwrap()
        );
        assert!(
            !store.end_write_back(&ada(), id, &jira(), &failed).unwrap(),
            "it ends once"
        );
        assert!(
            !store
                .begin_write_back(&ada(), id, &jira(), started)
                .unwrap()
        );

        // The agent's change to the entry keeps what the hub wrote.
        assert!(store.set_ledger_stalled(&ada(), id, true).unwrap());
        assert!(!store.set_ledger_stalled(&bob(), id, true).unwrap());
        let answered = at("2027-01-15T10:01:00Z");
        let seen = at("2027-01-15T10:00:30Z");
        assert!(store.set_ledger_answered(&ada(), id, answered).unwrap());
        assert!(store.set_ledger_seen(&ada(), id, seen).unwrap());
        assert!(!store.set_ledger_seen(&bob(), id, seen).unwrap());
        assert!(!store.set_ledger_answered(&bob(), id, seen).unwrap());
        let mut changed = entry.clone();
        changed.spec.goal = "Fix the padding everywhere".into();
        assert!(store.put_ledger_entry(&ada(), &changed).unwrap());
        let read = store.ledger_entry(&ada(), id).unwrap().unwrap();
        assert_eq!(
            read,
            LedgerEntry {
                stalled: true,
                answered_at: Some(answered),
                seen_at: Some(seen),
                write_backs: vec![
                    LedgerWriteBack {
                        task: jira(),
                        state: done,
                    },
                    LedgerWriteBack {
                        task: basecamp,
                        state: failed,
                    },
                ],
                ..changed
            }
        );
        assert!(read.unread());
        assert_eq!(store.ledger(&ada()).unwrap(), vec![read]);

        assert!(store.delete_ledger_entry(&ada(), id).unwrap());
        assert!(
            !store
                .begin_write_back(&ada(), id, &jira(), started)
                .unwrap()
        );
    }
}
