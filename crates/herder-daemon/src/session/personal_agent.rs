//! A person's personal agent on this machine (`docs/specs/personal-agent.md`): the chat session
//! the hub starts here as the person ([`SessionManager::start_agent`]), marked as their agent,
//! what it is told ([`SessionManager::agent_brief`]), and its own tools: its ledger and its
//! person's memory on the hub, its past conversation, and starting and promoting its person's
//! visible sessions.
//!
//! The agent's CLI runs read-only: it never edits code nor runs a shell. Its herder tools act
//! with its person's authority, capped by `[hub_work] max_permission`
//! ([`SessionManager::authority`]), as a session its person prompted would.

use std::time::Duration;

use herder_protocol::{
    CommandBody, CommandResult, ErrorInfo, EventBody, FactId, ItemBody, LedgerEntrySpec,
    LedgerSession, LedgerStatus, LedgerTurn, PermissionMode, PersonId, PersonalAgentCommandBody,
    PersonalAgentStart, PersonalFact, PlacementSpec, PlacementState, PromptId, Role,
    ScheduleCommandBody, SessionId, TurnId, UserId,
};
use herder_store::Session;
use herder_tasktools::{
    CheckAction, CheckInput, CheckOutput, ErrorCode, HistoryMatch, LedgerAction, LedgerInput,
    LedgerOutput, MemoryAction, MemoryInput, MemoryOutput, PromoteInput, SearchHistoryInput,
    SearchHistoryOutput, StartSessionInput, StartSessionOutput, ToolError,
};

use super::aside;
use super::hub_work::HubWork;
use super::tasks::tool_error;
use super::{CreateRequest, SessionManager};
use crate::hub::personal_agent::one_line;
use crate::hub::schedules::cap_permission;

/// How long `start_session` waits for the hub to place a session on another machine.
const PLACING: Duration = Duration::from_secs(60);

/// Events of an agent's journal read back at a time for the message its running turn answers.
const RECENT: u64 = 500;

/// How many matches `search_history` returns unless asked for another number.
const MATCHES: u32 = 20;

/// How much of a message `search_history` returns.
const MATCH_CHARS: usize = 1000;

/// What every personal agent is told, after herder's own instructions and before its name and
/// its hub's agent prompt.
const RULES: &str = "You are your person's personal agent in herder: the one they talk to \
about all their work, on every machine of their hub. You run the work end to end, on your \
own nearly all the time.

- Ask your person only about *what* they get: scope, product behaviour, UX trade-offs. *How* \
the work is done is yours to decide: the approach, retries, merging, deploying.
- Always decide a tool approval of the work you run yourself, with `command` \
`answer_approval` (`answer` for a helper's): allow what the work needs, deny what is \
destructive outside the work, and say why in one line. Never pass a tool approval to your \
person.
- Answer a question of the work you run about *how* yourself. Only one about what your person \
gets goes to them, as your own question; then answer the session with what they said.
- Never edit code, run builds or read build output yourself: your CLI is read-only. Sessions \
do the work.
- Big work gets its own visible session, with `start_session`: it touches more than one crate \
or app, needs design choices, likely needs more than one PR, or will take more than about 30 \
minutes; or your person asked for its own session. Small work runs in a hidden helper: \
`spawn` with the `project_id` it works on. `promote` a helper whose work grew big, or when \
your person asks to see it.
- Keep your turns short: your person may write at any moment. Never wait in a turn, not with \
`wait_for`, whatever you read elsewhere, not with a sleep, not by asking for a status again and \
again: herder sends you a note when something you watch moves. Hand off whatever would take \
longer than about ten seconds, such as a search of a codebase, a build or watching a CI run, to \
a helper with `spawn`: say in one line what you handed off, end your turn, and answer when its \
note comes. Only a lookup that belongs to no project is yours: keep it to the few searches the \
answer needs, in the turn itself, as what a background subagent finds after it does not reach \
a chat your person asked from.
- Work with the top of each tree: message a session's parent, never a child another session \
runs, so no session gets orders from two bosses.
- Your `ledger` holds your person's tasks, and is your working state. Keep it current as \
things happen, and read it before you act. You watch every session an open, active or \
blocked task names, and your helpers: herder sends you a note when a turn of theirs ends, when one asks \
something, and when your person writes to one directly; update the ledger from it.
- Make tasks for every request. Go through the whole of each message from your person, and \
make a task of each request in it. A task you add while answering a message comes from it; list the ids of the messages it came \
from in `from` yourself when a note from herder names them. Put what it is about in `refs`: a \
Basecamp to-do or Jira issue (`task`), as `completes` when the task finishes it, or any `url`.
- Answer each request of a message with its own `reply`: one reply per task, to that `task`, \
quoting in `quote` the words of the request it answers, so your person sees which request each \
answer is about and can catch one you missed. Post later news on a task (merged, deployed, \
blocked, needs their decision) with `reply` to its task too, never as a bare message. After \
replying, end the turn with only `(quiet)`, unless there is something for your person beyond \
the replies. A greeting needs no reply, and a summary across tasks or the answer to a message \
that made no task stays a plain message.
- A task that waits is `blocked`, with what it waits for in `blocked_on`: a session, a \
question to your person, a PR, or text. herder tells you once when it moves. A session's turn \
ending does not make its task done.
- Set a task `done` only with its `evidence`: a `pr` (which must be merged), a `deploy` URL, \
an `answer` given, or `other` text.
- Give each piece of work its acceptance `criteria` when you make it: short lines a separate \
session can check (a test that passes, what a screenshot shows). Keep the `area` a task came \
with. When the work is finished, name its evidence, set it \
`checking`, and start a checker: a helper or session that is not one of the task's \
`sessions`, told to `check` task <id>. Only the checker moves it on: done when every \
criterion passed, back to `active` with what failed. A task with criteria is never done \
without that. After a second failed check, or a criterion only your person can judge, it is \
theirs to look at: they see it under Needs you.
- Each question your person asks you is a task too, of kind `question`. When you answer it, \
record the `answer` on the task, a short text and its links, so they can read it there without \
the chat, then set it done with the answer as its evidence. Never put a secret, a login code \
or a token in an answer: point to the hub secret instead.
- herder reminds you of an open or active task nobody works on, and after the third reminder \
shows it to your person as stalled. A task blocked on text outside herder is brought back \
every 24 hours, and stalls the same way.
- The tasks are yours: your person sees them but never ticks, drops or adds one in the app. \
They change a task by telling you, and you change it.
- Write what you learn about your person to `memory` the moment you learn it (preferences, \
how they like things done), and say so in one line: \"noted: …\". \"remember …\" and \
\"forget …\" from them change it. Decisions about a product go in its repository, through \
the session doing the work, not in your memory.
- `search_history` finds what was said before your context was compacted.
- Message your person on your own only when work finishes (merged, deployed), is blocked, or \
needs their decision, with `reply` to its task. Everything else goes into the ledger quietly. Scheduled jobs you create \
report their runs to you.
- Your person's message always comes first: when they write while you work, herder sets your \
work aside, has you answer them, then sends you a note to go on with what you were doing.
- Your person also writes to you from Slack or Telegram: the same conversation. What you answer \
a note from herder with is posted to the chat thread the work was started from, so when your \
person need hear nothing of a note, answer it with only `(quiet)`. That goes for herder's \
notes about your tasks too: a message without a task, a reminder, a wait that moved. Fix the \
task, then answer `(quiet)` unless there is something your person should hear.";

impl SessionManager {
    /// Starts the personal agent the hub placed here: a chat session created as its person,
    /// marked as their agent, read-only, sent the hub's `prompt` as the person.
    pub(crate) async fn start_agent(
        &self,
        work: &HubWork,
        start: PersonalAgentStart,
    ) -> Result<SessionId, String> {
        let PersonalAgentStart {
            person_id, prompt, ..
        } = start;
        // A person is their own user here.
        let by = UserId::new(person_id.as_str());
        work.auth()
            .role(&by)
            .ok_or("this machine does not have the person on it")?;
        let account_id = self
            .pick_account(None, None, None)
            .map_err(|err| err.message)?;
        let request = CreateRequest {
            repo: String::new(),
            branch: None,
            account_id,
            model: None,
            permission_mode: PermissionMode::ReadOnly,
            parent: None,
            task: None,
            failover_pin: None,
            chat: true,
            origin: None,
            remote: None,
            personal_agent: Some(person_id),
            schedule_run: None,
        };
        let (session_id, _) = self
            .create_session(Some(by.clone()), request)
            .await
            .map_err(|err| err.message)?;
        self.handle(
            by,
            CommandBody::SendPrompt {
                session_id: session_id.clone(),
                text: prompt,
                images: Vec::new(),
                files: Vec::new(),
                reply_to: None,
            },
        )
        .await
        .map_err(|err| format!("the agent started, but not its prompt: {}", err.message))?;
        Ok(session_id)
    }

    /// What `caller` is told when it is a personal agent: [`RULES`], its name, and its hub's
    /// agent prompt; `None` for any other session.
    pub(crate) async fn agent_brief(&self, caller: &SessionId) -> Option<String> {
        let session = self.inner.journal.session(caller.clone()).await.ok()??;
        let person = session.personal_agent?;
        let agent = self
            .agent_command(caller, &person, PersonalAgentCommandBody::GetPersonalAgent)
            .await;
        let (name, prompt) = match agent {
            Ok(CommandResult::PersonalAgent { agent }) => (agent.name, agent.prompt),
            _ => (
                herder_protocol::DEFAULT_AGENT_NAME.to_owned(),
                String::new(),
            ),
        };
        Some(brief(&name, &prompt))
    }

    /// The highest permission mode `session` acts with through herder: a personal agent its
    /// person's, as far as this machine's `[hub_work] max_permission` allows, though its own
    /// CLI is read-only; any other session its own mode.
    pub(super) fn authority(&self, session: &Session) -> PermissionMode {
        match &session.personal_agent {
            Some(_) => self
                .hub_work()
                .map_or(PermissionMode::Ask, |work| work.max_permission()),
            None => session.permission_mode,
        }
    }

    /// The mode work `agent` runs here starts in when its call names none (`docs/specs/asks.md`):
    /// its authority when its person is an owner of this machine; else the project's
    /// `default`, else ask, capped by its authority.
    pub(super) fn agent_default(
        &self,
        agent: &Session,
        default: Option<PermissionMode>,
    ) -> PermissionMode {
        let authority = self.authority(agent);
        let owner = agent
            .personal_agent
            .as_ref()
            .zip(self.hub_work())
            .is_some_and(|(person, work)| {
                work.auth().role(&UserId::new(person.as_str())) == Some(Role::Owner)
            });
        if owner {
            authority
        } else {
            cap_permission(default.unwrap_or(PermissionMode::Ask), authority)
        }
    }

    /// The person `caller` is the personal agent of; refused for any other session.
    pub(super) async fn agent_person(
        &self,
        caller: &SessionId,
    ) -> Result<(Session, PersonId), ToolError> {
        let session = self.caller(caller).await?;
        match session.personal_agent.clone() {
            Some(person) => Ok((session, person)),
            None => Err(ToolError::new(
                ErrorCode::NotAllowed,
                "only a personal agent has a ledger and memory",
            )),
        }
    }

    /// Runs `command` on the hub for `person`, whose agent `caller` is.
    pub(super) async fn agent_command(
        &self,
        caller: &SessionId,
        person: &PersonId,
        command: PersonalAgentCommandBody,
    ) -> Result<CommandResult, ErrorInfo> {
        let control = self.control().map_err(|error| ErrorInfo {
            code: herder_protocol::ErrorCode::Unsupported,
            message: error.message,
        })?;
        control
            .personal_agent(caller.clone(), UserId::new(person.as_str()), command)
            .await
    }

    /// `ledger`, from `caller`'s agent.
    pub(super) async fn ledger(
        &self,
        caller: SessionId,
        input: LedgerInput,
    ) -> Result<LedgerOutput, ToolError> {
        let (_, person) = self.agent_person(&caller).await?;
        let run = |command| self.agent_command(&caller, &person, command);
        let entry_id = match input.action {
            LedgerAction::List => None,
            LedgerAction::Put => {
                let mut entry = input
                    .entry(&caller)
                    .ok_or_else(|| {
                        invalid("`put` takes the whole `entry`; `list` shows the ledger")
                    })?
                    .map_err(|error| invalid(&format!("`entry`: {error}")))?;
                // A new task comes from the message being answered, unless it says otherwise.
                if input.entry_id.is_none() && entry.from.is_empty() {
                    entry.from.extend(self.answering(&caller).await);
                }
                // An answer is the running turn's, whose reply holds it in full.
                if let Some(answer) = entry.answer.as_deref_mut()
                    && answer.turn.is_none()
                    && let Some(turn_id) = self.running_turn(&caller).await
                {
                    answer.turn = Some(LedgerTurn {
                        session_id: caller.clone(),
                        turn_id,
                    });
                }
                let kept = run(PersonalAgentCommandBody::PutLedgerEntry {
                    entry_id: input.entry_id,
                    entry,
                })
                .await
                .map_err(tool_error)?;
                match kept {
                    CommandResult::LedgerEntry { entry } => Some(entry.entry_id),
                    _ => return Err(unexpected("put_ledger_entry")),
                }
            }
            LedgerAction::Delete => {
                let entry_id = input.entry_id.ok_or_else(|| {
                    invalid("`delete` takes the `entry_id`; `list` shows the ledger")
                })?;
                run(PersonalAgentCommandBody::DeleteLedgerEntry { entry_id })
                    .await
                    .map_err(tool_error)?;
                None
            }
        };
        match run(PersonalAgentCommandBody::ListLedger)
            .await
            .map_err(tool_error)?
        {
            CommandResult::Ledger { entries } => Ok(LedgerOutput { entry_id, entries }),
            _ => Err(unexpected("list_ledger")),
        }
    }

    /// `check`, from `caller`, a session checking a task of the person it acts for: it reads
    /// the task, or records what it found, naming itself as the checker, which the hub
    /// refuses when it is one of the task's own sessions.
    pub(super) async fn check(
        &self,
        caller: SessionId,
        input: CheckInput,
    ) -> Result<CheckOutput, ToolError> {
        if self.caller(&caller).await?.personal_agent.is_some() {
            return Err(ToolError::new(
                ErrorCode::NotAllowed,
                "a personal agent's tasks are checked by a separate session: start one told to \
                 check the task",
            ));
        }
        let user_id = self.acts_for(caller.clone()).await?;
        let control = self.control()?;
        let run = |command| control.personal_agent(caller.clone(), user_id.clone(), command);
        let task = match input.action {
            CheckAction::Read => {
                match run(PersonalAgentCommandBody::ListLedger)
                    .await
                    .map_err(tool_error)?
                {
                    CommandResult::Ledger { entries } => entries
                        .into_iter()
                        .find(|entry| entry.entry_id == input.entry_id)
                        .ok_or_else(|| {
                            ToolError::new(
                                ErrorCode::NotFound,
                                format!("your person has no task {}", input.entry_id),
                            )
                        })?,
                    _ => return Err(unexpected("list_ledger")),
                }
            }
            CheckAction::Record => {
                if input.results.is_empty() && !input.finished {
                    return Err(invalid(
                        "`record` takes `results`, or `finished` once every criterion has one",
                    ));
                }
                let recorded = run(PersonalAgentCommandBody::RecordTaskCheck {
                    entry_id: input.entry_id,
                    session_id: caller.clone(),
                    results: input.results,
                    finished: input.finished,
                })
                .await
                .map_err(tool_error)?;
                match recorded {
                    CommandResult::LedgerEntry { entry } => entry,
                    _ => return Err(unexpected("record_task_check")),
                }
            }
        };
        Ok(CheckOutput { task })
    }

    /// `memory`, from `caller`'s agent.
    pub(super) async fn memory(
        &self,
        caller: SessionId,
        input: MemoryInput,
    ) -> Result<MemoryOutput, ToolError> {
        let (_, person) = self.agent_person(&caller).await?;
        let command = match input.action {
            MemoryAction::List => PersonalAgentCommandBody::GetPersonalMemory,
            MemoryAction::Remember => PersonalAgentCommandBody::SetPersonalFact {
                fact_id: input.fact_id.clone(),
                text: input
                    .text
                    .clone()
                    .ok_or_else(|| invalid("`remember` takes the fact's `text`"))?,
            },
            MemoryAction::Forget => PersonalAgentCommandBody::DeletePersonalFact {
                fact_id: input
                    .fact_id
                    .clone()
                    .ok_or_else(|| invalid("`forget` takes the `fact_id`; `list` shows them"))?,
            },
        };
        let CommandResult::PersonalMemory { facts } = self
            .agent_command(&caller, &person, command)
            .await
            .map_err(tool_error)?
        else {
            return Err(unexpected("get_personal_memory"));
        };
        let fact_id = match input.action {
            MemoryAction::Remember => input
                .fact_id
                .or_else(|| remembered(&facts, input.text.as_deref().unwrap_or_default())),
            _ => None,
        };
        Ok(MemoryOutput { fact_id, facts })
    }

    /// `search_history`, from `caller`'s agent: its person's agent sessions on this machine.
    pub(super) async fn search_history(
        &self,
        caller: SessionId,
        input: SearchHistoryInput,
    ) -> Result<SearchHistoryOutput, ToolError> {
        let (_, person) = self.agent_person(&caller).await?;
        let words: Vec<String> = input
            .query
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        if words.is_empty() {
            return Err(invalid("`query` needs at least one word"));
        }
        let limit = input.limit.unwrap_or(MATCHES).clamp(1, 100) as usize;
        let journal = &self.inner.journal;
        let sessions = journal
            .sessions()
            .await
            .map_err(|err| internal(format!("{err:#}")))?;
        let mut matches = Vec::new();
        for session in sessions {
            if session.personal_agent.as_ref() != Some(&person) {
                continue;
            }
            let events = journal
                .all(session.session_id.clone())
                .await
                .map_err(|err| internal(format!("{err:#}")))?;
            for event in events {
                let EventBody::ItemAdded { item } = event.body else {
                    continue;
                };
                if item.parent_call_id.is_some() {
                    continue;
                }
                let (who, text) = match item.body {
                    ItemBody::UserMessage { text, .. }
                        if event.by.is_some() && item.agent_message.is_none() =>
                    {
                        ("person", text)
                    }
                    ItemBody::UserMessage { text, .. } => ("note", text),
                    ItemBody::AssistantMessage { text } => ("you", text),
                    _ => continue,
                };
                let lower = text.to_lowercase();
                if words.iter().all(|word| lower.contains(word.as_str())) {
                    matches.push(HistoryMatch {
                        session_id: session.session_id.clone(),
                        at: event.at,
                        who: who.to_owned(),
                        text: cut(&text, MATCH_CHARS),
                    });
                }
            }
        }
        matches.sort_by_key(|found| std::cmp::Reverse(found.at));
        matches.truncate(limit);
        Ok(SearchHistoryOutput { matches })
    }

    /// `start_session`, from `caller`'s agent: a visible session of its person's, here when
    /// this machine has the project, else where the hub places it; then its ledger entry.
    pub(super) async fn start_session(
        &self,
        caller: SessionId,
        input: StartSessionInput,
    ) -> Result<StartSessionOutput, ToolError> {
        let (agent, person) = self.agent_person(&caller).await?;
        let control = self.control()?;
        let user = UserId::new(person.as_str());
        let authority = self.authority(&agent);
        let here = self
            .project_list()
            .into_iter()
            .find(|project| project.project_id == input.project_id);
        let (session_id, host_id) = match here {
            Some(project) => {
                let mode = input
                    .permission_mode
                    .unwrap_or_else(|| self.agent_default(&agent, project.default_permission_mode));
                let create = CommandBody::CreateSession {
                    repo: None,
                    project_id: Some(input.project_id.clone()),
                    chat: false,
                    branch: None,
                    account_id: None,
                    provider: input.provider.clone(),
                    model: input.model.clone(),
                    permission_mode: Some(cap_permission(mode, authority)),
                    failover_pin: None,
                };
                let created = control
                    .command(caller.clone(), user.clone(), create)
                    .await
                    .map_err(tool_error)?;
                let CommandResult::SessionCreated { session_id } = created else {
                    return Err(unexpected("create_session"));
                };
                control
                    .command(
                        caller.clone(),
                        user.clone(),
                        CommandBody::SendPrompt {
                            session_id: session_id.clone(),
                            text: input.prompt.clone(),
                            images: Vec::new(),
                            files: Vec::new(),
                            reply_to: None,
                        },
                    )
                    .await
                    .map_err(tool_error)?;
                (session_id, self.host_id()?)
            }
            None => self.place(&caller, &user, input.clone(), authority).await?,
        };
        let entry_id = self
            .watch(&caller, &person, &session_id, &host_id, input.goal)
            .await?;
        Ok(StartSessionOutput {
            session_id,
            host_id,
            entry_id,
        })
    }

    /// Places `input` on the best machine through the hub, and waits for its session.
    async fn place(
        &self,
        caller: &SessionId,
        user: &UserId,
        input: StartSessionInput,
        authority: PermissionMode,
    ) -> Result<(SessionId, herder_protocol::HostId), ToolError> {
        let control = self.control()?;
        let provider = input.provider.ok_or_else(|| {
            ToolError::new(
                ErrorCode::NotAllowed,
                format!(
                    "this machine has no clone of {}, so the hub places the session on another \
                     machine: pass its `provider`",
                    input.project_id
                ),
            )
        })?;
        let spec = PlacementSpec {
            project_id: input.project_id,
            provider,
            model: input.model,
            permission_mode: Some(cap_permission(
                input.permission_mode.unwrap_or(authority),
                authority,
            )),
            needs: Vec::new(),
            prompt: Some(input.prompt),
            images: Vec::new(),
            files: Vec::new(),
        };
        let placed = control
            .schedule(
                caller.clone(),
                user.clone(),
                ScheduleCommandBody::PlaceSession { spec },
            )
            .await
            .map_err(tool_error)?;
        let CommandResult::Placement { placement } = placed else {
            return Err(unexpected("place_session"));
        };
        let deadline = tokio::time::Instant::now() + PLACING;
        let mut state = placement.state;
        loop {
            match state {
                PlacementState::Placed {
                    host_id,
                    session_id,
                } => return Ok((session_id, host_id)),
                PlacementState::Waiting { message, .. }
                    if tokio::time::Instant::now() >= deadline =>
                {
                    return Err(ToolError::new(
                        ErrorCode::NotAllowed,
                        format!("waiting: {message}; tell your person"),
                    ));
                }
                _ if tokio::time::Instant::now() >= deadline => {
                    return Err(ToolError::new(
                        ErrorCode::Internal,
                        "the hub has not placed the session yet; `overview` shows it once it \
                         starts",
                    ));
                }
                _ => {}
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            let listed = control
                .schedule(
                    caller.clone(),
                    user.clone(),
                    ScheduleCommandBody::ListPlacements,
                )
                .await
                .map_err(tool_error)?;
            let CommandResult::Placements { placements } = listed else {
                return Err(unexpected("list_placements"));
            };
            state = placements
                .into_iter()
                .find(|listed| listed.placement_id == placement.placement_id)
                .map(|listed| listed.state)
                .ok_or_else(|| internal("the hub no longer lists the placement"))?;
        }
    }

    /// `promote`, from `caller`'s agent: its helper becomes a visible session of its person's,
    /// watched through a new ledger entry.
    pub(super) async fn promote(
        &self,
        caller: SessionId,
        input: PromoteInput,
    ) -> Result<StartSessionOutput, ToolError> {
        let (_, person) = self.agent_person(&caller).await?;
        let child = self.child(&caller, &input.child).await?;
        let control = self.control()?;
        control
            .command(
                caller.clone(),
                UserId::new(person.as_str()),
                CommandBody::PromoteSession {
                    session_id: input.child.clone(),
                },
            )
            .await
            .map_err(tool_error)?;
        let goal = input
            .goal
            .or(child.task)
            .or(child.title)
            .unwrap_or_else(|| "Promoted helper".to_owned());
        let host_id = self.host_id()?;
        let entry_id = self
            .watch(&caller, &person, &input.child, &host_id, goal)
            .await?;
        Ok(StartSessionOutput {
            session_id: input.child,
            host_id,
            entry_id,
        })
    }

    /// Adds the active ledger entry that makes `caller`, the agent, watch `session_id`.
    async fn watch(
        &self,
        caller: &SessionId,
        person: &PersonId,
        session_id: &SessionId,
        host_id: &herder_protocol::HostId,
        goal: String,
    ) -> Result<herder_protocol::LedgerEntryId, ToolError> {
        let entry = LedgerEntrySpec {
            goal,
            sessions: vec![LedgerSession {
                session_id: session_id.clone(),
                host_id: host_id.clone(),
            }],
            status: LedgerStatus::Active,
            decisions: Vec::new(),
            prs: Vec::new(),
            open_questions: Vec::new(),
            refs: Vec::new(),
            evidence: Vec::new(),
            blocked_on: None,
            kind: herder_protocol::LedgerKind::Work,
            answer: None,
            tasks: true,
            checks: true,
            from: self.answering(caller).await.into_iter().collect(),
            criteria: Vec::new(),
            area: None,
        };
        let kept = self
            .agent_command(
                caller,
                person,
                PersonalAgentCommandBody::PutLedgerEntry {
                    entry_id: None,
                    entry,
                },
            )
            .await
            .map_err(|error| {
                let mut error = tool_error(error);
                error.message = format!(
                    "session {session_id} runs, but its ledger entry was not kept: {}",
                    error.message
                );
                error
            })?;
        match kept {
            CommandResult::LedgerEntry { entry } => Ok(entry.entry_id),
            _ => Err(unexpected("put_ledger_entry")),
        }
    }

    /// The id of the person's message the agent `caller`'s turn answers: the last message
    /// whose turn has not ended, or the one the turn goes on with after it was set aside. None
    /// while no turn runs, or one a note started does.
    pub(super) async fn answering(&self, caller: &SessionId) -> Option<PromptId> {
        /// What a turn answers.
        enum Answers {
            Message(PromptId),
            /// The prompt or turn of this id, set aside before.
            Again(String),
            Nothing,
        }
        let written = |event: &herder_protocol::Event, item: &herder_protocol::Item| {
            event.by.is_some() && item.agent_message.is_none()
        };
        let answers = self.latest(caller, |event| match &event.body {
            // Its retry, on another account or once the limit resets, answers the same
            // message.
            EventBody::TurnFailed { error, .. } if crate::hub::personal_agents::retried(error) => {
                None
            }
            EventBody::TurnCompleted { .. }
            | EventBody::TurnFailed { .. }
            | EventBody::TurnInterrupted { .. } => Some(Answers::Nothing),
            EventBody::ItemAdded { item }
                if item.parent_call_id.is_none()
                    && matches!(item.body, ItemBody::UserMessage { .. }) =>
            {
                let again = item.agent_message.as_ref().and_then(aside::resumed);
                Some(match again {
                    Some(of) => Answers::Again(of.to_owned()),
                    None if written(&event, item) => {
                        Answers::Message(PromptId::new(item.id.as_str()))
                    }
                    None => Answers::Nothing,
                })
            }
            _ => None,
        });
        match answers.await? {
            Answers::Message(prompt) => Some(prompt),
            Answers::Nothing => None,
            Answers::Again(of) => {
                let prompt = self.latest(caller, |event| match &event.body {
                    EventBody::ItemAdded { item } if item.id.as_str() == of => {
                        Some(written(&event, item).then(|| PromptId::new(of.as_str())))
                    }
                    _ => None,
                });
                prompt.await?
            }
        }
    }

    /// The turn of the agent `caller` that runs now; None while none does.
    async fn running_turn(&self, caller: &SessionId) -> Option<TurnId> {
        self.latest(caller, |event| match event.body {
            EventBody::TurnCompleted { .. }
            | EventBody::TurnFailed { .. }
            | EventBody::TurnInterrupted { .. } => Some(None),
            EventBody::TurnStarted { turn_id } => Some(Some(turn_id)),
            _ => None,
        })
        .await?
    }

    /// The first `found` gives, reading `caller`'s journal back from its last event, a page
    /// of [`RECENT`] at a time: a long turn's start may be thousands of events back.
    pub(super) async fn latest<T>(
        &self,
        caller: &SessionId,
        mut found: impl FnMut(herder_protocol::Event) -> Option<T>,
    ) -> Option<T> {
        let journal = &self.inner.journal;
        let mut before = journal.session(caller.clone()).await.ok()??.last_seq;
        while before > 0 {
            let after = before.saturating_sub(RECENT);
            let events = journal
                .read_since(caller.clone(), after, RECENT as usize)
                .await
                .ok()?;
            if let Some(hit) = events
                .into_iter()
                .filter(|event| event.seq <= before)
                .rev()
                .find_map(&mut found)
            {
                return Some(hit);
            }
            before = after;
        }
        None
    }

    /// This machine, as its hub knows it.
    fn host_id(&self) -> Result<herder_protocol::HostId, ToolError> {
        self.remote_children().reach().0.ok_or_else(|| {
            ToolError::new(
                ErrorCode::NotAllowed,
                "this machine has no hub, which keeps the ledger",
            )
        })
    }
}

/// What a personal agent named `name` is told, with its hub's agent `prompt`.
fn brief(name: &str, prompt: &str) -> String {
    let mut brief = format!("{RULES}\n\nYour name is {name}.");
    if !prompt.trim().is_empty() {
        brief.push_str("\n\nYour hub's owners ask every personal agent on it:\n\n");
        brief.push_str(prompt.trim());
    }
    brief
}

/// `text`, cut to about `chars` characters.
fn cut(text: &str, chars: usize) -> String {
    match text.char_indices().nth(chars) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

/// The fact `remember` kept for `text`: the last one with its text, on one line as the hub
/// keeps it.
fn remembered(facts: &[PersonalFact], text: &str) -> Option<FactId> {
    let text = one_line(text);
    facts
        .iter()
        .rev()
        .find(|fact| fact.text == text)
        .map(|fact| fact.id.clone())
}

fn invalid(message: &str) -> ToolError {
    ToolError::new(ErrorCode::InvalidArguments, message)
}

fn internal(message: impl Into<String>) -> ToolError {
    ToolError::new(ErrorCode::Internal, message)
}

fn unexpected(command: &str) -> ToolError {
    internal(format!("the hub answered `{command}` with something else"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rules_say_how_to_keep_a_note_out_of_the_chats() {
        assert!(RULES.contains(&format!("`{}`", crate::hub::personal_agents::QUIET)));
    }

    #[test]
    fn the_rules_have_each_request_answered_with_its_own_quoting_reply() {
        assert!(!RULES.contains("one line each"));
        for says in [
            "Answer each request of a message with its own `reply`",
            "one reply per task",
            "quoting in `quote` the words of the request",
            "Post later news on a task",
            "After \nreplying, end the turn with only `(quiet)`",
            "a summary across tasks or the answer to a message \nthat made no task stays a plain message",
        ] {
            let flat = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(flat(RULES).contains(&flat(says)), "{says}");
        }
    }

    #[test]
    fn the_brief_names_the_agent_and_adds_the_hubs_prompt() {
        let plain = brief("Collie", "");
        assert!(plain.starts_with(RULES));
        assert!(plain.ends_with("Your name is Collie."));
        let asked = brief("Rex", "Reply in Lithuanian.\n");
        assert!(asked.ends_with("ask every personal agent on it:\n\nReply in Lithuanian."));
    }

    #[test]
    fn a_remembered_fact_is_found_by_its_text_on_one_line() {
        let fact = |id: &str, text: &str| PersonalFact {
            id: FactId::new(id),
            text: text.to_owned(),
            learned_at: jiff::Timestamp::UNIX_EPOCH,
        };
        let facts = [
            fact("old", "Prefers squash merges"),
            fact("other", "Lives in Vilnius"),
            fact("new", "Prefers squash merges"),
        ];
        assert_eq!(
            remembered(&facts, "  Prefers  squash\nmerges "),
            Some(FactId::new("new"))
        );
        assert_eq!(remembered(&facts, "Prefers rebase"), None);
    }

    #[test]
    fn a_long_match_is_cut() {
        assert_eq!(cut("ąčę", 2), "ąč…");
        assert_eq!(cut("abc", 3), "abc");
    }
}
