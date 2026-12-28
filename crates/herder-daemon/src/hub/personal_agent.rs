//! The personal agent commands on the hub (`docs/specs/personal-agent.md`, Decided in P39.5):
//! each person's agent name, ledger and memory, and the hub's default name and agent prompt.
//!
//! Every command acts for the person who sent it, from their own client or carried by one of
//! their hosts ([`super::personal_agent_commands`]), and touches only that person's state: the
//! store looks every entry and fact up within the person's own. Only owners set the defaults
//! and turn the Personal agent integration on or off, which [`crate::auth::authorize`] checks
//! before a command gets here.

use std::sync::{Arc, Mutex};

use herder_protocol::{
    CommandBody, CommandResult, ErrorCode, ErrorInfo, FactId, LedgerCheckResult, LedgerCriterion,
    LedgerCriterionState, LedgerEntry, LedgerEntryId, LedgerEntrySpec, LedgerEvidence,
    LedgerRefTarget, LedgerStatus, LedgerWait, MAX_AGENT_NAME_CHARS, MAX_AGENT_PROMPT_BYTES,
    MAX_LEDGER_BYTES, MAX_LEDGER_ENTRIES, MAX_LEDGER_ENTRY_BYTES, MAX_PERSONAL_FACT_CHARS,
    MAX_PERSONAL_FACTS, PersonId, PersonalAgent, PersonalAgentCommand, PersonalAgentCommandResult,
    PersonalAgentOutcome, PersonalFact, PrState, SessionId, Timestamp, UserId,
};
use tracing::warn;

use super::store::Result;
use super::tasks::pull_request_in;
use super::{HubStore, Shared, blocking};
use crate::bots::memory::looks_secret;

/// The hub's answer to `command` from a host whose latest facts name `owners` as its owners:
/// the person's agent acting for them, authorized as their own client would be
/// ([`super::schedule_commands::authorize_carried`]).
pub(super) async fn answer(
    shared: &Shared,
    owners: &[PersonId],
    command: PersonalAgentCommand,
) -> PersonalAgentCommandResult {
    let (request_id, authorized) = authorized(shared, owners, command);
    apply_carried(&shared.fleet, request_id, authorized).await
}

/// `command` from a host whose latest facts name `owners` as its owners, authorized as the
/// person's own client would be ([`super::schedule_commands::authorize_carried`]): its
/// request id, and who it acts for with what, or why it is refused.
pub(super) fn authorized(
    shared: &Shared,
    owners: &[PersonId],
    command: PersonalAgentCommand,
) -> (u64, std::result::Result<(UserId, CommandBody), ErrorInfo>) {
    let PersonalAgentCommand {
        request_id,
        person,
        command,
    } = command;
    let command = CommandBody::from(command);
    let authorized = super::schedule_commands::authorize_carried(
        shared,
        owners,
        &person,
        &command,
        "personal agent commands",
    )
    .map(|user_id| (user_id, command));
    (request_id, authorized)
}

/// Applies a command [`authorized`] gave, answering its `request_id`.
pub(super) async fn apply_carried(
    fleet: &super::fleet::Fleet,
    request_id: u64,
    authorized: std::result::Result<(UserId, CommandBody), ErrorInfo>,
) -> PersonalAgentCommandResult {
    let result = match authorized {
        Ok((user_id, command)) => fleet.personal_agent_command(&user_id, command).await,
        Err(error) => Err(error),
    };
    let outcome = match result {
        Ok(result) => PersonalAgentOutcome::from_result(result).unwrap_or_else(|| {
            PersonalAgentOutcome::Rejected {
                error: ErrorInfo {
                    code: ErrorCode::Internal,
                    message: "the hub answered a personal agent command with something else".into(),
                },
            }
        }),
        Err(error) => PersonalAgentOutcome::Rejected { error },
    };
    PersonalAgentCommandResult {
        request_id,
        outcome,
    }
}

/// Applies a personal agent command for `person`, who sent it or whose host carried it.
pub(super) async fn command(
    store: &Arc<Mutex<HubStore>>,
    person: &UserId,
    command: CommandBody,
) -> std::result::Result<CommandResult, ErrorInfo> {
    let person = person.clone();
    let now = Timestamp::now();
    match command {
        CommandBody::GetPersonalAgent => {
            run(store, move |store| {
                Ok(Ok(CommandResult::PersonalAgent {
                    agent: agent(store, &person)?,
                }))
            })
            .await
        }
        CommandBody::SetPersonalAgentName { name } => {
            let name = name.as_deref().map(agent_name).transpose()?;
            run(store, move |store| {
                store.set_agent_name(&person, name.as_deref())?;
                Ok(Ok(CommandResult::PersonalAgent {
                    agent: agent(store, &person)?,
                }))
            })
            .await
        }
        CommandBody::SetPersonalAgentDefaults {
            default_name,
            prompt,
        } => {
            let default_name = agent_name(&default_name)?;
            if prompt.len() > MAX_AGENT_PROMPT_BYTES {
                return Err(bad_request(format!(
                    "the agent prompt is {MAX_AGENT_PROMPT_BYTES} bytes at most; this one is {}",
                    prompt.len()
                )));
            }
            run(store, move |store| {
                store.set_agent_defaults(&default_name, prompt.trim())?;
                Ok(Ok(CommandResult::PersonalAgent {
                    agent: agent(store, &person)?,
                }))
            })
            .await
        }
        CommandBody::SetPersonalAgentEnabled { enabled } => {
            run(store, move |store| {
                store.set_personal_agent_enabled(enabled)?;
                Ok(Ok(CommandResult::PersonalAgent {
                    agent: agent(store, &person)?,
                }))
            })
            .await
        }
        CommandBody::ListLedger => {
            run(store, move |store| {
                Ok(Ok(CommandResult::Ledger {
                    entries: store.ledger(&person)?,
                }))
            })
            .await
        }
        CommandBody::PutLedgerEntry { entry_id, entry } => {
            let spec = ledger_spec(entry)?;
            run(store, move |store| {
                put_entry(store, &person, entry_id, spec, now)
            })
            .await
        }
        CommandBody::DeleteLedgerEntry { entry_id } => {
            run(store, move |store| {
                Ok(if store.delete_ledger_entry(&person, &entry_id)? {
                    Ok(CommandResult::Applied)
                } else {
                    Err(no_entry(&entry_id))
                })
            })
            .await
        }
        CommandBody::MarkTaskSeen { entry_id } => {
            run(store, move |store| {
                if !store.set_ledger_seen(&person, &entry_id, now)? {
                    return Ok(Err(no_entry(&entry_id)));
                }
                Ok(match store.ledger_entry(&person, &entry_id)? {
                    Some(entry) => Ok(CommandResult::LedgerEntry { entry }),
                    None => Err(no_entry(&entry_id)),
                })
            })
            .await
        }
        CommandBody::ReplyToTask {
            entry_id,
            text,
            send_back,
        } => {
            let text = text.trim().to_owned();
            if text.is_empty() {
                return Err(bad_request("a reply cannot be empty".into()));
            }
            if looks_secret(&text) {
                return Err(no_secrets());
            }
            // Checked here; the fleet carries it to the agent, and sends the task back once
            // the agent took it ([`super::personal_agents::PersonalAgents::reply_to_task`]).
            run(store, move |store| {
                Ok(match store.ledger_entry(&person, &entry_id)? {
                    Some(entry) if send_back && entry.spec.status != LedgerStatus::Checking => {
                        Err(bad_request(
                            "only a checking task is sent back; this one is not checking".into(),
                        ))
                    }
                    Some(entry) => Ok(CommandResult::LedgerEntry { entry }),
                    None => Err(no_entry(&entry_id)),
                })
            })
            .await
        }
        CommandBody::RecordTaskCheck {
            entry_id,
            session_id,
            results,
            finished,
        } => {
            let results = check_results(results)?;
            run(store, move |store| {
                record_check(
                    store,
                    &person,
                    &entry_id,
                    &session_id,
                    results,
                    finished,
                    now,
                )
            })
            .await
        }
        CommandBody::GetPersonalMemory => {
            run(store, move |store| {
                Ok(Ok(CommandResult::PersonalMemory {
                    facts: store.personal_facts(&person)?,
                }))
            })
            .await
        }
        CommandBody::SetPersonalFact { fact_id, text } => {
            let text = fact_text(&text)?;
            run(store, move |store| {
                put_fact(store, &person, fact_id, text, now)
            })
            .await
        }
        CommandBody::DeletePersonalFact { fact_id } => {
            run(store, move |store| {
                if !store.delete_personal_fact(&person, &fact_id)? {
                    return Ok(Err(no_fact(&fact_id)));
                }
                Ok(Ok(CommandResult::PersonalMemory {
                    facts: store.personal_facts(&person)?,
                }))
            })
            .await
        }
        _ => Err(ErrorInfo {
            code: ErrorCode::Internal,
            message: "not a personal agent command".into(),
        }),
    }
}

/// Runs `call` on the store; its own refusal, or the store failing as `internal`.
async fn run(
    store: &Arc<Mutex<HubStore>>,
    call: impl FnOnce(&mut HubStore) -> Result<std::result::Result<CommandResult, ErrorInfo>>
    + Send
    + 'static,
) -> std::result::Result<CommandResult, ErrorInfo> {
    blocking(store, call).await.unwrap_or_else(|err| {
        warn!("a personal agent command failed: {err:#}");
        Err(ErrorInfo {
            code: ErrorCode::Internal,
            message: format!("{err:#}"),
        })
    })
}

/// `person`'s agent as it stands.
fn agent(store: &HubStore, person: &UserId) -> Result<PersonalAgent> {
    let (default_name, prompt) = store.agent_defaults()?;
    let name = store.agent_name(person)?;
    Ok(PersonalAgent {
        enabled: store.personal_agent_enabled()?,
        named: name.is_some(),
        name: name.unwrap_or_else(|| default_name.clone()),
        default_name,
        prompt,
        session: None,
        waiting: None,
    })
}

/// What `person`'s agent is called.
pub(super) fn name_of(store: &HubStore, person: &UserId) -> Result<String> {
    Ok(agent(store, person)?.name)
}

fn put_entry(
    store: &mut HubStore,
    person: &UserId,
    entry_id: Option<LedgerEntryId>,
    spec: LedgerEntrySpec,
    now: Timestamp,
) -> Result<std::result::Result<CommandResult, ErrorInfo>> {
    let older = !spec.tasks;
    let old = match &entry_id {
        Some(entry_id) => match store.ledger_entry(person, entry_id)? {
            Some(old) => Some(old),
            None => return Ok(Err(no_entry(entry_id))),
        },
        None => None,
    };
    let spec = match (&old, older) {
        (Some(old), true) => {
            let merged = from_older_peer(spec, &old.spec);
            // What it kept counts toward the cap too.
            if merged.text_len() > MAX_LEDGER_ENTRY_BYTES {
                return Ok(Err(too_long(merged.text_len())));
            }
            merged
        }
        _ => spec,
    };
    let mut spec = spec;
    // A peer from before criteria and areas puts neither: the task keeps its own.
    if let Some(old) = old.as_ref().filter(|_| !spec.checks) {
        spec.criteria = old.spec.criteria.clone();
        spec.area = old.spec.area.clone();
        if spec.text_len() > MAX_LEDGER_ENTRY_BYTES {
            return Ok(Err(too_long(spec.text_len())));
        }
    }
    // What a checker found is the hub's. A new check starts every criterion afresh; else a
    // criterion keeps what was found for the same text.
    let was = old.as_ref().map(|old| &old.spec);
    let enters_checking = spec.status == LedgerStatus::Checking
        && was.is_none_or(|was| was.status != LedgerStatus::Checking);
    spec.criteria = kept_criteria(
        std::mem::take(&mut spec.criteria),
        was.map_or(&[][..], |was| &was.criteria),
        enters_checking,
    );
    if let Some(area) = &spec.area
        && was.and_then(|was| was.area.as_ref()) != Some(area)
    {
        match store.project_area(area)? {
            None => return Ok(Err(bad_request(format!("no project has an area {area}")))),
            Some((_, found)) if found.archived => {
                return Ok(Err(bad_request(format!(
                    "the area {} is archived: put the task in another",
                    found.name
                ))));
            }
            Some(_) => {}
        }
    }
    // A task is done by the criteria a checker passed, so a put never leaves any behind: it
    // can rewrite one, which a checker then checks afresh, or drop the task.
    if spec.status != LedgerStatus::Dropped
        && was.is_some_and(|was| spec.criteria.len() < was.criteria.len())
    {
        return Ok(Err(bad_request(
            "a task keeps its `criteria`: put every one, rewritten if it was wrong, as a \
             checker passes them before it is done"
                .into(),
        )));
    }
    let checked_by = if enters_checking {
        None
    } else {
        old.as_ref().and_then(|old| old.checked_by.clone())
    };
    let mut spec = match status_checked(store, spec, older, checked_by.as_ref())? {
        Ok(spec) => spec,
        Err(error) => return Ok(Err(error)),
    };
    // It holds every field now, as any entry the hub reads back does.
    spec.tasks = true;
    spec.checks = true;
    // The same task put again changes nothing, not even when it last changed: its reminders
    // go on counting towards stalling.
    if let Some(old) = old.as_ref().filter(|old| old.spec == spec) {
        return Ok(Ok(CommandResult::LedgerEntry { entry: old.clone() }));
    }
    // A new answer, or a changed one; not the same one put again from another turn.
    let said = |spec: &LedgerEntrySpec| {
        spec.answer
            .as_deref()
            .map(|answer| (answer.text.clone(), answer.links.clone()))
    };
    let answered = spec.answer.is_some()
        && old
            .as_ref()
            .is_none_or(|old| said(&old.spec) != said(&spec));
    let entry = match old {
        Some(old) => LedgerEntry {
            spec,
            updated_at: now,
            checked_by: checked_by.clone(),
            ..old
        },
        None => {
            if store.ledger_len(person)? >= MAX_LEDGER_ENTRIES {
                return Ok(Err(bad_request(format!(
                    "the ledger is full: it holds {MAX_LEDGER_ENTRIES} entries at most. Delete \
                     finished or dropped ones first"
                ))));
            }
            LedgerEntry {
                entry_id: LedgerEntryId::new(ulid::Ulid::generate().to_string()),
                spec,
                created_at: now,
                updated_at: now,
                stalled: false,
                write_backs: Vec::new(),
                answered_at: None,
                seen_at: None,
                checked_by: None,
                check_failures: 0,
            }
        }
    };
    if let Some(full) = ledger_full(store, person, &entry)? {
        return Ok(Err(full));
    }
    if !store.put_ledger_entry(person, &entry)? {
        return Ok(Err(no_entry(&entry.entry_id)));
    }
    let mut entry = entry;
    if enters_checking {
        store.set_ledger_check(person, &entry.entry_id, None, entry.check_failures)?;
    }
    if answered {
        store.set_ledger_answered(person, &entry.entry_id, now)?;
        entry.answered_at = Some(now);
    }
    // Any change to a task starts its reminders afresh, and it is no longer stalled.
    if entry.stalled {
        store.set_ledger_stalled(person, &entry.entry_id, false)?;
        entry.stalled = false;
    }
    Ok(Ok(CommandResult::LedgerEntry { entry }))
}

/// The entry an older peer's `put` of `old` makes: what the peer knows of it, its goal,
/// status, decisions, PRs, open questions and one session, and the rest kept from `old`. Its
/// session takes the place of `old`'s first.
fn from_older_peer(put: LedgerEntrySpec, old: &LedgerEntrySpec) -> LedgerEntrySpec {
    let rest: Vec<_> = old
        .sessions
        .iter()
        .skip(1)
        .filter(|session| !put.sessions.contains(session))
        .cloned()
        .collect();
    let mut sessions = put.sessions.clone();
    sessions.extend(rest);
    LedgerEntrySpec {
        sessions,
        from: old.from.clone(),
        refs: old.refs.clone(),
        evidence: old.evidence.clone(),
        blocked_on: old.blocked_on.clone(),
        kind: old.kind,
        answer: old.answer.clone(),
        criteria: old.criteria.clone(),
        area: old.area.clone(),
        tasks: true,
        checks: true,
        ..put
    }
}

/// `criteria` as the agent put them, each with what a checker found, which only a checker
/// records: on a task entering checking, nothing; else what was found for the same text in
/// `old`, each found once.
fn kept_criteria(
    criteria: Vec<LedgerCriterion>,
    old: &[LedgerCriterion],
    afresh: bool,
) -> Vec<LedgerCriterion> {
    let mut found: Vec<Option<&LedgerCriterion>> = old.iter().map(Some).collect();
    criteria
        .into_iter()
        .map(|criterion| {
            let was = (!afresh)
                .then(|| {
                    found
                        .iter_mut()
                        .find(|was| was.is_some_and(|was| was.text == criterion.text))
                        .and_then(Option::take)
                })
                .flatten();
            LedgerCriterion {
                state: was.map_or(LedgerCriterionState::Pending, |was| was.state),
                evidence: was.and_then(|was| was.evidence.clone()),
                text: criterion.text,
            }
        })
        .collect()
}

/// `results` with their evidence on one line, none for empty; refused for a `pending` result
/// or evidence that looks like a secret.
fn check_results(
    results: Vec<LedgerCheckResult>,
) -> std::result::Result<Vec<LedgerCheckResult>, ErrorInfo> {
    results
        .into_iter()
        .map(|result| {
            if result.state == LedgerCriterionState::Pending {
                return Err(bad_request(
                    "a check result is `passed`, `failed` or `needs_person`".into(),
                ));
            }
            let evidence = result
                .evidence
                .as_deref()
                .map(one_line)
                .filter(|evidence| !evidence.is_empty());
            if evidence.as_deref().is_some_and(looks_secret) {
                return Err(no_secrets());
            }
            Ok(LedgerCheckResult { evidence, ..result })
        })
        .collect()
}

/// Records `results`, from the checker session `checker`, on `person`'s checking task `id`;
/// with `finished`, moves the task on: to done once every criterion passed and a PR given as
/// its evidence merged, back to active counting a failure when one failed, and nowhere while
/// one needs a person.
fn record_check(
    store: &mut HubStore,
    person: &UserId,
    id: &LedgerEntryId,
    checker: &SessionId,
    results: Vec<LedgerCheckResult>,
    finished: bool,
    now: Timestamp,
) -> Result<std::result::Result<CommandResult, ErrorInfo>> {
    let Some(mut entry) = store.ledger_entry(person, id)? else {
        return Ok(Err(no_entry(id)));
    };
    let spec = &mut entry.spec;
    if spec.status != LedgerStatus::Checking {
        return Ok(Err(bad_request(format!(
            "task {id} is not checking: only a task its agent set checking is checked"
        ))));
    }
    if spec.criteria.is_empty() {
        return Ok(Err(bad_request(format!(
            "task {id} has no criteria to check"
        ))));
    }
    if checker.as_str().is_empty()
        || spec
            .sessions
            .iter()
            .any(|session| session.session_id == *checker)
    {
        return Ok(Err(ErrorInfo {
            code: ErrorCode::Forbidden,
            message: "a task is checked by a separate session, never one of its own".into(),
        }));
    }
    for result in results {
        let Some(criterion) = usize::try_from(result.index)
            .ok()
            .and_then(|index| spec.criteria.get_mut(index))
        else {
            return Ok(Err(bad_request(format!(
                "task {id} has {} criteria, numbered from 0; it has no {}",
                spec.criteria.len(),
                result.index
            ))));
        };
        criterion.state = result.state;
        criterion.evidence = result.evidence;
    }
    if spec.text_len() > MAX_LEDGER_ENTRY_BYTES {
        return Ok(Err(too_long(spec.text_len())));
    }
    let mut failures = entry.check_failures;
    if finished {
        let any = |state| spec.criteria.iter().any(|c| c.state == state);
        if any(LedgerCriterionState::Pending) {
            return Ok(Err(bad_request(
                "a check finishes once every criterion has a result".into(),
            )));
        }
        if any(LedgerCriterionState::NeedsPerson) {
            // It waits for its person, still checking.
        } else if any(LedgerCriterionState::Failed) {
            spec.status = LedgerStatus::Active;
            failures += 1;
        } else if !spec.evidence.is_empty() && unmerged_evidence(store, spec)?.is_none() {
            spec.status = LedgerStatus::Done;
        }
    }
    entry.updated_at = now;
    entry.checked_by = Some(checker.clone());
    entry.check_failures = failures;
    if let Some(full) = ledger_full(store, person, &entry)? {
        return Ok(Err(full));
    }
    if !store.put_ledger_entry(person, &entry)? {
        return Ok(Err(no_entry(id)));
    }
    store.set_ledger_check(person, id, Some(checker), failures)?;
    // A check is a change to the task: its reminders start afresh.
    if entry.stalled {
        store.set_ledger_stalled(person, id, false)?;
        entry.stalled = false;
    }
    Ok(Ok(CommandResult::LedgerEntry { entry }))
}

/// Why `entry` does not fit in `person`'s ledger, if it grows the ledger past its cap. A put
/// that does not grow it is kept even past the cap, so that a ledger from before it can still
/// be finished and trimmed.
fn ledger_full(
    store: &HubStore,
    person: &UserId,
    entry: &LedgerEntry,
) -> Result<Option<ErrorInfo>> {
    let lens = store.ledger_text_lens(person)?;
    let before: usize = lens.iter().map(|(_, len)| len).sum();
    let old = lens
        .iter()
        .find(|(id, _)| *id == entry.entry_id)
        .map_or(0, |(_, len)| *len);
    let after = before - old + entry.spec.text_len();
    Ok((after > MAX_LEDGER_BYTES && after > before).then(|| {
        bad_request(format!(
            "the ledger is full: its entries hold {} KiB of text at most. Delete finished or \
             dropped ones first",
            MAX_LEDGER_BYTES / 1024
        ))
    }))
}

/// The first `pr` in `spec`'s evidence that the hub tracks and that is not merged. A PR no
/// session of the hub tracks cannot be checked, and passes, as other evidence does.
fn unmerged_evidence(store: &HubStore, spec: &LedgerEntrySpec) -> Result<Option<String>> {
    for evidence in &spec.evidence {
        if let LedgerEvidence::Pr { url } = evidence
            && let Some(pr) = store.tracked_pr(url)?
            && pr.state != PrState::Merged
        {
            return Ok(Some(url.clone()));
        }
    }
    Ok(None)
}

/// Every pull request address in `text`.
fn pull_requests_in(text: &str) -> Vec<String> {
    text.split_whitespace()
        .filter_map(pull_request_in)
        .collect()
}

fn put_fact(
    store: &mut HubStore,
    person: &UserId,
    fact_id: Option<FactId>,
    text: String,
    now: Timestamp,
) -> Result<std::result::Result<CommandResult, ErrorInfo>> {
    let facts = store.personal_facts(person)?;
    let id = match fact_id {
        Some(id) if facts.iter().any(|fact| fact.id == id) => id,
        Some(id) => return Ok(Err(no_fact(&id))),
        None if facts.len() >= MAX_PERSONAL_FACTS => {
            return Ok(Err(bad_request(format!(
                "the memory is full: it holds {MAX_PERSONAL_FACTS} facts at most. Merge this \
                 into a fact it has (`fact_id`), or forget the least useful one first"
            ))));
        }
        None => FactId::new(ulid::Ulid::generate().to_string()),
    };
    let fact = PersonalFact {
        id,
        text,
        learned_at: now,
    };
    if !store.put_personal_fact(person, &fact)? {
        return Ok(Err(no_fact(&fact.id)));
    }
    Ok(Ok(CommandResult::PersonalMemory {
        facts: store.personal_facts(person)?,
    }))
}

/// `text` on one line, without the whitespace around it.
pub(crate) fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `name` as an agent's name: one line of at most [`MAX_AGENT_NAME_CHARS`].
fn agent_name(name: &str) -> std::result::Result<String, ErrorInfo> {
    let name = one_line(name);
    if name.is_empty() {
        return Err(bad_request("an agent's name cannot be empty".into()));
    }
    let chars = name.chars().count();
    if chars > MAX_AGENT_NAME_CHARS {
        return Err(bad_request(format!(
            "an agent's name is {MAX_AGENT_NAME_CHARS} characters at most; this one has {chars}"
        )));
    }
    Ok(name)
}

/// `text` as a fact: one line of at most [`MAX_PERSONAL_FACT_CHARS`], and no secret.
fn fact_text(text: &str) -> std::result::Result<String, ErrorInfo> {
    let text = one_line(text);
    if text.is_empty() {
        return Err(bad_request("a fact cannot be empty".into()));
    }
    let chars = text.chars().count();
    if chars > MAX_PERSONAL_FACT_CHARS {
        return Err(bad_request(format!(
            "a fact is one short line of {MAX_PERSONAL_FACT_CHARS} characters at most; this one \
             has {chars}. Keep only what a future conversation needs"
        )));
    }
    if looks_secret(&text) {
        return Err(no_secrets());
    }
    Ok(text)
}

/// The text of `spec` that the person sees on the task and may copy: its answer, evidence and
/// what it waits for, which must hold no secret.
fn shown_text(spec: &LedgerEntrySpec) -> impl Iterator<Item = &str> {
    let answer = spec.answer.as_deref().into_iter().flat_map(|answer| {
        std::iter::once(answer.text.as_str()).chain(answer.links.iter().map(String::as_str))
    });
    let evidence = spec.evidence.iter().filter_map(|evidence| match evidence {
        LedgerEvidence::Pr { url: text }
        | LedgerEvidence::Deploy { url: text }
        | LedgerEvidence::Answer { text }
        | LedgerEvidence::Other { text } => Some(text.as_str()),
        LedgerEvidence::Unknown => None,
    });
    let blocked_on = match spec.blocked_on.as_deref() {
        Some(LedgerWait::Pr { url: text } | LedgerWait::Text { text }) => Some(text.as_str()),
        _ => None,
    };
    answer.chain(evidence).chain(blocked_on)
}

fn too_long(bytes: usize) -> ErrorInfo {
    bad_request(format!(
        "a ledger entry holds {MAX_LEDGER_ENTRY_BYTES} bytes of text at most; this one has \
         {bytes}. Keep pointers and summaries: the work's details belong in its session and \
         the repo"
    ))
}

fn no_secrets() -> ErrorInfo {
    bad_request(
        "this looks like it holds a secret, such as a token, key or password; secrets are \
         never kept in memory: keep them in the hub's secrets"
            .into(),
    )
}

/// `spec` with its goal, refs and evidence on one line each, within [`MAX_LEDGER_ENTRY_BYTES`],
/// and no secret in its answer. What its status needs is checked once an older peer's put has
/// the stored new fields back ([`status_checked`]).
fn ledger_spec(mut spec: LedgerEntrySpec) -> std::result::Result<LedgerEntrySpec, ErrorInfo> {
    spec.goal = one_line(&spec.goal);
    if spec.goal.is_empty() {
        return Err(bad_request("a ledger entry's goal cannot be empty".into()));
    }
    if shown_text(&spec).any(looks_secret) {
        return Err(no_secrets());
    }
    for r in &mut spec.refs {
        let empty = match &mut r.target {
            LedgerRefTarget::Url(url) => {
                *url = url.trim().to_owned();
                url.is_empty()
            }
            LedgerRefTarget::Task(task) => {
                task.task_id.trim().is_empty() || task.url.trim().is_empty()
            }
        };
        if empty {
            return Err(bad_request(
                "a task's ref is a tracker item (`task`, with its `task_id` and `url`) or a \
                 `url`, and is never empty"
                    .into(),
            ));
        }
        r.title = r
            .title
            .as_deref()
            .map(one_line)
            .filter(|title| !title.is_empty());
    }
    spec.evidence = std::mem::take(&mut spec.evidence)
        .into_iter()
        .map(evidence)
        .filter_map(std::result::Result::transpose)
        .collect::<std::result::Result<_, _>>()?;
    spec.criteria.retain_mut(|criterion| {
        criterion.text = one_line(&criterion.text);
        !criterion.text.is_empty()
    });
    if spec
        .criteria
        .iter()
        .any(|criterion| looks_secret(&criterion.text))
    {
        return Err(no_secrets());
    }
    match spec.blocked_on.as_deref_mut() {
        Some(LedgerWait::Session {
            session_id,
            host_id,
        }) if session_id.as_str().is_empty() || host_id.as_str().is_empty() => {
            return Err(bad_request(
                "a task blocked on a session names its `session_id` and `host_id`".into(),
            ));
        }
        Some(LedgerWait::Question {
            session_id,
            question_id,
        }) if session_id.as_str().is_empty() || question_id.as_str().is_empty() => {
            return Err(bad_request(
                "a task blocked on a question names its `session_id` and `question_id`".into(),
            ));
        }
        Some(LedgerWait::Pr { url }) => {
            *url = url.trim().to_owned();
            if pull_request_in(url).as_deref() != Some(url.as_str()) {
                return Err(bad_request(format!(
                    "a task blocked on a PR gives its URL, such as \
                     https://github.com/org/repo/pull/12; not {url:?}"
                )));
            }
        }
        Some(LedgerWait::Text { text }) => {
            *text = one_line(text);
            if text.is_empty() {
                return Err(bad_request(
                    "a task blocked on something else says what, in `text`".into(),
                ));
            }
        }
        Some(LedgerWait::Unknown) => {
            return Err(bad_request(
                "`blocked_on` is a session, a question, a PR or text".into(),
            ));
        }
        _ => {}
    }
    let bytes = spec.text_len();
    if bytes > MAX_LEDGER_ENTRY_BYTES {
        return Err(too_long(bytes));
    }
    Ok(spec)
}

/// `evidence` with its URL trimmed or its text on one line; none for empty text. A `pr` must
/// be a pull request's address.
fn evidence(evidence: LedgerEvidence) -> std::result::Result<Option<LedgerEvidence>, ErrorInfo> {
    Ok(match evidence {
        LedgerEvidence::Pr { url } => {
            let url = url.trim().to_owned();
            if pull_request_in(&url).as_deref() != Some(url.as_str()) {
                return Err(bad_request(format!(
                    "`pr` evidence is a pull request's URL, such as \
                     https://github.com/org/repo/pull/12; not {url:?}"
                )));
            }
            Some(LedgerEvidence::Pr { url })
        }
        LedgerEvidence::Deploy { url } => {
            let url = url.trim().to_owned();
            (!url.is_empty()).then_some(LedgerEvidence::Deploy { url })
        }
        LedgerEvidence::Answer { text } | LedgerEvidence::Other { text } if looks_secret(&text) => {
            return Err(no_secrets());
        }
        LedgerEvidence::Answer { text } => {
            let text = one_line(&text);
            (!text.is_empty()).then_some(LedgerEvidence::Answer { text })
        }
        LedgerEvidence::Other { text } => {
            let text = one_line(&text);
            (!text.is_empty()).then_some(LedgerEvidence::Other { text })
        }
        // Newer than this hub, which takes it on trust.
        LedgerEvidence::Unknown => Some(LedgerEvidence::Unknown),
    })
}

/// `spec` as its status needs it: only a blocked task waits, and says on what; a done one has
/// evidence, and a PR in it that the hub tracks is merged. An older peer knows neither
/// `blocked_on` nor `evidence`: its blocked task need not say what it waits for, and its done
/// one passes with a merged PR among its `prs`, which becomes its evidence.
fn status_checked(
    store: &HubStore,
    mut spec: LedgerEntrySpec,
    older: bool,
    checked_by: Option<&SessionId>,
) -> Result<std::result::Result<LedgerEntrySpec, ErrorInfo>> {
    if spec.status != LedgerStatus::Blocked {
        spec.blocked_on = None;
    } else if spec.blocked_on.is_none() && !older {
        return Ok(Err(bad_request(
            "a blocked task says what it waits for in `blocked_on`: a session, a question to \
             your person, a PR, or text"
                .into(),
        )));
    }
    if spec.status == LedgerStatus::Checking {
        if spec.criteria.is_empty() {
            return Ok(Err(bad_request(
                "a task is checked against its `criteria`: give it the criteria a separate \
                 session can check first"
                    .into(),
            )));
        }
        if spec.evidence.is_empty() {
            return Ok(Err(bad_request(
                "a task goes to checking once its work is finished: name its `evidence` first"
                    .into(),
            )));
        }
    }
    if spec.status != LedgerStatus::Done {
        return Ok(Ok(spec));
    }
    // A task with criteria is done once a checker, a session not its own, passed them all.
    if !spec.criteria.is_empty() {
        let passed = spec
            .criteria
            .iter()
            .all(|criterion| criterion.state == LedgerCriterionState::Passed);
        let separate = checked_by.is_some_and(|checker| {
            !spec
                .sessions
                .iter()
                .any(|session| session.session_id == *checker)
        });
        if !passed || !separate {
            return Ok(Err(bad_request(
                "a task with `criteria` is done only once a separate checker session passed \
                 every one: set it `checking` and start a checker that is not one of its \
                 sessions"
                    .into(),
            )));
        }
    }
    if spec.evidence.is_empty() && older {
        for url in spec.prs.iter().flat_map(|pr| pull_requests_in(pr)) {
            if store
                .tracked_pr(&url)?
                .is_some_and(|pr| pr.state == PrState::Merged)
            {
                spec.evidence.push(LedgerEvidence::Pr { url });
                break;
            }
        }
    }
    if spec.evidence.is_empty() {
        return Ok(Err(bad_request(
            "a task is done only with `evidence` of it: a merged PR, a deploy, an answer given"
                .into(),
        )));
    }
    if let Some(open) = unmerged_evidence(store, &spec)? {
        return Ok(Err(bad_request(format!(
            "a task is done only once the PR given as its evidence is merged; {open} is not. \
             Leave it active, or blocked on the PR, until it merges"
        ))));
    }
    Ok(Ok(spec))
}

fn bad_request(message: String) -> ErrorInfo {
    ErrorInfo {
        code: ErrorCode::BadRequest,
        message,
    }
}

fn no_entry(id: &LedgerEntryId) -> ErrorInfo {
    ErrorInfo {
        code: ErrorCode::NotFound,
        message: format!("your ledger has no entry {id}"),
    }
}

fn no_fact(id: &FactId) -> ErrorInfo {
    ErrorInfo {
        code: ErrorCode::NotFound,
        message: format!("your memory has no fact {id}"),
    }
}

#[cfg(test)]
mod tests {
    use herder_protocol::{DEFAULT_AGENT_NAME, LedgerAnswer, LedgerKind, LedgerStatus};

    use super::*;

    fn ada() -> UserId {
        UserId::new("4f1c2b0e-0000-4000-8000-00000000000a")
    }

    fn bob() -> UserId {
        UserId::new("4f1c2b0e-0000-4000-8000-00000000000b")
    }

    fn spec(goal: &str) -> LedgerEntrySpec {
        LedgerEntrySpec {
            goal: goal.into(),
            sessions: Vec::new(),
            status: LedgerStatus::Active,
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
        }
    }

    fn code(result: std::result::Result<CommandResult, ErrorInfo>) -> ErrorCode {
        result.unwrap_err().code
    }

    #[tokio::test]
    async fn each_person_has_their_own_agent_ledger_and_memory() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Mutex::new(
            HubStore::open(dir.path().join("hub.db")).unwrap(),
        ));

        let CommandResult::PersonalAgent { agent: fresh } =
            command(&store, &ada(), CommandBody::GetPersonalAgent)
                .await
                .unwrap()
        else {
            panic!("not an agent");
        };
        assert_eq!(fresh.name, DEFAULT_AGENT_NAME);
        assert!(!fresh.named);

        let defaults = CommandBody::SetPersonalAgentDefaults {
            default_name: " Rex ".into(),
            prompt: "Answer briefly.\n".into(),
        };
        command(&store, &ada(), defaults).await.unwrap();
        let name = CommandBody::SetPersonalAgentName {
            name: Some("Pip\nthe agent".into()),
        };
        let CommandResult::PersonalAgent { agent } = command(&store, &ada(), name).await.unwrap()
        else {
            panic!("not an agent");
        };
        assert_eq!(
            agent,
            PersonalAgent {
                enabled: false,
                name: "Pip the agent".into(),
                named: true,
                default_name: "Rex".into(),
                prompt: "Answer briefly.".into(),
                session: None,
                waiting: None,
            }
        );
        let CommandResult::PersonalAgent { agent } =
            command(&store, &bob(), CommandBody::GetPersonalAgent)
                .await
                .unwrap()
        else {
            panic!("not an agent");
        };
        assert_eq!((agent.name.as_str(), agent.named), ("Rex", false));

        let put = CommandBody::PutLedgerEntry {
            entry_id: None,
            entry: spec("Fix the\npadding"),
        };
        let CommandResult::LedgerEntry { entry } = command(&store, &ada(), put).await.unwrap()
        else {
            panic!("not an entry");
        };
        assert_eq!(entry.spec.goal, "Fix the padding");
        let mut done = spec("Fix the padding");
        done.status = LedgerStatus::Done;
        done.evidence = vec![LedgerEvidence::Other {
            text: "Deployed".into(),
        }];
        let replace = |entry_id: &LedgerEntryId| CommandBody::PutLedgerEntry {
            entry_id: Some(entry_id.clone()),
            entry: done.clone(),
        };
        assert_eq!(
            code(command(&store, &bob(), replace(&entry.entry_id)).await),
            ErrorCode::NotFound
        );
        let CommandResult::LedgerEntry { entry: kept } =
            command(&store, &ada(), replace(&entry.entry_id))
                .await
                .unwrap()
        else {
            panic!("not an entry");
        };
        assert_eq!(kept.created_at, entry.created_at);
        assert_eq!(kept.spec.status, LedgerStatus::Done);
        let CommandResult::Ledger { entries } = command(&store, &bob(), CommandBody::ListLedger)
            .await
            .unwrap()
        else {
            panic!("not a ledger");
        };
        assert!(entries.is_empty(), "another person's ledger is not read");
        let delete = || CommandBody::DeleteLedgerEntry {
            entry_id: entry.entry_id.clone(),
        };
        assert_eq!(
            code(command(&store, &bob(), delete()).await),
            ErrorCode::NotFound
        );
        command(&store, &ada(), delete()).await.unwrap();

        let remember = CommandBody::SetPersonalFact {
            fact_id: None,
            text: "Prefers squash merges".into(),
        };
        let CommandResult::PersonalMemory { facts } =
            command(&store, &ada(), remember).await.unwrap()
        else {
            panic!("not a memory");
        };
        let fact_id = facts[0].id.clone();
        let CommandResult::PersonalMemory { facts } =
            command(&store, &bob(), CommandBody::GetPersonalMemory)
                .await
                .unwrap()
        else {
            panic!("not a memory");
        };
        assert!(facts.is_empty(), "another person's memory is not read");
        let forget = || CommandBody::DeletePersonalFact {
            fact_id: fact_id.clone(),
        };
        assert_eq!(
            code(command(&store, &bob(), forget()).await),
            ErrorCode::NotFound
        );
        let edit = CommandBody::SetPersonalFact {
            fact_id: Some(fact_id.clone()),
            text: "Prefers rebase merges".into(),
        };
        assert_eq!(
            code(command(&store, &bob(), edit).await),
            ErrorCode::NotFound
        );
        let CommandResult::PersonalMemory { facts } =
            command(&store, &ada(), forget()).await.unwrap()
        else {
            panic!("not a memory");
        };
        assert!(facts.is_empty());
    }

    #[tokio::test]
    async fn done_needs_evidence_and_a_merged_pr() {
        use herder_protocol::{CiStatus, PrState, ReviewStatus};

        use crate::hub::agent_todos::tests::{PR, pr, tracks};

        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Mutex::new(
            HubStore::open(dir.path().join("hub.db")).unwrap(),
        ));
        let done = |evidence: Vec<LedgerEvidence>| CommandBody::PutLedgerEntry {
            entry_id: None,
            entry: LedgerEntrySpec {
                status: LedgerStatus::Done,
                evidence,
                ..spec("Fix the padding")
            },
        };
        let pr_evidence = || LedgerEvidence::Pr { url: PR.into() };
        let deployed = LedgerEvidence::Other {
            text: "Deployed".into(),
        };
        assert_eq!(
            code(command(&store, &ada(), done(Vec::new())).await),
            ErrorCode::BadRequest
        );
        let not_a_pr = LedgerEvidence::Pr {
            url: "https://example.com/7".into(),
        };
        assert_eq!(
            code(command(&store, &ada(), done(vec![not_a_pr])).await),
            ErrorCode::BadRequest
        );
        // A PR no session tracks cannot be checked, and passes.
        assert!(
            command(&store, &ada(), done(vec![pr_evidence()]))
                .await
                .is_ok()
        );
        let now = Timestamp::now();
        let open = pr(PrState::Open, CiStatus::Passing, ReviewStatus::Approved);
        tracks(&mut store.lock().unwrap(), vec![open], now);
        let refused = command(&store, &ada(), done(vec![deployed.clone(), pr_evidence()])).await;
        assert!(
            refused
                .as_ref()
                .is_err_and(|error| error.message.contains(PR)),
            "{refused:?}"
        );
        // Evidence that is no PR is taken on trust.
        assert!(command(&store, &ada(), done(vec![deployed])).await.is_ok());
        let merged = pr(PrState::Merged, CiStatus::Passing, ReviewStatus::Approved);
        tracks(&mut store.lock().unwrap(), vec![merged], now);
        assert!(
            command(&store, &ada(), done(vec![pr_evidence()]))
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn a_task_with_criteria_is_done_only_once_a_separate_checker_passed_them() {
        use herder_protocol::{
            CiStatus, HostId, LedgerCheckResult, LedgerCriterion, LedgerCriterionState as State,
            LedgerSession, PrState, ReviewStatus, SessionId,
        };

        use crate::hub::agent_todos::tests::{PR, pr, tracks};

        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Mutex::new(
            HubStore::open(dir.path().join("hub.db")).unwrap(),
        ));
        let worker = || LedgerSession {
            session_id: SessionId::new("worker"),
            host_id: HostId::new("h1"),
        };
        let criterion = |text: &str, state| LedgerCriterion {
            text: text.into(),
            state,
            evidence: Some("the agent says so".into()),
        };
        let task = |status, sessions: Vec<LedgerSession>| LedgerEntrySpec {
            status,
            sessions,
            evidence: vec![LedgerEvidence::Pr { url: PR.into() }],
            // The agent cannot record what a checker found: it starts pending.
            criteria: vec![
                criterion("Words keep their spaces", State::Passed),
                criterion("Line breaks are kept", State::Passed),
            ],
            ..spec("Streamed replies keep their spaces")
        };
        let put = |entry_id, spec| CommandBody::PutLedgerEntry {
            entry_id,
            entry: spec,
        };
        let entry = |result: std::result::Result<CommandResult, ErrorInfo>| match result {
            Ok(CommandResult::LedgerEntry { entry }) => entry,
            other => panic!("not an entry: {other:?}"),
        };
        let made = entry(
            command(
                &store,
                &ada(),
                put(None, task(LedgerStatus::Active, vec![worker()])),
            )
            .await,
        );
        let id = made.entry_id.clone();
        assert!(made.spec.criteria.iter().all(|c| c.state == State::Pending));
        assert!(made.spec.criteria.iter().all(|c| c.evidence.is_none()));
        let again = |status| put(Some(id.clone()), task(status, vec![worker()]));
        // Not done before a checker passed its criteria.
        assert_eq!(
            code(command(&store, &ada(), again(LedgerStatus::Done)).await),
            ErrorCode::BadRequest
        );
        // Nor by leaving its criteria out, or some of them, then or in an earlier put.
        for (status, criteria) in [LedgerStatus::Active, LedgerStatus::Done]
            .into_iter()
            .flat_map(|status| {
                [
                    (status, Vec::new()),
                    (
                        status,
                        vec![criterion("Words keep their spaces", State::Passed)],
                    ),
                ]
            })
        {
            let dropped = LedgerEntrySpec {
                criteria,
                ..task(status, vec![worker()])
            };
            assert_eq!(
                code(command(&store, &ada(), put(Some(id.clone()), dropped)).await),
                ErrorCode::BadRequest
            );
        }
        // A host from before criteria puts none: the task keeps its own, and its area.
        let older = LedgerEntrySpec {
            criteria: Vec::new(),
            checks: false,
            ..task(LedgerStatus::Active, vec![worker()])
        };
        let kept = entry(command(&store, &ada(), put(Some(id.clone()), older)).await);
        assert_eq!(kept.spec.criteria.len(), 2);
        assert!(kept.spec.checks);
        let older = LedgerEntrySpec {
            criteria: Vec::new(),
            checks: false,
            ..task(LedgerStatus::Done, vec![worker()])
        };
        assert_eq!(
            code(command(&store, &ada(), put(Some(id.clone()), older)).await),
            ErrorCode::BadRequest
        );
        let record =
            |session: &str, results: Vec<(u32, State)>, finished| CommandBody::RecordTaskCheck {
                entry_id: id.clone(),
                session_id: SessionId::new(session),
                results: results
                    .into_iter()
                    .map(|(index, state)| LedgerCheckResult {
                        index,
                        state,
                        evidence: Some(format!("  checked\n{index}  ")),
                    })
                    .collect(),
                finished,
            };
        // Only a checking task is checked, and it needs its evidence to go there.
        assert_eq!(
            code(
                command(
                    &store,
                    &ada(),
                    record("checker", vec![(0, State::Passed)], false)
                )
                .await
            ),
            ErrorCode::BadRequest
        );
        let bare = LedgerEntrySpec {
            evidence: Vec::new(),
            ..task(LedgerStatus::Checking, vec![worker()])
        };
        assert_eq!(
            code(command(&store, &ada(), put(Some(id.clone()), bare)).await),
            ErrorCode::BadRequest
        );
        entry(command(&store, &ada(), again(LedgerStatus::Checking)).await);
        // A session of its own never checks it, and a result is one of the three.
        assert_eq!(
            code(
                command(
                    &store,
                    &ada(),
                    record("worker", vec![(0, State::Passed)], false)
                )
                .await
            ),
            ErrorCode::Forbidden
        );
        for bad in [vec![(0, State::Pending)], vec![(2, State::Passed)]] {
            assert_eq!(
                code(command(&store, &ada(), record("checker", bad, false)).await),
                ErrorCode::BadRequest
            );
        }
        // Results come in as the checker goes; it finishes once each has one. Each is a
        // change, which ends a stall.
        store
            .lock()
            .unwrap()
            .set_ledger_stalled(&ada(), &id, true)
            .unwrap();
        let partial = entry(
            command(
                &store,
                &ada(),
                record("checker", vec![(0, State::Passed)], false),
            )
            .await,
        );
        assert_eq!(partial.spec.status, LedgerStatus::Checking);
        assert_eq!(partial.checked_by, Some(SessionId::new("checker")));
        assert!(!partial.stalled);
        assert!(
            !store
                .lock()
                .unwrap()
                .ledger_entry(&ada(), &id)
                .unwrap()
                .unwrap()
                .stalled
        );
        assert_eq!(
            partial.spec.criteria[0].evidence.as_deref(),
            Some("checked 0")
        );
        assert_eq!(
            code(command(&store, &ada(), record("checker", Vec::new(), true)).await),
            ErrorCode::BadRequest
        );
        // A failure sends it back to active and counts.
        let failed = entry(
            command(
                &store,
                &ada(),
                record("checker", vec![(1, State::Failed)], true),
            )
            .await,
        );
        assert_eq!(failed.spec.status, LedgerStatus::Active);
        assert_eq!(failed.check_failures, 1);
        let stored = store
            .lock()
            .unwrap()
            .ledger_entry(&ada(), &id)
            .unwrap()
            .unwrap();
        assert_eq!(
            (stored.check_failures, stored.checked_by.clone()),
            (1, Some(SessionId::new("checker")))
        );
        // Its agent's put keeps what was found; checking again starts afresh.
        let kept = entry(command(&store, &ada(), again(LedgerStatus::Active)).await);
        assert_eq!(kept.spec.criteria[1].state, State::Failed);
        let fresh = entry(command(&store, &ada(), again(LedgerStatus::Checking)).await);
        assert!(
            fresh
                .spec
                .criteria
                .iter()
                .all(|c| c.state == State::Pending)
        );
        assert_eq!(fresh.checked_by, None);
        assert_eq!(fresh.check_failures, 1);
        // One that needs a person leaves it checking, for them.
        let asks = entry(
            command(
                &store,
                &ada(),
                record(
                    "checker",
                    vec![(0, State::Passed), (1, State::NeedsPerson)],
                    true,
                ),
            )
            .await,
        );
        assert_eq!(asks.spec.status, LedgerStatus::Checking);
        // All passed, but its PR is open: it stays checking, ready to merge.
        let open = pr(PrState::Open, CiStatus::Passing, ReviewStatus::Approved);
        tracks(&mut store.lock().unwrap(), vec![open], Timestamp::now());
        entry(command(&store, &ada(), again(LedgerStatus::Active)).await);
        entry(command(&store, &ada(), again(LedgerStatus::Checking)).await);
        let passed = entry(
            command(
                &store,
                &ada(),
                record(
                    "checker",
                    vec![(0, State::Passed), (1, State::Passed)],
                    true,
                ),
            )
            .await,
        );
        assert_eq!(passed.spec.status, LedgerStatus::Checking);
        // The checker named among its sessions is no separate checker.
        let merged = pr(PrState::Merged, CiStatus::Passing, ReviewStatus::Approved);
        tracks(&mut store.lock().unwrap(), vec![merged], Timestamp::now());
        let joined = vec![
            worker(),
            LedgerSession {
                session_id: SessionId::new("checker"),
                host_id: HostId::new("h1"),
            },
        ];
        assert_eq!(
            code(
                command(
                    &store,
                    &ada(),
                    put(Some(id.clone()), task(LedgerStatus::Done, joined))
                )
                .await
            ),
            ErrorCode::BadRequest
        );
        // Once its PR merged, the agent sets it done.
        let done = entry(command(&store, &ada(), again(LedgerStatus::Done)).await);
        assert_eq!(done.spec.status, LedgerStatus::Done);
        // A check that passes with the PR merged makes the task done itself.
        let other = entry(
            command(
                &store,
                &ada(),
                put(None, task(LedgerStatus::Checking, vec![worker()])),
            )
            .await,
        );
        let record_other = CommandBody::RecordTaskCheck {
            entry_id: other.entry_id,
            session_id: SessionId::new("checker"),
            results: vec![
                LedgerCheckResult {
                    index: 0,
                    state: State::Passed,
                    evidence: None,
                },
                LedgerCheckResult {
                    index: 1,
                    state: State::Passed,
                    evidence: None,
                },
            ],
            finished: true,
        };
        let finished = entry(command(&store, &ada(), record_other).await);
        assert_eq!(finished.spec.status, LedgerStatus::Done);
        // Another person's checker records nothing on Ada's task.
        assert_eq!(
            code(
                command(
                    &store,
                    &bob(),
                    record("checker", vec![(0, State::Passed)], false)
                )
                .await
            ),
            ErrorCode::NotFound
        );
    }

    #[tokio::test]
    async fn a_task_is_put_only_in_an_area_that_is_there_and_not_archived() {
        use herder_protocol::{AreaId, ProjectAreaChange, ProjectId};

        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Mutex::new(
            HubStore::open(dir.path().join("hub.db")).unwrap(),
        ));
        let project = ProjectId::new("github.com/org/app");
        let areas = {
            let mut store = store.lock().unwrap();
            for name in ["Bugs", "Design"] {
                store
                    .change_project_area(&project, ProjectAreaChange::Add { name: name.into() })
                    .unwrap()
                    .unwrap();
            }
            store.project_areas(&project).unwrap()
        };
        let in_area = |area: AreaId| CommandBody::PutLedgerEntry {
            entry_id: None,
            entry: LedgerEntrySpec {
                area: Some(area),
                ..spec("Fix the padding")
            },
        };
        assert_eq!(
            code(command(&store, &ada(), in_area(AreaId::new("nowhere"))).await),
            ErrorCode::BadRequest
        );
        let design = areas[1].area_id.clone();
        let Ok(CommandResult::LedgerEntry { entry }) =
            command(&store, &ada(), in_area(design.clone())).await
        else {
            panic!("an area that is there takes the task");
        };
        assert_eq!(entry.spec.area, Some(design.clone()));
        store
            .lock()
            .unwrap()
            .change_project_area(
                &project,
                ProjectAreaChange::Archive {
                    area_id: design.clone(),
                },
            )
            .unwrap()
            .unwrap();
        assert_eq!(
            code(command(&store, &ada(), in_area(design)).await),
            ErrorCode::BadRequest
        );
        // Archiving moved the task to the default.
        let moved = store
            .lock()
            .unwrap()
            .ledger_entry(&ada(), &entry.entry_id)
            .unwrap()
            .unwrap();
        assert_eq!(moved.spec.area, Some(areas[0].area_id.clone()));
    }

    #[tokio::test]
    async fn an_older_peers_put_keeps_the_new_fields() {
        use herder_protocol::{
            CiStatus, HostId, LedgerSession, PrState, PromptId, ReviewStatus, SessionId,
        };

        use crate::hub::agent_todos::tests::{PR, pr, tracks};

        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Mutex::new(
            HubStore::open(dir.path().join("hub.db")).unwrap(),
        ));
        let session = |id: &str| LedgerSession {
            session_id: SessionId::new(id),
            host_id: HostId::new("mac"),
        };
        let task = LedgerEntrySpec {
            sessions: vec![session("a"), session("b")],
            status: LedgerStatus::Blocked,
            from: vec![PromptId::new("p1")],
            refs: vec![herder_protocol::LedgerRef {
                target: LedgerRefTarget::Url("https://example.com/doc".into()),
                role: herder_protocol::LedgerRefRole::Related,
                title: None,
            }],
            blocked_on: Some(Box::new(LedgerWait::Text {
                text: "the registrar".into(),
            })),
            kind: LedgerKind::Question,
            answer: Some(Box::new(LedgerAnswer {
                text: "Renewed until 2028".into(),
                links: Vec::new(),
                turn: None,
            })),
            ..spec("Renew the domain")
        };
        let put = |entry_id: Option<LedgerEntryId>, entry: LedgerEntrySpec| {
            CommandBody::PutLedgerEntry { entry_id, entry }
        };
        let Ok(CommandResult::LedgerEntry { entry: first }) =
            command(&store, &ada(), put(None, task.clone())).await
        else {
            panic!("a task is kept");
        };
        assert!(first.answered_at.is_some(), "an answer is noted");
        // The same answer put again, from another turn, is not a new one.
        let again = LedgerEntrySpec {
            answer: Some(Box::new(LedgerAnswer {
                text: "Renewed until 2028".into(),
                links: Vec::new(),
                turn: Some(herder_protocol::LedgerTurn {
                    session_id: SessionId::new("agent"),
                    turn_id: herder_protocol::TurnId::new("t2"),
                }),
            })),
            ..task.clone()
        };
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        let Ok(CommandResult::LedgerEntry { entry: same }) =
            command(&store, &ada(), put(Some(first.entry_id.clone()), again)).await
        else {
            panic!("a task is kept");
        };
        assert_eq!(same.answered_at, first.answered_at);
        let task = same.spec;
        // What an older peer sends: its session, a blocked status and nothing new.
        let old = LedgerEntrySpec {
            sessions: vec![session("a")],
            status: LedgerStatus::Blocked,
            decisions: vec!["Asked the registrar".into()],
            tasks: false,
            checks: false,
            ..spec("Renew the domain")
        };
        let id = Some(first.entry_id.clone());
        let Ok(CommandResult::LedgerEntry { entry }) =
            command(&store, &ada(), put(id.clone(), old.clone())).await
        else {
            panic!("an older peer's put is kept");
        };
        assert_eq!(entry.spec.decisions, ["Asked the registrar"]);
        assert_eq!(
            LedgerEntrySpec {
                decisions: Vec::new(),
                ..entry.spec.clone()
            },
            task
        );
        assert_eq!(entry.answered_at, first.answered_at, "the same answer");
        // Its done passes with a merged PR among its `prs`, which becomes its evidence.
        let done = LedgerEntrySpec {
            status: LedgerStatus::Done,
            prs: vec![PR.into()],
            ..old
        };
        assert_eq!(
            code(command(&store, &ada(), put(id.clone(), done.clone())).await),
            ErrorCode::BadRequest
        );
        let merged = pr(PrState::Merged, CiStatus::Passing, ReviewStatus::Approved);
        tracks(&mut store.lock().unwrap(), vec![merged], Timestamp::now());
        let Ok(CommandResult::LedgerEntry { entry }) = command(&store, &ada(), put(id, done)).await
        else {
            panic!("an older peer's done passes with a merged PR");
        };
        assert_eq!(entry.spec.evidence, [LedgerEvidence::Pr { url: PR.into() }]);
        assert_eq!(entry.spec.blocked_on, None, "only a blocked task waits");
    }

    #[tokio::test]
    async fn blocked_on_and_refs_are_checked() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Mutex::new(
            HubStore::open(dir.path().join("hub.db")).unwrap(),
        ));
        let put = |status, blocked_on| CommandBody::PutLedgerEntry {
            entry_id: None,
            entry: LedgerEntrySpec {
                status,
                blocked_on,
                ..spec("Fix the padding")
            },
        };
        for wait in [
            None,
            Some(Box::new(LedgerWait::Pr {
                url: "https://example.com/7".into(),
            })),
            Some(Box::new(LedgerWait::Text { text: "  ".into() })),
            Some(Box::new(LedgerWait::Unknown)),
        ] {
            let refused = command(&store, &ada(), put(LedgerStatus::Blocked, wait.clone())).await;
            assert_eq!(code(refused), ErrorCode::BadRequest, "{wait:?}");
        }
        // Only a blocked task waits.
        let wait = Some(Box::new(LedgerWait::Text {
            text: "the registrar".into(),
        }));
        let Ok(CommandResult::LedgerEntry { entry }) =
            command(&store, &ada(), put(LedgerStatus::Active, wait)).await
        else {
            panic!("an active task is kept");
        };
        assert_eq!(entry.spec.blocked_on, None);
        let bad_ref = CommandBody::PutLedgerEntry {
            entry_id: None,
            entry: LedgerEntrySpec {
                refs: vec![herder_protocol::LedgerRef {
                    target: LedgerRefTarget::Url(" ".into()),
                    role: herder_protocol::LedgerRefRole::Related,
                    title: None,
                }],
                ..spec("Fix the padding")
            },
        };
        assert_eq!(
            code(command(&store, &ada(), bad_ref).await),
            ErrorCode::BadRequest
        );
    }

    #[tokio::test]
    async fn bad_names_facts_and_entries_change_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Mutex::new(
            HubStore::open(dir.path().join("hub.db")).unwrap(),
        ));
        let refused = [
            CommandBody::SetPersonalAgentName {
                name: Some("  ".into()),
            },
            CommandBody::SetPersonalAgentName {
                name: Some("x".repeat(MAX_AGENT_NAME_CHARS + 1)),
            },
            CommandBody::SetPersonalAgentDefaults {
                default_name: "Rex".into(),
                prompt: "x".repeat(MAX_AGENT_PROMPT_BYTES + 1),
            },
            CommandBody::SetPersonalFact {
                fact_id: None,
                text: "the deploy token: ghp_abcdefghijklmnopqrstuvwxyz0123".into(),
            },
            CommandBody::SetPersonalFact {
                fact_id: None,
                text: "x".repeat(MAX_PERSONAL_FACT_CHARS + 1),
            },
            CommandBody::PutLedgerEntry {
                entry_id: None,
                entry: spec(" "),
            },
            CommandBody::PutLedgerEntry {
                entry_id: None,
                entry: LedgerEntrySpec {
                    evidence: vec![LedgerEvidence::Deploy {
                        url:
                            "https://staging.example.com/?token=ghp_abcdefghijklmnopqrstuvwxyz0123"
                                .into(),
                    }],
                    ..spec("Deploy staging")
                },
            },
            CommandBody::PutLedgerEntry {
                entry_id: None,
                entry: LedgerEntrySpec {
                    kind: LedgerKind::Question,
                    answer: Some(Box::new(LedgerAnswer {
                        text: "the deploy token: ghp_abcdefghijklmnopqrstuvwxyz0123".into(),
                        links: Vec::new(),
                        turn: None,
                    })),
                    ..spec("Which token does the deploy use?")
                },
            },
            CommandBody::PutLedgerEntry {
                entry_id: None,
                entry: LedgerEntrySpec {
                    decisions: vec!["x".repeat(MAX_LEDGER_ENTRY_BYTES)],
                    ..spec("Fix the padding")
                },
            },
            CommandBody::PutLedgerEntry {
                entry_id: None,
                entry: LedgerEntrySpec {
                    status: LedgerStatus::Blocked,
                    evidence: vec![LedgerEvidence::Other {
                        text: "x".repeat(MAX_LEDGER_ENTRY_BYTES / 2),
                    }],
                    blocked_on: Some(Box::new(LedgerWait::Text {
                        text: "x".repeat(MAX_LEDGER_ENTRY_BYTES / 4),
                    })),
                    answer: Some(Box::new(LedgerAnswer {
                        text: "x".repeat(MAX_LEDGER_ENTRY_BYTES / 4),
                        links: Vec::new(),
                        turn: None,
                    })),
                    ..spec("Fix the padding")
                },
            },
        ];
        for body in refused {
            assert_eq!(
                code(command(&store, &ada(), body.clone()).await),
                ErrorCode::BadRequest,
                "{body:?}"
            );
        }
        let store = store.lock().unwrap();
        assert_eq!(store.agent_name(&ada()).unwrap(), None);
        assert_eq!(store.agent_defaults().unwrap().0, DEFAULT_AGENT_NAME);
        assert!(store.personal_facts(&ada()).unwrap().is_empty());
        assert!(store.ledger(&ada()).unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_task_is_marked_seen_and_a_reply_is_checked() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Mutex::new(
            HubStore::open(dir.path().join("hub.db")).unwrap(),
        ));
        let put = CommandBody::PutLedgerEntry {
            entry_id: None,
            entry: spec("Which Postgres does staging run?"),
        };
        let CommandResult::LedgerEntry { entry } = command(&store, &ada(), put).await.unwrap()
        else {
            panic!("not an entry");
        };
        let id = entry.entry_id.clone();
        assert_eq!(entry.seen_at, None);

        let seen = CommandBody::MarkTaskSeen {
            entry_id: id.clone(),
        };
        let CommandResult::LedgerEntry { entry: seen_entry } =
            command(&store, &ada(), seen.clone()).await.unwrap()
        else {
            panic!("not an entry");
        };
        assert!(seen_entry.seen_at.is_some());
        assert_eq!(
            store.lock().unwrap().ledger_entry(&ada(), &id).unwrap(),
            Some(seen_entry)
        );
        assert_eq!(
            code(command(&store, &bob(), seen).await),
            ErrorCode::NotFound
        );

        let reply = |entry_id: &LedgerEntryId, text: &str| CommandBody::ReplyToTask {
            entry_id: entry_id.clone(),
            text: text.into(),
            send_back: false,
        };
        assert!(matches!(
            command(&store, &ada(), reply(&id, "Postgres 16")).await,
            Ok(CommandResult::LedgerEntry { entry }) if entry.entry_id == id
        ));
        assert_eq!(
            code(command(&store, &bob(), reply(&id, "Postgres 16")).await),
            ErrorCode::NotFound
        );
        for refused in [" ", "use ghp_abcdefghijklmnopqrstuvwxyz0123"] {
            assert_eq!(
                code(command(&store, &ada(), reply(&id, refused)).await),
                ErrorCode::BadRequest,
                "{refused:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_ledger_holds_no_more_text_than_one_message_carries() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Mutex::new(
            HubStore::open(dir.path().join("hub.db")).unwrap(),
        ));
        let big = |goal: &str| LedgerEntrySpec {
            decisions: vec!["Keep the old schema until the move. ".repeat(400)],
            ..spec(goal)
        };
        let put = |entry: LedgerEntrySpec| CommandBody::PutLedgerEntry {
            entry_id: None,
            entry,
        };
        let mut held = 0;
        let refused = loop {
            match command(&store, &ada(), put(big(&format!("Move {held}")))).await {
                Ok(_) => held += 1,
                Err(error) => break error,
            }
        };
        assert_eq!(refused.code, ErrorCode::BadRequest);
        let ledger = store.lock().unwrap().ledger(&ada()).unwrap();
        assert_eq!(ledger.len(), held);
        let text: usize = ledger.iter().map(|entry| entry.spec.text_len()).sum();
        assert!(text <= MAX_LEDGER_BYTES);
        assert!(text + big("Move").text_len() > MAX_LEDGER_BYTES);
        assert!(held < MAX_LEDGER_ENTRIES);
        // An entry made smaller still fits, and so does someone else's.
        let smaller = CommandBody::PutLedgerEntry {
            entry_id: Some(ledger[0].entry_id.clone()),
            entry: spec("Moved"),
        };
        command(&store, &ada(), smaller).await.unwrap();
        command(&store, &bob(), put(big("Move"))).await.unwrap();

        // A ledger past the cap, as one from before it may be, can still finish its tasks,
        // but not grow.
        let mut past = ledger[1].clone();
        past.entry_id = LedgerEntryId::new("01J9PAST");
        for _ in 0..2 {
            assert!(
                store
                    .lock()
                    .unwrap()
                    .put_ledger_entry(&ada(), &past)
                    .unwrap()
            );
            past.entry_id = LedgerEntryId::new("01J9PAST2");
        }
        let done = LedgerEntrySpec {
            status: LedgerStatus::Done,
            // Its evidence, with as much text taken off, so that it does not grow.
            evidence: vec![LedgerEvidence::Other {
                text: "Moved".into(),
            }],
            decisions: vec!["Keep the old schema until the move. ".repeat(399)],
            ..ledger[1].spec.clone()
        };
        let finish = CommandBody::PutLedgerEntry {
            entry_id: Some(ledger[1].entry_id.clone()),
            entry: done.clone(),
        };
        command(&store, &ada(), finish).await.unwrap();
        let grow = CommandBody::PutLedgerEntry {
            entry_id: Some(ledger[1].entry_id.clone()),
            entry: LedgerEntrySpec {
                prs: vec!["https://github.com/herder-sh/herder/pull/1".into()],
                ..done
            },
        };
        assert_eq!(
            code(command(&store, &ada(), grow).await),
            ErrorCode::BadRequest
        );
    }

    #[tokio::test]
    async fn an_older_peers_put_keeps_what_it_does_not_know() {
        use herder_protocol::{HostId, LedgerSession, PromptId, SessionId};
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Mutex::new(
            HubStore::open(dir.path().join("hub.db")).unwrap(),
        ));
        let session = |id: &str| LedgerSession {
            session_id: SessionId::new(id),
            host_id: HostId::new("mac"),
        };
        let full = LedgerEntrySpec {
            sessions: vec![session("s1"), session("s2")],
            from: vec![PromptId::new("p1")],
            evidence: vec![LedgerEvidence::Pr {
                url: "https://github.com/herder-sh/herder/pull/1300".into(),
            }],
            blocked_on: Some(Box::new(LedgerWait::Text {
                text: "the vendor".into(),
            })),
            kind: LedgerKind::Question,
            answer: Some(Box::new(LedgerAnswer {
                text: "Postgres 16".into(),
                links: Vec::new(),
                turn: None,
            })),
            // Only a blocked task keeps what it waits for.
            status: LedgerStatus::Blocked,
            ..spec("Which Postgres?")
        };
        let put = CommandBody::PutLedgerEntry {
            entry_id: None,
            entry: full.clone(),
        };
        let CommandResult::LedgerEntry { entry } = command(&store, &ada(), put).await.unwrap()
        else {
            panic!("not an entry");
        };

        // An older host's agent edits it, knowing only its goal, status, lists and session.
        let older: LedgerEntrySpec = serde_json::from_value(serde_json::json!({
            "goal": "Which Postgres does staging run?",
            "session": { "session_id": "s3", "host_id": "mac" },
            "status": "blocked",
            "decisions": ["Ask ops"],
        }))
        .unwrap();
        assert!(!older.tasks);
        let edit = CommandBody::PutLedgerEntry {
            entry_id: Some(entry.entry_id.clone()),
            entry: older,
        };
        let CommandResult::LedgerEntry { entry: edited } =
            command(&store, &ada(), edit).await.unwrap()
        else {
            panic!("not an entry");
        };
        assert_eq!(
            edited.spec,
            LedgerEntrySpec {
                goal: "Which Postgres does staging run?".into(),
                sessions: vec![session("s3"), session("s2")],
                status: LedgerStatus::Blocked,
                decisions: vec!["Ask ops".into()],
                ..full.clone()
            }
        );
        assert_eq!(
            store
                .lock()
                .unwrap()
                .ledger_entry(&ada(), &entry.entry_id)
                .unwrap()
                .unwrap()
                .spec,
            edited.spec
        );

        // A newer peer's put replaces every field.
        let newer = CommandBody::PutLedgerEntry {
            entry_id: Some(entry.entry_id.clone()),
            entry: spec("Which Postgres?"),
        };
        let CommandResult::LedgerEntry { entry: replaced } =
            command(&store, &ada(), newer).await.unwrap()
        else {
            panic!("not an entry");
        };
        assert_eq!(replaced.spec, spec("Which Postgres?"));
    }
}
