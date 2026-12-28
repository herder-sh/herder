//! Fixtures for the personal agent's state on the hub (P39.5).

use herder_protocol::*;

fn at(rfc3339: &str) -> Timestamp {
    rfc3339.parse().unwrap()
}

fn entry_id() -> LedgerEntryId {
    LedgerEntryId::new("01J9ENTRY")
}

fn spec(status: LedgerStatus) -> LedgerEntrySpec {
    LedgerEntrySpec {
        goal: "Fix the padding on the session list".into(),
        sessions: vec![
            LedgerSession {
                session_id: SessionId::new("01J9SESSION"),
                host_id: HostId::new("01J9HOST"),
            },
            LedgerSession {
                session_id: SessionId::new("01J9REVIEW"),
                host_id: HostId::new("01J9LINUX"),
            },
        ],
        status,
        decisions: vec!["Use the system inset, not a fixed 16 points".into()],
        prs: vec!["https://github.com/herder-sh/herder/pull/1300".into()],
        open_questions: vec!["Should the iPad layout match?".into()],
        from: vec![PromptId::new("01J9PROMPT1"), PromptId::new("01J9PROMPT2")],
        refs: vec![
            LedgerRef {
                target: LedgerRefTarget::Task(basecamp()),
                role: LedgerRefRole::Completes,
                title: Some("Padding on the session list".into()),
            },
            LedgerRef {
                target: LedgerRefTarget::Task(jira()),
                role: LedgerRefRole::Related,
                title: None,
            },
            LedgerRef {
                target: LedgerRefTarget::Url("https://example.com/design".into()),
                role: LedgerRefRole::Related,
                title: None,
            },
        ],
        evidence: vec![LedgerEvidence::Pr {
            url: "https://github.com/herder-sh/herder/pull/1300".into(),
        }],
        blocked_on: Some(Box::new(LedgerWait::Session {
            session_id: SessionId::new("01J9REVIEW"),
            host_id: HostId::new("01J9LINUX"),
        })),
        kind: LedgerKind::Work,
        answer: None,
        tasks: true,
        checks: true,
        criteria: Vec::new(),
        area: None,
    }
}

fn basecamp() -> TaskRef {
    TaskRef {
        tracker: Tracker::Basecamp,
        task_id: "3".into(),
        url: "https://3.basecamp.com/1/buckets/2/todos/3".into(),
    }
}

fn jira() -> TaskRef {
    TaskRef {
        tracker: Tracker::Jira,
        task_id: "HER-12".into(),
        url: "https://example.atlassian.net/browse/HER-12".into(),
    }
}

fn entry(status: LedgerStatus) -> LedgerEntry {
    LedgerEntry {
        entry_id: entry_id(),
        spec: spec(status),
        created_at: at("2027-01-15T08:00:00Z"),
        updated_at: at("2027-01-15T09:30:00Z"),
        stalled: false,
        write_backs: Vec::new(),
        answered_at: None,
        seen_at: None,
        checked_by: None,
        check_failures: 0,
    }
}

/// A done task the hub wrote back, and a stalled one.
fn written() -> Vec<LedgerEntry> {
    vec![
        LedgerEntry {
            write_backs: vec![
                LedgerWriteBack {
                    task: basecamp(),
                    state: LedgerWriteBackState::Made {
                        at: at("2027-01-15T10:00:00Z"),
                    },
                },
                LedgerWriteBack {
                    task: TaskRef {
                        task_id: "4".into(),
                        url: "https://3.basecamp.com/1/buckets/2/todos/4".into(),
                        ..basecamp()
                    },
                    state: LedgerWriteBackState::Pending,
                },
                LedgerWriteBack {
                    task: jira(),
                    state: LedgerWriteBackState::Failed {
                        reason: "Jira has no single done transition for HER-12".into(),
                    },
                },
            ],
            ..entry(LedgerStatus::Done)
        },
        LedgerEntry {
            stalled: true,
            ..entry(LedgerStatus::Active)
        },
        LedgerEntry {
            spec: question(),
            answered_at: Some(at("2027-01-15T10:00:00Z")),
            seen_at: Some(at("2027-01-15T09:00:00Z")),
            ..entry(LedgerStatus::Done)
        },
        LedgerEntry {
            spec: checked(),
            checked_by: Some(SessionId::new("01J9CHECKER")),
            check_failures: 1,
            ..entry(LedgerStatus::Checking)
        },
    ]
}

/// A task in an area, with its criteria as a checker found them.
fn checked() -> LedgerEntrySpec {
    LedgerEntrySpec {
        criteria: vec![
            LedgerCriterion {
                text: "Words keep their spaces in streamed replies".into(),
                state: LedgerCriterionState::Passed,
                evidence: Some("Test streaming_keeps_spaces passed".into()),
            },
            LedgerCriterion {
                text: "Line breaks in a reply are kept".into(),
                state: LedgerCriterionState::Failed,
                evidence: Some("A 3-paragraph reply came out as one".into()),
            },
            LedgerCriterion {
                text: "The reply reads well".into(),
                state: LedgerCriterionState::NeedsPerson,
                evidence: None,
            },
            LedgerCriterion {
                text: "Replies that don't stream look the same".into(),
                state: LedgerCriterionState::Pending,
                evidence: None,
            },
        ],
        area: Some(AreaId::new("01J9AREA")),
        // The wire never says `checking` as a status, which it reads but sends as `active`
        // with `checking` set; a decision names it so that the schema's value has a fixture.
        decisions: vec!["checking".into()],
        ..spec(LedgerStatus::Checking)
    }
}

/// A question the person asked, answered.
fn question() -> LedgerEntrySpec {
    LedgerEntrySpec {
        goal: "Which Postgres version does staging run?".into(),
        status: LedgerStatus::Done,
        kind: LedgerKind::Question,
        from: vec![PromptId::new("01J9PROMPT3")],
        evidence: vec![
            LedgerEvidence::Answer {
                text: "Postgres 16.4".into(),
            },
            LedgerEvidence::Deploy {
                url: "https://staging.example.com".into(),
            },
            LedgerEvidence::Other {
                text: "Checked with psql".into(),
            },
        ],
        answer: Some(Box::new(LedgerAnswer {
            text: "Staging runs Postgres 16.4.".into(),
            links: vec!["https://staging.example.com/status".into()],
            turn: Some(LedgerTurn {
                session_id: SessionId::new("01J9AGENT"),
                turn_id: TurnId::new("01J9TURN"),
            }),
        })),
        ..bare_spec()
    }
}

fn bare_spec() -> LedgerEntrySpec {
    LedgerEntrySpec {
        goal: "Find out why the nightly run failed".into(),
        sessions: Vec::new(),
        status: LedgerStatus::Active,
        decisions: Vec::new(),
        prs: Vec::new(),
        open_questions: Vec::new(),
        from: Vec::new(),
        refs: Vec::new(),
        evidence: Vec::new(),
        blocked_on: None,
        kind: LedgerKind::Work,
        answer: None,
        tasks: true,
        checks: true,
        criteria: Vec::new(),
        area: None,
    }
}

fn fact() -> PersonalFact {
    PersonalFact {
        id: FactId::new("01J9FACT"),
        text: "Prefers one PR per issue, squash-merged".into(),
        learned_at: at("2027-01-15T08:00:00Z"),
    }
}

fn agent(named: bool) -> PersonalAgent {
    PersonalAgent {
        enabled: named,
        name: if named { "Rex" } else { DEFAULT_AGENT_NAME }.into(),
        named,
        default_name: DEFAULT_AGENT_NAME.into(),
        prompt: if named {
            "Answer in British English.".into()
        } else {
            String::new()
        },
        session: named.then(|| LedgerSession {
            session_id: SessionId::new("01J9AGENT"),
            host_id: HostId::new("01J9HOST"),
        }),
        waiting: (!named).then(|| "no machine marked 24/7 is online".into()),
    }
}

const STATUSES: [LedgerStatus; 6] = [
    LedgerStatus::Open,
    LedgerStatus::Active,
    LedgerStatus::Checking,
    LedgerStatus::Blocked,
    LedgerStatus::Done,
    LedgerStatus::Dropped,
];

/// Every wait, on to-dos of their own.
fn waiting() -> Vec<LedgerEntrySpec> {
    [
        LedgerWait::Question {
            session_id: SessionId::new("01J9AGENT"),
            question_id: QuestionId::new("question-1"),
        },
        LedgerWait::Pr {
            url: "https://github.com/herder-sh/herder/pull/1300".into(),
        },
        LedgerWait::Text {
            text: "the vendor's reply".into(),
        },
    ]
    .into_iter()
    .map(|wait| LedgerEntrySpec {
        status: LedgerStatus::Blocked,
        blocked_on: Some(Box::new(wait)),
        kind: LedgerKind::Work,
        answer: None,
        tasks: true,
        checks: true,
        ..bare_spec()
    })
    .collect()
}

/// The commands a host carries, as their own type.
fn carried() -> Vec<PersonalAgentCommandBody> {
    let mut carried: Vec<PersonalAgentCommandBody> = STATUSES
        .into_iter()
        .map(|status| PersonalAgentCommandBody::PutLedgerEntry {
            entry_id: Some(entry_id()),
            entry: spec(status),
        })
        .chain(
            waiting()
                .into_iter()
                .map(|entry| PersonalAgentCommandBody::PutLedgerEntry {
                    entry_id: None,
                    entry,
                }),
        )
        .collect();
    carried.extend([
        PersonalAgentCommandBody::GetPersonalAgent,
        PersonalAgentCommandBody::SetPersonalAgentName {
            name: Some("Rex".into()),
        },
        PersonalAgentCommandBody::SetPersonalAgentName { name: None },
        PersonalAgentCommandBody::ListLedger,
        PersonalAgentCommandBody::PutLedgerEntry {
            entry_id: None,
            entry: bare_spec(),
        },
        PersonalAgentCommandBody::DeleteLedgerEntry {
            entry_id: entry_id(),
        },
        PersonalAgentCommandBody::PutLedgerEntry {
            entry_id: None,
            entry: question(),
        },
        PersonalAgentCommandBody::MarkTaskSeen {
            entry_id: entry_id(),
        },
        PersonalAgentCommandBody::ReplyToTask {
            entry_id: entry_id(),
            text: "Yes, ship it on Friday".into(),
            send_back: false,
        },
        PersonalAgentCommandBody::ReplyToTask {
            entry_id: entry_id(),
            text: "The padding is still 12 pt".into(),
            send_back: true,
        },
        PersonalAgentCommandBody::PutLedgerEntry {
            entry_id: Some(entry_id()),
            entry: checked(),
        },
        PersonalAgentCommandBody::RecordTaskCheck {
            entry_id: entry_id(),
            session_id: SessionId::new("01J9CHECKER"),
            results: vec![
                LedgerCheckResult {
                    index: 0,
                    state: LedgerCriterionState::Passed,
                    evidence: Some("Test streaming_keeps_spaces passed".into()),
                },
                LedgerCheckResult {
                    index: 1,
                    state: LedgerCriterionState::Failed,
                    evidence: None,
                },
                LedgerCheckResult {
                    index: 2,
                    state: LedgerCriterionState::NeedsPerson,
                    evidence: None,
                },
            ],
            finished: true,
        },
        PersonalAgentCommandBody::RecordTaskCheck {
            entry_id: entry_id(),
            session_id: SessionId::new("01J9CHECKER"),
            results: Vec::new(),
            finished: false,
        },
        PersonalAgentCommandBody::GetPersonalMemory,
        PersonalAgentCommandBody::SetPersonalFact {
            fact_id: Some(FactId::new("01J9FACT")),
            text: "Prefers squash merges".into(),
        },
        PersonalAgentCommandBody::SetPersonalFact {
            fact_id: None,
            text: "Works from Vilnius".into(),
        },
        PersonalAgentCommandBody::DeletePersonalFact {
            fact_id: FactId::new("01J9FACT"),
        },
    ]);
    carried
}

pub fn commands() -> Vec<CommandBody> {
    let mut commands: Vec<CommandBody> = carried().into_iter().map(CommandBody::from).collect();
    commands.extend([
        CommandBody::SetPersonalAgentDefaults {
            default_name: "Collie".into(),
            prompt: "Answer in British English.".into(),
        },
        CommandBody::SetPersonalAgentDefaults {
            default_name: "Rex".into(),
            prompt: String::new(),
        },
        CommandBody::SetPersonalAgentEnabled { enabled: true },
        CommandBody::SetPersonalAgentEnabled { enabled: false },
    ]);
    commands
}

pub fn results() -> Vec<CommandResult> {
    vec![
        CommandResult::PersonalAgent {
            agent: agent(false),
        },
        CommandResult::PersonalAgent { agent: agent(true) },
        CommandResult::Ledger {
            entries: STATUSES.into_iter().map(entry).collect(),
        },
        CommandResult::Ledger {
            entries: Vec::new(),
        },
        CommandResult::Ledger { entries: written() },
        CommandResult::Ledger {
            entries: waiting()
                .into_iter()
                .map(|spec| LedgerEntry {
                    spec,
                    ..entry(LedgerStatus::Blocked)
                })
                .collect(),
        },
        CommandResult::LedgerEntry {
            entry: LedgerEntry {
                spec: bare_spec(),
                ..entry(LedgerStatus::Active)
            },
        },
        CommandResult::PersonalMemory {
            facts: vec![fact()],
        },
        CommandResult::PersonalMemory { facts: Vec::new() },
    ]
}

pub fn host() -> Vec<HostMessage> {
    carried()
        .into_iter()
        .map(|command| {
            HostMessage::PersonalAgentCommand(PersonalAgentCommand {
                request_id: 9,
                person: PersonId::new("4f1c2b0e-0000-4000-8000-000000000002"),
                command,
            })
        })
        .chain(
            [
                TaskReplyOutcome::Taken { answered: true },
                TaskReplyOutcome::Taken { answered: false },
                TaskReplyOutcome::Refused {
                    reason: "the agent's session is not on this machine any more".into(),
                },
            ]
            .map(|outcome| {
                HostMessage::TaskReplyResult(TaskReplyResult {
                    request_id: 12,
                    outcome,
                })
            }),
        )
        .collect()
}

fn task_reply(question_id: Option<QuestionId>) -> TaskReply {
    TaskReply {
        request_id: 12,
        person: PersonId::new("4f1c2b0e-0000-4000-8000-000000000002"),
        session_id: SessionId::new("01J9AGENT"),
        entry_id: entry_id(),
        text: "Postgres 16, as on production".into(),
        question_id,
        prompt_id: PromptId::new("01J9REPLY"),
    }
}

pub fn hub() -> Vec<HubMessage> {
    let mut outcomes: Vec<PersonalAgentOutcome> = results()
        .into_iter()
        .chain([CommandResult::Applied])
        .map(|result| PersonalAgentOutcome::from_result(result).unwrap())
        .collect();
    outcomes.push(PersonalAgentOutcome::Rejected {
        error: ErrorInfo {
            code: ErrorCode::NotFound,
            message: "your ledger has no entry 01J9ENTRY".into(),
        },
    });
    let withdrawals = [
        ResolvedRequests::Request {
            request: NoteRequest::Question {
                question_id: QuestionId::new("q-1"),
            },
        },
        ResolvedRequests::Turn { ended_seq: 41 },
    ]
    .map(|resolved| {
        HubMessage::WithdrawNote(NoteWithdrawal {
            session_id: SessionId::new("01J9AGENT"),
            sender_session_id: SessionId::new("01J9PADDING"),
            resolved,
        })
    });
    outcomes
        .into_iter()
        .map(|outcome| {
            HubMessage::PersonalAgentCommandResult(PersonalAgentCommandResult {
                request_id: 9,
                outcome,
            })
        })
        .chain(withdrawals)
        .chain([
            HubMessage::TaskReply(task_reply(Some(QuestionId::new("toolu_01")))),
            HubMessage::TaskReply(task_reply(None)),
        ])
        .chain([HubMessage::NamePersonalAgent(PersonalAgentNamed {
            session_id: SessionId::new("01J9AGENT"),
            name: "Juniper".into(),
        })])
        .collect()
}

#[test]
fn a_reply_to_a_task_goes_to_the_agents_host_and_back() {
    let reply = serde_json::to_value(HubMessage::TaskReply(task_reply(None))).unwrap();
    assert_eq!(
        reply,
        serde_json::json!({
            "type": "task_reply",
            "request_id": 12,
            "person": "4f1c2b0e-0000-4000-8000-000000000002",
            "session_id": "01J9AGENT",
            "entry_id": "01J9ENTRY",
            "text": "Postgres 16, as on production",
            "prompt_id": "01J9REPLY",
        })
    );
    let answer = HubMessage::TaskReply(task_reply(Some(QuestionId::new("toolu_01"))));
    let wire = serde_json::to_value(&answer).unwrap();
    assert_eq!(wire["question_id"], "toolu_01");
    assert_eq!(serde_json::from_value::<HubMessage>(wire).unwrap(), answer);

    let taken = HostMessage::TaskReplyResult(TaskReplyResult {
        request_id: 12,
        outcome: TaskReplyOutcome::Taken { answered: false },
    });
    let wire = serde_json::to_value(&taken).unwrap();
    assert_eq!(
        wire,
        serde_json::json!({
            "type": "task_reply_result",
            "request_id": 12,
            "outcome": { "outcome": "taken" },
        })
    );
    assert_eq!(serde_json::from_value::<HostMessage>(wire).unwrap(), taken);
    // An outcome newer than this build does not fail the message.
    let later = serde_json::json!({
        "type": "task_reply_result",
        "request_id": 12,
        "outcome": { "outcome": "deferred", "until": "2027-01-15T10:00:00Z" },
    });
    assert_eq!(
        serde_json::from_value::<HostMessage>(later).unwrap(),
        HostMessage::TaskReplyResult(TaskReplyResult {
            request_id: 12,
            outcome: TaskReplyOutcome::Unknown,
        })
    );
}

#[test]
fn a_peer_from_before_task_replies_skips_them() {
    // The message enums as a build from before P43.1 has them: other types and `Unknown`.
    #[derive(Debug, PartialEq, serde::Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum OlderMessage {
        AgentPrompt(Box<AgentPrompt>),
        #[serde(other)]
        Unknown,
    }
    let reply = serde_json::to_string(&HubMessage::TaskReply(task_reply(None))).unwrap();
    assert_eq!(
        serde_json::from_str::<OlderMessage>(&reply).unwrap(),
        OlderMessage::Unknown
    );
    let result = serde_json::to_string(&HostMessage::TaskReplyResult(TaskReplyResult {
        request_id: 12,
        outcome: TaskReplyOutcome::Refused {
            reason: "no agent".into(),
        },
    }))
    .unwrap();
    assert_eq!(
        serde_json::from_str::<OlderMessage>(&result).unwrap(),
        OlderMessage::Unknown
    );
}

#[test]
fn a_carried_command_is_the_client_command_of_its_name() {
    for carried in carried() {
        let client = CommandBody::from(carried.clone());
        assert_eq!(
            serde_json::to_value(&carried).unwrap(),
            serde_json::to_value(&client).unwrap()
        );
    }
    for result in results().into_iter().chain([CommandResult::Applied]) {
        let outcome = PersonalAgentOutcome::from_result(result.clone()).unwrap();
        assert_eq!(outcome.into_result(), Ok(result));
    }
    assert_eq!(
        PersonalAgentOutcome::from_result(CommandResult::Schedules {
            schedules: Vec::new(),
        }),
        None
    );
}

#[test]
fn a_ledger_entry_is_flat_on_the_wire() {
    let value = serde_json::to_value(entry(LedgerStatus::Blocked)).unwrap();
    assert_eq!(value["entry_id"], "01J9ENTRY");
    assert_eq!(value["status"], "blocked");
    assert_eq!(
        value["session"],
        serde_json::json!({ "session_id": "01J9SESSION", "host_id": "01J9HOST" })
    );
    let bare = serde_json::to_value(bare_spec()).unwrap();
    assert_eq!(
        bare,
        serde_json::json!({
            "goal": "Find out why the nightly run failed",
            "status": "active",
            "kind": "work",
            "tasks": true,
            "checks": true,
        })
    );
    let unnamed = serde_json::to_value(agent(false)).unwrap();
    assert_eq!(
        unnamed,
        serde_json::json!({
            "name": "Collie",
            "default_name": "Collie",
            "waiting": "no machine marked 24/7 is online",
        })
    );
    let running = serde_json::to_value(agent(true)).unwrap();
    assert_eq!(
        running["session"],
        serde_json::json!({ "session_id": "01J9AGENT", "host_id": "01J9HOST" })
    );
}

#[test]
fn a_to_do_carries_its_first_session_and_open_status_for_older_peers() {
    let value = serde_json::to_value(spec(LedgerStatus::Open)).unwrap();
    assert_eq!(
        value,
        serde_json::json!({
            "goal": "Fix the padding on the session list",
            "session": { "session_id": "01J9SESSION", "host_id": "01J9HOST" },
            "sessions": [
                { "session_id": "01J9SESSION", "host_id": "01J9HOST" },
                { "session_id": "01J9REVIEW", "host_id": "01J9LINUX" },
            ],
            "status": "active",
            "open": true,
            "decisions": ["Use the system inset, not a fixed 16 points"],
            "prs": ["https://github.com/herder-sh/herder/pull/1300"],
            "open_questions": ["Should the iPad layout match?"],
            "from": ["01J9PROMPT1", "01J9PROMPT2"],
            "refs": [
                {
                    "task": {
                        "tracker": "basecamp",
                        "task_id": "3",
                        "url": "https://3.basecamp.com/1/buckets/2/todos/3",
                    },
                    "role": "completes",
                    "title": "Padding on the session list",
                },
                {
                    "task": {
                        "tracker": "jira",
                        "task_id": "HER-12",
                        "url": "https://example.atlassian.net/browse/HER-12",
                    },
                    "role": "related",
                },
                { "url": "https://example.com/design", "role": "related" },
            ],
            "evidence": [{ "kind": "pr", "url": "https://github.com/herder-sh/herder/pull/1300" }],
            "blocked_on": { "kind": "session", "session_id": "01J9REVIEW", "host_id": "01J9LINUX" },
            "kind": "work",
            "tasks": true,
            "checks": true,
        })
    );
    for status in STATUSES {
        let spec = spec(status);
        let back: LedgerEntrySpec =
            serde_json::from_value(serde_json::to_value(&spec).unwrap()).unwrap();
        assert_eq!(back, spec);
    }
    // A peer that names the status outright is read too.
    let named: LedgerEntrySpec =
        serde_json::from_value(serde_json::json!({ "goal": "Dark mode", "status": "open" }))
            .unwrap();
    assert_eq!(named.status, LedgerStatus::Open);
}

/// A ledger entry as hosts and apps from before P43.1 know it.
#[derive(Debug, PartialEq, serde::Deserialize)]
struct OlderEntry {
    goal: String,
    #[serde(default)]
    session: Option<LedgerSession>,
    status: OlderStatus,
    #[serde(default)]
    decisions: Vec<String>,
}

#[derive(Debug, PartialEq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum OlderStatus {
    Active,
    Blocked,
    Done,
    Dropped,
}

#[test]
fn an_older_peer_reads_a_to_do_as_the_entry_it_knows() {
    let older: OlderEntry =
        serde_json::from_value(serde_json::to_value(spec(LedgerStatus::Open)).unwrap()).unwrap();
    assert_eq!(
        older,
        OlderEntry {
            goal: "Fix the padding on the session list".into(),
            session: Some(LedgerSession {
                session_id: SessionId::new("01J9SESSION"),
                host_id: HostId::new("01J9HOST"),
            }),
            status: OlderStatus::Active,
            decisions: vec!["Use the system inset, not a fixed 16 points".into()],
        },
        "an open to-do is active to an older peer, and its main session is its session"
    );
    for (status, older) in [
        (LedgerStatus::Blocked, OlderStatus::Blocked),
        (LedgerStatus::Done, OlderStatus::Done),
        (LedgerStatus::Dropped, OlderStatus::Dropped),
    ] {
        let value = serde_json::to_value(spec(status)).unwrap();
        assert_eq!(
            serde_json::from_value::<OlderEntry>(value).unwrap().status,
            older
        );
    }
}

#[test]
fn an_entry_from_an_older_peer_has_its_session_first_and_nothing_new() {
    let older = serde_json::json!({
        "goal": "Fix the padding on the session list",
        "session": { "session_id": "01J9SESSION", "host_id": "01J9HOST" },
        "status": "blocked",
        "decisions": ["Use the system inset"],
    });
    let spec: LedgerEntrySpec = serde_json::from_value(older).unwrap();
    assert_eq!(
        spec,
        LedgerEntrySpec {
            goal: "Fix the padding on the session list".into(),
            sessions: vec![LedgerSession {
                session_id: SessionId::new("01J9SESSION"),
                host_id: HostId::new("01J9HOST"),
            }],
            status: LedgerStatus::Blocked,
            decisions: vec!["Use the system inset".into()],
            prs: Vec::new(),
            open_questions: Vec::new(),
            from: Vec::new(),
            refs: Vec::new(),
            evidence: Vec::new(),
            blocked_on: None,
            kind: LedgerKind::Work,
            answer: None,
            tasks: false,
            checks: false,
            criteria: Vec::new(),
            area: None,
        }
    );
    // `sessions` wins over `session` when both are there.
    let both: LedgerEntrySpec = serde_json::from_value(serde_json::json!({
        "goal": "Review",
        "session": { "session_id": "01J9OLD", "host_id": "01J9HOST" },
        "sessions": [{ "session_id": "01J9NEW", "host_id": "01J9HOST" }],
        "status": "active",
    }))
    .unwrap();
    assert_eq!(both.sessions[0].session_id, SessionId::new("01J9NEW"));
    assert_eq!(both.sessions.len(), 1);
}

#[test]
fn the_hubs_state_of_a_task_is_beside_what_the_agent_writes() {
    let [done, stalled, answered, checked] = written().try_into().unwrap();
    assert_eq!(
        serde_json::to_value(&checked).unwrap()["checked_by"],
        "01J9CHECKER"
    );
    let value = serde_json::to_value(&done).unwrap();
    assert_eq!(
        value["write_backs"],
        serde_json::json!([
            {
                "task": {
                    "tracker": "basecamp",
                    "task_id": "3",
                    "url": "https://3.basecamp.com/1/buckets/2/todos/3",
                },
                "state": "made",
                "at": "2027-01-15T10:00:00Z",
            },
            {
                "task": {
                    "tracker": "basecamp",
                    "task_id": "4",
                    "url": "https://3.basecamp.com/1/buckets/2/todos/4",
                },
                "state": "pending",
            },
            {
                "task": {
                    "tracker": "jira",
                    "task_id": "HER-12",
                    "url": "https://example.atlassian.net/browse/HER-12",
                },
                "state": "failed",
                "reason": "Jira has no single done transition for HER-12",
            },
        ])
    );
    assert_eq!(value.get("stalled"), None);
    assert_eq!(serde_json::to_value(&stalled).unwrap()["stalled"], true);
    assert!(answered.unread(), "answered after it was last seen");
    let answer = serde_json::to_value(&answered).unwrap();
    assert_eq!(answer["answered_at"], "2027-01-15T10:00:00Z");
    assert_eq!(answer["seen_at"], "2027-01-15T09:00:00Z");
    assert_eq!(
        answer["answer"],
        serde_json::json!({
            "text": "Staging runs Postgres 16.4.",
            "links": ["https://staging.example.com/status"],
            "turn": { "session_id": "01J9AGENT", "turn_id": "01J9TURN" },
        })
    );
    let seen = LedgerEntry {
        seen_at: Some(at("2027-01-15T11:00:00Z")),
        ..answered.clone()
    };
    assert!(!seen.unread());
    assert!(
        !LedgerEntry {
            answered_at: None,
            ..answered.clone()
        }
        .unread()
    );
    // An answer the hub has not timed yet is unread until it is seen.
    assert!(
        LedgerEntry {
            answered_at: None,
            seen_at: None,
            ..answered
        }
        .unread()
    );
    // An entry from a hub before P43.1 has none of it.
    let mut older = serde_json::to_value(entry(LedgerStatus::Active)).unwrap();
    older.as_object_mut().unwrap().remove("sessions");
    let read: LedgerEntry = serde_json::from_value(older).unwrap();
    assert!(!read.stalled && read.write_backs.is_empty());
    assert!(read.answered_at.is_none() && read.seen_at.is_none() && !read.unread());
}

#[test]
fn an_entrys_text_counts_every_text_id_and_item() {
    let spec = spec(LedgerStatus::Blocked);
    let items = [
        "Use the system inset, not a fixed 16 points",
        "https://github.com/herder-sh/herder/pull/1300",
        "Should the iPad layout match?",
        "01J9SESSION01J9HOST",
        "01J9REVIEW01J9LINUX",
        "01J9PROMPT1",
        "01J9PROMPT2",
        "3https://3.basecamp.com/1/buckets/2/todos/3Padding on the session list",
        "HER-12https://example.atlassian.net/browse/HER-12",
        "https://example.com/design",
        "https://github.com/herder-sh/herder/pull/1300",
    ];
    let expected = "Fix the padding on the session list".len()
        + items.iter().map(|text| text.len() + 1).sum::<usize>()
        + "01J9REVIEW01J9LINUX".len();
    assert_eq!(spec.text_len(), expected);
    // Empty items still count, so no list grows without bound.
    let empty = LedgerEntrySpec {
        refs: vec![
            LedgerRef {
                target: LedgerRefTarget::Url(String::new()),
                role: LedgerRefRole::Related,
                title: None,
            };
            MAX_LEDGER_ENTRY_BYTES
        ],
        ..bare_spec()
    };
    assert!(empty.text_len() > MAX_LEDGER_ENTRY_BYTES);
}

#[test]
fn a_to_do_waits_for_a_session_a_question_a_pr_or_anything_else() {
    let waits = [
        (
            LedgerWait::Question {
                session_id: SessionId::new("01J9AGENT"),
                question_id: QuestionId::new("question-1"),
            },
            serde_json::json!({
                "kind": "question",
                "session_id": "01J9AGENT",
                "question_id": "question-1"
            }),
        ),
        (
            LedgerWait::Pr {
                url: "https://github.com/herder-sh/herder/pull/1300".into(),
            },
            serde_json::json!({ "kind": "pr", "url": "https://github.com/herder-sh/herder/pull/1300" }),
        ),
        (
            LedgerWait::Text {
                text: "the vendor's reply".into(),
            },
            serde_json::json!({ "kind": "text", "text": "the vendor's reply" }),
        ),
    ];
    for (wait, json) in waits {
        assert_eq!(serde_json::to_value(&wait).unwrap(), json);
        assert_eq!(serde_json::from_value::<LedgerWait>(json).unwrap(), wait);
    }
    let newer: LedgerWait =
        serde_json::from_value(serde_json::json!({ "kind": "deploy", "env": "prod" })).unwrap();
    assert_eq!(newer, LedgerWait::Unknown);
    // Every session numbers its questions from `question-1`, so an id alone names none.
    let unowned = serde_json::json!({ "kind": "question", "question_id": "question-1" });
    assert!(serde_json::from_value::<LedgerWait>(unowned).is_err());
    let text = LedgerEntrySpec {
        blocked_on: Some(Box::new(LedgerWait::Text {
            text: "x".repeat(10),
        })),
        kind: LedgerKind::Work,
        answer: None,
        tasks: true,
        checks: true,
        ..bare_spec()
    };
    assert_eq!(text.text_len(), bare_spec().text_len() + 10);
}

#[test]
fn a_ref_without_a_role_is_related() {
    let r: LedgerRef =
        serde_json::from_value(serde_json::json!({ "url": "https://example.com/design" })).unwrap();
    assert_eq!(r.role, LedgerRefRole::Related);
    assert_eq!(
        r.target,
        LedgerRefTarget::Url("https://example.com/design".into())
    );
}

#[test]
fn a_put_from_an_older_peer_is_marked_as_one() {
    let older: LedgerEntrySpec = serde_json::from_value(serde_json::json!({
        "goal": "Fix the padding",
        "status": "active",
    }))
    .unwrap();
    assert!(!older.tasks);
    assert_eq!(older.kind, LedgerKind::Work);
    let newer = serde_json::to_value(LedgerEntrySpec {
        tasks: false,
        checks: false,
        ..bare_spec()
    })
    .unwrap();
    assert_eq!(
        newer["tasks"], true,
        "this build always says it knows tasks"
    );
}

#[test]
fn an_answer_counts_toward_the_text_cap() {
    let with = question();
    let without = LedgerEntrySpec {
        answer: None,
        ..question()
    };
    assert_eq!(
        with.text_len() - without.text_len(),
        "Staging runs Postgres 16.4.".len()
            + "https://staging.example.com/status".len()
            + 1
            + "01J9AGENT01J9TURN".len()
    );
}

#[test]
fn values_newer_than_this_build_do_not_fail_the_entry() {
    let newer: LedgerEntrySpec = serde_json::from_value(serde_json::json!({
        "goal": "Fix the padding",
        "status": "active",
        "kind": "chore",
        "refs": [
            { "url": "https://example.com/design", "role": "owns" },
            { "task": { "tracker": "linear", "task_id": "ENG-4", "url": "https://linear.app/x" } },
            { "gitlab": "x/y!4" },
        ],
        "evidence": [{ "kind": "screenshot", "url": "https://example.com/s.png" }],
        "blocked_on": { "kind": "deploy_window", "at": "friday" },
        "tasks": true,
    }))
    .unwrap();
    assert_eq!(newer.kind, LedgerKind::Work);
    assert_eq!(
        newer.refs,
        [LedgerRef {
            target: LedgerRefTarget::Url("https://example.com/design".into()),
            role: LedgerRefRole::Related,
            title: None,
        }],
        "a role it does not know is related, and a ref it cannot read is left out"
    );
    assert_eq!(newer.evidence, [LedgerEvidence::Unknown]);
    assert_eq!(newer.blocked_on.as_deref(), Some(&LedgerWait::Unknown));
}

#[test]
fn an_agent_that_copies_an_entry_and_changes_it_is_read_as_it_meant() {
    // It copied an open task, with its wire-only `open` and `session`, set it done and
    // emptied its sessions.
    let copied: LedgerEntrySpec = serde_json::from_value(serde_json::json!({
        "goal": "Fix the padding",
        "session": { "session_id": "01J9SESSION", "host_id": "01J9HOST" },
        "status": "done",
        "open": true,
        "tasks": true,
    }))
    .unwrap();
    assert_eq!(copied.status, LedgerStatus::Done);
    assert!(copied.sessions.is_empty());
}

#[test]
fn a_write_back_newer_than_this_build_is_left_out() {
    let mut value = serde_json::to_value(&written()[0]).unwrap();
    value["write_backs"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "task": { "tracker": "linear", "task_id": "ENG-4", "url": "https://linear.app/x" },
            "state": "skipped",
        }));
    let read: LedgerEntry = serde_json::from_value(value).unwrap();
    assert_eq!(read, written()[0]);
}

#[test]
fn a_checking_task_is_active_to_an_older_peer() {
    let value = serde_json::to_value(checked()).unwrap();
    assert_eq!(value["status"], "active");
    assert_eq!(value["checking"], true);
    assert!(value.get("open").is_none());
    let older: OlderEntry = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(older.status, OlderStatus::Active);
    // A newer peer reads it back as checking, with its criteria and area.
    let back: LedgerEntrySpec = serde_json::from_value(value).unwrap();
    assert_eq!(back, checked());
    // A peer that names the status outright is read too, and `checking` counts only with
    // `active`: an agent that copies a checking task and sets it done leaves it behind.
    let named: LedgerEntrySpec =
        serde_json::from_value(serde_json::json!({ "goal": "Dark mode", "status": "checking" }))
            .unwrap();
    assert_eq!(named.status, LedgerStatus::Checking);
    let copied: LedgerEntrySpec = serde_json::from_value(
        serde_json::json!({ "goal": "Dark mode", "status": "done", "checking": true }),
    )
    .unwrap();
    assert_eq!(copied.status, LedgerStatus::Done);
}

#[test]
fn an_older_payload_has_no_criteria_no_area_and_no_check() {
    let older: LedgerEntry = serde_json::from_value(serde_json::json!({
        "entry_id": "01J9ENTRY",
        "goal": "Fix the padding",
        "status": "active",
        "created_at": "2027-01-15T08:00:00Z",
        "updated_at": "2027-01-15T09:30:00Z",
    }))
    .unwrap();
    assert!(older.spec.criteria.is_empty());
    assert_eq!(older.spec.area, None);
    assert_eq!(older.checked_by, None);
    assert_eq!(older.check_failures, 0);
    // Its put is marked as one from before criteria, whose own the hub keeps.
    assert!(!older.spec.checks);
    // And none of it goes on the wire while empty, so an older peer sees what it knows.
    let value = serde_json::to_value(&older).unwrap();
    for field in [
        "criteria",
        "area",
        "checked_by",
        "check_failures",
        "checking",
    ] {
        assert!(value.get(field).is_none(), "{field}");
    }
    let task: TrackerTask = serde_json::from_value(serde_json::json!({
        "tracker": "basecamp",
        "task_id": "3",
        "url": "https://3.basecamp.com/1/buckets/2/todos/3",
        "title": "Fix the login screen",
        "tracker_project": "42",
        "tracker_project_name": "herder",
        "section": "assigned_to_me",
        "state": "new",
    }))
    .unwrap();
    assert_eq!(task.area_id, None);
    let reply: CommandBody = serde_json::from_value(serde_json::json!({
        "type": "reply_to_task",
        "entry_id": "01J9ENTRY",
        "text": "Ship it",
    }))
    .unwrap();
    assert!(matches!(
        reply,
        CommandBody::ReplyToTask {
            send_back: false,
            ..
        }
    ));
}

#[test]
fn a_criterion_state_or_area_link_newer_than_this_build_is_read_safely() {
    let newer: LedgerEntrySpec = serde_json::from_value(serde_json::json!({
        "goal": "Fix the padding",
        "status": "active",
        "criteria": [
            { "text": "Padding is 16 pt", "state": "flaky", "evidence": "3 of 5 runs" },
            { "text": "No layout jump" },
        ],
        "tasks": true,
    }))
    .unwrap();
    assert_eq!(
        newer
            .criteria
            .iter()
            .map(|criterion| criterion.state)
            .collect::<Vec<_>>(),
        [LedgerCriterionState::Pending, LedgerCriterionState::Pending],
        "an unknown state never counts as passed"
    );
    let area: ProjectArea = serde_json::from_value(serde_json::json!({
        "area_id": "01J9AREA",
        "name": "Design",
        "links": [
            { "kind": "linear_team", "id": "ENG" },
            { "kind": "jira_label", "name": "design" },
        ],
    }))
    .unwrap();
    assert_eq!(
        area.links,
        [AreaLink::JiraLabel {
            name: "design".into()
        }]
    );
    assert!(!area.default && !area.archived);
}
