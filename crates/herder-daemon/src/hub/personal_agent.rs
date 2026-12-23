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
    CommandBody, CommandResult, ErrorCode, ErrorInfo, FactId, LedgerEntry, LedgerEntryId,
    LedgerEntrySpec, LedgerEvidence, LedgerWait, MAX_AGENT_NAME_CHARS, MAX_AGENT_PROMPT_BYTES,
    MAX_LEDGER_BYTES, MAX_LEDGER_ENTRIES, MAX_LEDGER_ENTRY_BYTES, MAX_PERSONAL_FACT_CHARS,
    MAX_PERSONAL_FACTS, PersonId, PersonalAgent, PersonalAgentCommand, PersonalAgentCommandResult,
    PersonalAgentOutcome, PersonalFact, Timestamp, UserId,
};
use tracing::warn;

use super::store::Result;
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
    let PersonalAgentCommand {
        request_id,
        person,
        command,
    } = command;
    let command = CommandBody::from(command);
    let result = match super::schedule_commands::authorize_carried(
        shared,
        owners,
        &person,
        &command,
        "personal agent commands",
    ) {
        Ok(user_id) => shared.fleet.personal_agent_command(&user_id, command).await,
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
        CommandBody::ReplyToTask { entry_id, text } => {
            let text = text.trim().to_owned();
            if text.is_empty() {
                return Err(bad_request("a reply cannot be empty".into()));
            }
            if looks_secret(&text) {
                return Err(no_secrets());
            }
            run(store, move |store| {
                Ok(if store.ledger_entry(&person, &entry_id)?.is_none() {
                    Err(no_entry(&entry_id))
                } else {
                    // P43.2 carries it to the agent.
                    Err(ErrorInfo {
                        code: ErrorCode::Unsupported,
                        message: "this hub does not carry replies to tasks yet: reply in the \
                                  agent's chat"
                            .into(),
                    })
                })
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
    let entry = match entry_id {
        Some(entry_id) => {
            let Some(old) = store.ledger_entry(person, &entry_id)? else {
                return Ok(Err(no_entry(&entry_id)));
            };
            let spec = if spec.tasks {
                spec
            } else {
                let merged = from_older_peer(spec, &old.spec);
                // What it kept counts toward the cap too.
                if merged.text_len() > MAX_LEDGER_ENTRY_BYTES {
                    return Ok(Err(too_long(merged.text_len())));
                }
                merged
            };
            LedgerEntry {
                spec,
                updated_at: now,
                ..old
            }
        }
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
            }
        }
    };
    // A put that does not grow the ledger is kept even past the cap, so that a ledger from
    // before it can still be finished and trimmed.
    let lens = store.ledger_text_lens(person)?;
    let before: usize = lens.iter().map(|(_, len)| len).sum();
    let old = lens
        .iter()
        .find(|(id, _)| *id == entry.entry_id)
        .map_or(0, |(_, len)| *len);
    let after = before - old + entry.spec.text_len();
    if after > MAX_LEDGER_BYTES && after > before {
        return Ok(Err(bad_request(format!(
            "the ledger is full: its entries hold {} KiB of text at most. Delete finished or \
             dropped ones first",
            MAX_LEDGER_BYTES / 1024
        ))));
    }
    if !store.put_ledger_entry(person, &entry)? {
        return Ok(Err(no_entry(&entry.entry_id)));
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
        tasks: true,
        ..put
    }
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

/// `spec` with its goal on one line, within [`MAX_LEDGER_ENTRY_BYTES`].
fn ledger_spec(mut spec: LedgerEntrySpec) -> std::result::Result<LedgerEntrySpec, ErrorInfo> {
    spec.goal = one_line(&spec.goal);
    if spec.goal.is_empty() {
        return Err(bad_request("a ledger entry's goal cannot be empty".into()));
    }
    if shown_text(&spec).any(looks_secret) {
        return Err(no_secrets());
    }
    let bytes = spec.text_len();
    if bytes > MAX_LEDGER_ENTRY_BYTES {
        return Err(too_long(bytes));
    }
    Ok(spec)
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
    async fn a_task_is_marked_seen_and_a_reply_waits_for_p43_2() {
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
        };
        assert_eq!(
            code(command(&store, &ada(), reply(&id, "Postgres 16")).await),
            ErrorCode::Unsupported
        );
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
