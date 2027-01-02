//! Each person's personal agent, run by the hub (`docs/specs/personal-agent.md`, Decided in
//! P39.6).
//!
//! # One per person
//!
//! While the hub's Personal agent integration is on, every person on it has one personal
//! agent: a chat session on one of its owners' machines marked 24/7 that has the person on it,
//! marked as theirs. The integration is off until an owner turns it on
//! (`set_personal_agent_enabled`); while off no agent is placed. [`PersonalAgents::run`] looks
//! at each person every [`TICK`]. A person with no agent gets one: the hub picks the machine as
//! it places any session ([`Schedules::place_for`] among [`Machines::AlwaysOn`], with no
//! project), and sends it `start_personal_agent` with the
//! agent's first prompt, [`seed`]. A machine that refuses, or does not answer within
//! [`OFFER_TIMEOUT`], is passed over for a minute. While no machine fits, the person's agent
//! waits, with why.
//!
//! An agent whose machine has been disconnected for the grace period ([`GRACE`]) is placed
//! again, on another machine: the new session carries on from the ledger and memory, and is
//! seeded with the old one's recent conversation, condensed as a handoff condenses it
//! ([`crate::handoff::transcript`]). One its person archived is replaced at once, without the
//! old conversation. The agent the hub knows of is the newest session of the person's marked
//! as theirs in its index that is not archived or moved, so a hub restart finds it again.
//!
//! # Notes
//!
//! The agent hears about the work it runs from the hub, which sees every machine's journals as
//! they replicate ([`PersonalAgents::stored`]): about each session its person's ledger names
//! while the entry is active or blocked, and each of its helpers (its children); and about the
//! asks held for it of the children of such sessions ([`super::asks`]). It gets a
//! note when such a session's turn ends, when it asks a question or an approval, and when its
//! person writes to it directly. Each note is an agent message from that session, delivered
//! to the agent's machine as a `session_message` from another machine is, keyed by the
//! session and the event's seq, so a batch sent again delivers nothing twice. The runs of
//! scheduled jobs its person created report to it the same way when they end. The hub keeps
//! each note in its database until the agent's machine says it took it: a note raised while
//! the machine is away, or while the agent is being placed again, goes to the agent once its
//! machine is back or it runs on another one. A note about a question or approval request is
//! taken back once that is resolved, by whoever did, or its turn ends
//! ([`PersonalAgents::withdraw`]): from the notes kept, and from the agent's queue.
//!
//! # Chats
//!
//! A person's message to a Slack or Telegram bot reaches their agent through the hub
//! ([`PersonalAgents::prompt`]): the bot's host sends it for the person, and the hub forwards it
//! to the agent's machine, which sends it to the agent as a prompt from the person. The hub
//! refuses it itself, with why, while the integration is off, while the agent waits for a machine, or
//! while its machine is away. The hub forwards each prompt under a prompt id of its own, which
//! the agent's machine queues it under and its `user_message` item carries. The hub then
//! follows the agent's journal as it replicates: the turn a forwarded prompt starts, found by
//! that id, answers in its thread, and a turn a note starts says what the agent tells its
//! person on its own, in the thread the work was started from: the thread whose prompt was
//! running when the agent put the work's session in its ledger or spawned it as a helper; else
//! the thread its person wrote in last. A note the agent answers with only [`QUIET`] posts
//! nothing. The hub keeps each work's thread and each person's last thread in its database, so
//! they hold across its restarts; prompts not answered yet are kept in its memory only.
//!
//! A turn set aside for a newer message of the person's ([`crate::session::aside`]) answers
//! nothing as it ends: the turn that goes on with it answers in its place, in the same thread.
//!
//! A question the agent asks its person goes to the thread its turn answers in, with its
//! choices; the next prompt from that thread while it is open is forwarded as its answer
//! (`question_id`), and once the agent's machine took it as one, the turn answers in that
//! thread. A Stop pressed in a bot's thread ([`PersonalAgents::stop`]) goes to the agent's
//! machine the same way as a prompt, and stops the agent's running turn.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use herder_protocol::{
    AgentMessage, AgentPost, AgentPrompt, AgentPromptOutcome, AgentPromptResult, AgentStop,
    EventBody, HostId, HubMessage, ItemBody, JournalRecord, LedgerEntry, LedgerSession,
    LedgerStatus, NoteAbout, NoteRequest, NoteWithdrawal, PermissionMode, PersonId,
    PersonalAgentNamed, PersonalAgentStart, PersonalFact, PlacedSessionOutcome,
    PlacedSessionResult, PlacementId, PromptId, QuestionId, ReplyTo, ResolvedRequests, Route,
    RunState, Schedule, ScheduleRun, SessionId, SessionMessage, SessionMessageOutcome,
    SessionMessageRefusal, SessionMessageResult, SessionStatus, SessionSummary, TaskReply,
    TaskReplyOutcome, TaskReplyResult, ThreadLink, UserId,
};
use herder_protocol::{CommandResult, ErrorCode, ErrorInfo, LedgerWait};
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use super::agent_todos::{self, AgentClock, SWEEP};
use super::schedules::{Carries, Machines, OFFER_TIMEOUT, Schedules, Work};
use super::store::agent_chats::AgentNote;
use super::store::agent_todos::AgentPrompt as KeptPrompt;
use super::{HubStore, blocking};
use crate::auth::Auth;
use crate::session::aside;

/// How often each person's agent is looked at besides when something changed.
const TICK: Duration = Duration::from_secs(1);

/// How long an agent's machine may be disconnected before the agent is placed again elsewhere.
pub const GRACE: Duration = Duration::from_secs(5 * 60);

/// How long a host that refused an agent, or did not answer, is passed over for it.
const PASSED_FOR: Duration = Duration::from_secs(60);

/// Tokens of the old conversation a moved agent is seeded with.
const RECENT_TOKENS: usize = 8_000;

/// Events of the old conversation read to seed a moved agent.
const RECENT_EVENTS: usize = 2_000;

/// Characters of a session's message a note quotes.
const QUOTED: usize = 1_500;

/// The first of the ids the hub numbers its notes with; the ids it forwards messages under
/// count up from 1, so the two never meet.
const FIRST_NOTE: u64 = 1 << 48;

/// What an agent answers a note with when its person need hear nothing of it: its chats get
/// nothing.
pub(crate) use herder_protocol::QUIET_REPLY as QUIET;

/// Why no personal agent runs while the integration is off.
pub(crate) const OFF: &str = "the personal agent is off on this hub: an owner turns it on in \
                              the herder app, under Integrations";

/// How long the hub waits for an agent's machine to take a prompt from a chat.
const PROMPT_TTL: Duration = Duration::from_secs(120);

/// How long the hub waits for an agent's machine to take a reply to a task.
const REPLY_TTL: Duration = Duration::from_secs(60);

/// What a batch of an agent's journal says about its turns, for its tasks.
/// A batch of a session's events, as it means for the tasks.
struct Followed {
    host: HostId,
    session: SessionId,
    /// What its events say, each with its seq.
    seen: Vec<(u64, Seen)>,
    /// The seq of its last event.
    last: u64,
}

/// What a journal record says about an agent's turns, for its tasks.
enum Seen {
    /// A person's message started a turn: the message as kept, its author, and what it
    /// answers when it was sent as a reply.
    Started(KeptPrompt, Option<String>, Option<ReplyTo>),
    /// A turn ended; `stopped` when someone stopped it.
    Ended { stopped: bool },
    /// The turn that runs was set aside then: its messages wait for the turn that goes on with it.
    Aside(herder_protocol::Timestamp),
    /// A turn started that goes on with the message of this id, if it is one.
    Resumed(PromptId),
    /// A question was answered.
    Answered(QuestionId),
}

/// The hub's personal agents: where each person's runs, and the notes it is sent.
pub(crate) struct PersonalAgents {
    schedules: Arc<Schedules>,
    auth: Arc<Auth>,
    store: Arc<Mutex<HubStore>>,
    grace: Mutex<Duration>,
    wake: Notify,
    /// The task loop's clock, which tests move ahead.
    clock: AgentClock,
    /// What the journal says about the agents' turns, for tasks, taken in order by one task
    /// [`Self::run`] starts: a turn's start is kept before its end is taken.
    following: mpsc::UnboundedSender<Followed>,
    followed: Mutex<Option<mpsc::UnboundedReceiver<Followed>>>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// Whether the agents in the index were read.
    loaded: bool,
    /// Whether the Personal agent integration is on, as kept in the store.
    enabled: bool,
    agents: HashMap<PersonId, Agent>,
    /// What the hub follows of each session it sends notes about.
    turns: HashMap<SessionId, Turn>,
    /// The task noting each session's latest batch, which the task of its next one waits for.
    noting: HashMap<SessionId, JoinHandle<()>>,
    /// The id of the last note sent.
    last_note: u64,
    /// Notes sent to an agent's machine and not answered yet, by the hub's id: kept in the
    /// database until it took them.
    notes: HashMap<u64, SentNote>,
    /// What the hub follows of the agents' chats.
    chats: Chats,
    /// Prompts from chats forwarded to an agent's machine and not answered yet, by the hub's
    /// id.
    forwarded: HashMap<u64, Forwarded>,
    /// The hub's id of the last prompt forwarded.
    last_prompt: u64,
    /// Replies to tasks sent to an agent's machine and not answered yet, by the hub's id:
    /// the machine, and who waits for its answer.
    replies: HashMap<u64, (HostId, oneshot::Sender<TaskReplyOutcome>)>,
    /// The people whose agent's machine said it was busy, and when their kept notes go again.
    busy: HashMap<PersonId, Instant>,
    /// The people whose agent runs on a machine older than tasks (P43.2): its puts carry no
    /// `tasks` mark and no `from`, so its messages get no capture note.
    older: std::collections::HashSet<PersonId>,
}

/// A note sent to an agent's machine.
struct SentNote {
    host: HostId,
    person: PersonId,
    message_id: String,
}

/// A chat's thread, and the machine whose bot holds it.
#[derive(Clone, Debug, PartialEq)]
struct Thread {
    host: HostId,
    link: ThreadLink,
}

impl Thread {
    /// Whether `other` is the same thread, whatever link to it the bot gave each time.
    fn is(&self, other: &Thread) -> bool {
        let (a, b) = (&self.link, &other.link);
        self.host == other.host
            && a.kind == b.kind
            && a.bot_id == b.bot_id
            && a.channel_id == b.channel_id
            && a.thread_id == b.thread_id
    }
}

/// What the hub follows of the agents' chats.
#[derive(Default)]
struct Chats {
    /// Each agent's turns, by its session.
    agents: HashMap<SessionId, Chat>,
    /// The thread each piece of work was started from, by its session.
    work: HashMap<SessionId, Thread>,
    /// The thread each person wrote in last.
    last_thread: HashMap<PersonId, Thread>,
}

/// What the hub follows of an agent's conversation, for its chats.
#[derive(Default)]
struct Chat {
    /// Prompts forwarded from chats that have not started a turn yet, with their threads, by
    /// the prompt id their `user_message` item will carry.
    sent: HashMap<String, Thread>,
    /// What started the current turn.
    source: Source,
    /// The current turn's latest message.
    message: Option<String>,
    /// The question the agent asked its person that is open, and the thread it went to.
    question: Option<(QuestionId, Thread)>,
    /// What started each turn set aside for a message of its person's, by what the turn that
    /// goes on with it names ([`aside::resumed`]), and what it said last.
    aside: HashMap<String, (Source, Option<String>, bool)>,
    /// Whether its thread heard that what runs failed: it is tried again, maybe many times.
    failed: bool,
    /// Whether the current turn posted a `reply` in its prompt's thread, which ended the
    /// thread's wait for an answer.
    replied: bool,
}

/// What started an agent's turn.
#[derive(Clone, Default)]
enum Source {
    /// Its person, in an app.
    #[default]
    Person,
    /// Its person, in a chat's thread.
    Thread(Thread),
    /// A note from herder about this session.
    Note(SessionId),
}

/// A prompt the hub forwarded to an agent's machine.
struct Forwarded {
    /// The machine it went to, the one whose result the hub takes.
    to: HostId,
    /// The bot's machine, and its own id of the prompt.
    from: HostId,
    request_id: u64,
    /// The agent's session.
    session: SessionId,
    /// The id the prompt waits there under to start a turn, and the thread it came from; none
    /// for a stop.
    prompt: Option<(PromptId, Thread)>,
    sent: Instant,
}

struct Agent {
    /// Where it runs.
    current: Option<LedgerSession>,
    /// The agent before, whose conversation the next one carries on from.
    previous: Option<LedgerSession>,
    /// Since when `current`'s machine is disconnected.
    gone_since: Option<Instant>,
    /// The request out to a host.
    starting: Option<Starting>,
    /// The hosts passed over, each until when.
    passed: HashMap<HostId, Instant>,
    /// Why none runs.
    waiting: Option<String>,
    /// Whether the notes kept for it are to be sent once it runs on a connected machine: when
    /// the hub starts, when its machine comes back, and when it starts on another.
    resend: bool,
    /// What its machine was last told it is called, while connected.
    named: Option<(u64, PersonalAgentNamed)>,
}

impl Default for Agent {
    fn default() -> Self {
        Self {
            current: None,
            previous: None,
            gone_since: None,
            starting: None,
            passed: HashMap::new(),
            waiting: None,
            resend: true,
            named: None,
        }
    }
}

struct Starting {
    placement_id: PlacementId,
    host: HostId,
    answer_by: Instant,
}

/// What the hub follows of a session's current turn, for its report.
#[derive(Default)]
struct Turn {
    /// The turn's latest message.
    message: Option<String>,
    /// The relay depth of the prompt that started it.
    hops: u32,
}

impl PersonalAgents {
    pub(crate) fn new(
        schedules: Arc<Schedules>,
        auth: Arc<Auth>,
        store: Arc<Mutex<HubStore>>,
    ) -> Self {
        let enabled = store
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .personal_agent_enabled()
            .unwrap_or_else(|err| {
                warn!("cannot read the Personal agent integration, so it is off: {err:#}");
                false
            });
        let (following, followed) = mpsc::unbounded_channel();
        Self {
            schedules,
            auth,
            store,
            grace: Mutex::new(GRACE),
            wake: Notify::new(),
            clock: AgentClock::default(),
            following,
            followed: Mutex::new(Some(followed)),
            state: Mutex::new(State {
                enabled,
                ..State::default()
            }),
        }
    }

    /// Turns the Personal agent integration on or off, as an owner just did in the store.
    pub(crate) fn set_enabled(&self, enabled: bool) {
        self.lock().enabled = enabled;
        info!(enabled, "an owner changed the Personal agent integration");
        self.wake.notify_one();
    }

    /// Tells the agents' machines the names someone just changed.
    pub(crate) fn renamed(&self) {
        self.wake.notify_one();
    }

    /// Whether the Personal agent integration is on.
    pub(crate) fn enabled(&self) -> bool {
        self.lock().enabled
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // Every change is a few field writes, so a poisoned state is consistent.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sets how long an agent's machine may be gone before the agent moves; [`GRACE`] unless
    /// set.
    pub(crate) fn set_grace(&self, grace: Duration) {
        *self.grace.lock().unwrap_or_else(PoisonError::into_inner) = grace;
    }

    fn grace(&self) -> Duration {
        *self.grace.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps every person's agent running until `shutdown`, and tells each its person's
    /// scheduled runs as they end.
    pub(crate) async fn run(self: Arc<Self>, shutdown: CancellationToken) {
        let (ended, mut runs) = mpsc::unbounded_channel();
        self.schedules.on_run_end(ended);
        let followed = self
            .followed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(followed) = followed {
            tokio::spawn(Arc::clone(&self).follow(followed));
        }
        let mut swept: Option<Instant> = None;
        loop {
            if let Err(err) = self.turn().await {
                warn!("cannot look after the personal agents: {err:#}");
            }
            if swept.is_none_or(|at| at.elapsed() >= SWEEP) {
                swept = Some(Instant::now());
                if let Err(err) = self.todos().await {
                    warn!("cannot keep the personal agents on their tasks: {err:#}");
                }
            }
            tokio::select! {
                () = shutdown.cancelled() => return,
                () = self.wake.notified() => {}
                () = self.clock.moved() => swept = None,
                () = tokio::time::sleep(TICK) => {}
                Some((job, run)) = runs.recv() => {
                    if let Err(err) = self.run_ended(&job, &run).await {
                        warn!(schedule_id = %job.schedule_id, "cannot tell a personal agent about a run: {err:#}");
                    }
                }
            }
        }
    }

    /// One look at every person's agent: start those that have none, move those whose machine
    /// is gone, and give up on starts no host answered.
    async fn turn(&self) -> anyhow::Result<()> {
        if !self.lock().loaded {
            let (found, threads) = blocking(&self.store, |store| {
                Ok((store.index()?, store.agent_threads()?))
            })
            .await?;
            let mut state = self.lock();
            // What the hub learned since it started is newer than what it kept.
            for (_, work, host, link) in threads.work {
                state
                    .chats
                    .work
                    .entry(work)
                    .or_insert(Thread { host, link });
            }
            for (person, host, link) in threads.last {
                state
                    .chats
                    .last_thread
                    .entry(person)
                    .or_insert(Thread { host, link });
            }
            for (host, summary) in found {
                if let Some(person) = live_agent(&summary) {
                    let agent = state.agents.entry(person).or_default();
                    let newer = agent
                        .current
                        .as_ref()
                        .is_none_or(|current| current.session_id < summary.session_id);
                    if newer {
                        agent.current = Some(LedgerSession {
                            session_id: summary.session_id,
                            host_id: host,
                        });
                    }
                }
            }
            state.loaded = true;
        }
        if !self.enabled() {
            return Ok(());
        }
        let now = Instant::now();
        let grace = self.grace();
        let people: Vec<PersonId> = self
            .auth
            .people()
            .into_iter()
            .map(|person| person.person_id)
            .collect();
        for person in people {
            let current = {
                let mut state = self.lock();
                let agent = state.agents.entry(person.clone()).or_default();
                agent.passed.retain(|_, until| *until > now);
                if let Some(starting) = &agent.starting {
                    if starting.answer_by > now {
                        continue;
                    }
                    info!(%person, host_id = %starting.host, "a host did not start a personal agent");
                    let host = starting.host.clone();
                    agent.passed.insert(host, now + PASSED_FOR);
                    agent.starting = None;
                }
                agent.current.clone()
            };
            if let Some(current) = current {
                let (host, session) = (current.host_id.clone(), current.session_id.clone());
                let summary =
                    blocking(&self.store, move |store| store.summary(&host, &session)).await?;
                let archived = summary.as_ref().is_some_and(|summary| {
                    matches!(
                        summary.status,
                        SessionStatus::Archived | SessionStatus::Moved
                    )
                });
                let connected = self.schedules.connected(&current.host_id);
                // Whether the agent runs on, and is to be sent the notes kept for it.
                let runs = {
                    let mut state = self.lock();
                    let agent = state.agents.entry(person.clone()).or_default();
                    if archived {
                        info!(%person, session_id = %current.session_id, "a personal agent was archived; starting another");
                        agent.current = None;
                        agent.previous = None;
                        None
                    } else if connected {
                        let back = agent.gone_since.take().is_some();
                        agent.waiting = None;
                        Some(std::mem::take(&mut agent.resend) || back)
                    } else {
                        let since = *agent.gone_since.get_or_insert(now);
                        if now.duration_since(since) < grace {
                            continue;
                        }
                        info!(%person, host_id = %current.host_id, "a personal agent's machine is gone; moving the agent");
                        agent.previous = agent.current.take();
                        agent.gone_since = None;
                        None
                    }
                };
                if runs.is_some() {
                    let title = summary.and_then(|summary| summary.title);
                    self.name(&person, &current, title).await?;
                }
                match runs {
                    Some(true) => {
                        self.resend(&person, &current).await?;
                        continue;
                    }
                    Some(false) => continue,
                    None => {}
                }
            }
            self.place(&person, now).await?;
        }
        Ok(())
    }

    /// Sends `person`'s agent to the host the placement picks, or notes why none fits.
    async fn place(&self, person: &PersonId, now: Instant) -> anyhow::Result<()> {
        let (passed, previous) = {
            let mut state = self.lock();
            let agent = state.agents.entry(person.clone()).or_default();
            let passed = agent.passed.keys().cloned().collect();
            (passed, agent.previous.clone())
        };
        let work = Work {
            project_id: None,
            provider: None,
            needs: &[],
            person: Some(person),
            carries: Carries::default(),
        };
        let host = match self.schedules.place_for(Machines::AlwaysOn, work, &passed) {
            Ok(host) => host,
            Err((_, message)) => {
                let mut state = self.lock();
                state.agents.entry(person.clone()).or_default().waiting = Some(message);
                return Ok(());
            }
        };
        let user = UserId::new(person.as_str());
        let prompt = blocking(&self.store, move |store| {
            seed(store, &user, previous.as_ref())
        })
        .await?;
        let placement_id = PlacementId::new(ulid::Ulid::generate().to_string());
        let start = PersonalAgentStart {
            placement_id: placement_id.clone(),
            person_id: person.clone(),
            prompt,
        };
        if !self
            .schedules
            .send_to(&host, HubMessage::StartPersonalAgent(start))
        {
            return Ok(());
        }
        info!(%person, host_id = %host, %placement_id, "starting a personal agent");
        let mut state = self.lock();
        let agent = state.agents.entry(person.clone()).or_default();
        agent.starting = Some(Starting {
            placement_id,
            host,
            answer_by: now + OFFER_TIMEOUT,
        });
        agent.waiting = None;
        Ok(())
    }

    /// Takes `host`'s answer to an agent it was sent; false when `result` is not about one.
    pub(crate) fn started(&self, host: &HostId, result: &PlacedSessionResult) -> bool {
        let mut state = self.lock();
        let Some((person, agent)) = state.agents.iter_mut().find(|(_, agent)| {
            agent.starting.as_ref().is_some_and(|starting| {
                starting.placement_id == result.placement_id && starting.host == *host
            })
        }) else {
            return false;
        };
        agent.starting = None;
        match &result.outcome {
            PlacedSessionOutcome::Started { session_id } => {
                info!(%person, host_id = %host, %session_id, "personal agent started");
                agent.current = Some(LedgerSession {
                    session_id: session_id.clone(),
                    host_id: host.clone(),
                });
                agent.previous = None;
                agent.waiting = None;
                agent.resend = true;
            }
            PlacedSessionOutcome::Refused { message } => {
                info!(%person, host_id = %host, %message, "a host refused a personal agent");
                agent
                    .passed
                    .insert(host.clone(), Instant::now() + PASSED_FOR);
                agent.waiting = Some(message.clone());
            }
        }
        drop(state);
        self.wake.notify_one();
        true
    }

    /// Where `person`'s agent runs, and why none does.
    pub(crate) fn agent_of(&self, person: &PersonId) -> (Option<LedgerSession>, Option<String>) {
        let state = self.lock();
        let off = (!state.enabled).then(|| OFF.to_owned());
        let Some(agent) = state.agents.get(person) else {
            return (None, off);
        };
        let waiting = off
            .or_else(|| agent.waiting.clone())
            .filter(|_| agent.current.is_none() && agent.starting.is_none());
        (agent.current.clone(), waiting)
    }

    /// Whether `person`'s agent runs, or is being placed: while it does, the asks of the work
    /// it runs are held for it (`docs/specs/asks.md`). Taken for running while the hub has
    /// not read its agents back since it started.
    pub(crate) fn runs(&self, person: &PersonId) -> bool {
        let state = self.lock();
        state.enabled
            && (!state.loaded
                || state
                    .agents
                    .get(person)
                    .is_some_and(|agent| agent.current.is_some() || agent.starting.is_some()))
    }

    /// Has `person`'s agent run at `agent`, for tests.
    #[cfg(test)]
    pub(crate) fn runs_for_test(&self, person: &PersonId, agent: LedgerSession) {
        let mut state = self.lock();
        (state.enabled, state.loaded) = (true, true);
        state.agents.entry(person.clone()).or_default().current = Some(agent);
    }

    /// The person whose agent `session` is, of the agents running now.
    pub(crate) fn person_of_agent(&self, session: &SessionId) -> Option<(PersonId, LedgerSession)> {
        self.lock().agents.iter().find_map(|(person, agent)| {
            let current = agent.current.as_ref()?;
            (current.session_id == *session).then(|| (person.clone(), current.clone()))
        })
    }

    /// Takes `events` of `host`'s `session`, new to the hub, and sends the notes they make to
    /// the agents that watch it, a session's batches in the order they came: a turn's note quotes
    /// the reply before it. Not awaited: the batch's ack does not wait on it.
    pub(crate) fn stored(
        self: &Arc<Self>,
        host: &HostId,
        session: &SessionId,
        events: &[JournalRecord],
    ) {
        if events.is_empty() {
            return;
        }
        self.follow_todos(host, session, events);
        if let Some((person, _)) = self.person_of_agent(session) {
            self.agent_said(&person, session, events);
            return;
        }
        let (agents, host, session, events) = (
            Arc::clone(self),
            host.clone(),
            session.clone(),
            events.to_vec(),
        );
        let mut state = self.lock();
        state.noting.retain(|_, task| !task.is_finished());
        let before = state.noting.remove(&session);
        let id = session.clone();
        let task = tokio::spawn(async move {
            if let Some(before) = before {
                // One that panicked holds up no later batch.
                let _ = before.await;
            }
            if let Err(err) = agents.note(&host, &session, events).await {
                warn!(%session, "cannot tell a personal agent about a session: {err:#}");
            }
        });
        state.noting.insert(id, task);
    }

    async fn note(
        &self,
        host: &HostId,
        session: &SessionId,
        events: Vec<JournalRecord>,
    ) -> anyhow::Result<()> {
        let (owner, id) = (host.clone(), session.clone());
        let (summary, watchers) = blocking(&self.store, move |store| {
            Ok((store.summary(&owner, &id)?, store.ledger_watchers(&id)?))
        })
        .await?;
        let Some(summary) = summary else {
            return Ok(());
        };
        // Its person's ledger names it, or it is the agent's helper. An agent that is not
        // running now gets its notes once it does.
        let mut watching: Vec<(PersonId, bool)> = watchers
            .into_iter()
            .map(|person| (PersonId::new(person.as_str()), false))
            .collect();
        if let Some(parent) = &summary.parent
            && let Some((person, agent)) = self.person_of_agent(parent)
            && !watching.iter().any(|(watcher, _)| *watcher == person)
        {
            self.started_work(&person, &agent.session_id, session).await;
            watching.push((person, true));
        }
        if watching.is_empty() {
            return Ok(());
        }
        let events: Vec<_> = events
            .into_iter()
            .map(|record| {
                let body = record.body.decode();
                (record, body)
            })
            .collect();
        for (at, (record, body)) in events.iter().enumerate() {
            if let Some(resolved) = resolves(record.seq, body) {
                for (person, _) in &watching {
                    self.withdraw(person, session, resolved.clone()).await?;
                }
            }
            let request = asks(body);
            // Resolved in the same batch, as after a reconnect: there is nothing to answer.
            if request.is_some()
                && events[at + 1..].iter().any(|(later, body)| {
                    resolves(later.seq, body)
                        .is_some_and(|resolved| settles(&resolved, request.as_ref(), record.seq))
                })
            {
                continue;
            }
            // A session's first prompt opens its work, so it is not its person talking to it.
            let opening = match direct(record, body) {
                true => {
                    let (owner, id, seq) = (host.clone(), session.clone(), record.seq);
                    !blocking(&self.store, move |store| {
                        prompted_before(store, &owner, &id, seq)
                    })
                    .await?
                }
                false => false,
            };
            let text = {
                let mut state = self.lock();
                let turn = state.turns.entry(session.clone()).or_default();
                follow(turn, body);
                watching
                    .iter()
                    .map(|(person, helper)| {
                        let wrote = !opening
                            && record
                                .by
                                .as_ref()
                                .is_some_and(|by| by.as_str() == person.as_str());
                        note_text(&summary, host, body, turn, wrote, *helper)
                    })
                    .collect::<Vec<_>>()
            };
            for ((person, helper), text) in watching.iter().zip(text) {
                let Some(text) = text else { continue };
                let hops = self.lock().turns.get(session).map_or(0, |turn| turn.hops);
                let message = AgentMessage {
                    sender_session_id: session.clone(),
                    message_id: note_id(session, record.seq),
                    hop_count: hops + 1,
                    permission_ceiling: PermissionMode::FullAccess,
                    note: Some(Box::new(NoteAbout {
                        line: note_line(&summary, body, *helper),
                        request: request.clone(),
                    })),
                };
                self.send(person, AgentNote { text, message }).await?;
            }
        }
        Ok(())
    }

    /// Tells the agent of the person who created `job` that `run` ended.
    async fn run_ended(&self, job: &Schedule, run: &ScheduleRun) -> anyhow::Result<()> {
        let person = PersonId::new(job.created_by.as_str());
        let state = match run.state {
            RunState::Done => "finished",
            RunState::Failed => "failed",
            RunState::Missed => "was missed",
            _ => return Ok(()),
        };
        let mut text = format!(
            "[herder] A run of the scheduled job \"{}\" ({}) {state}",
            job.spec.name, job.schedule_id
        );
        if let (Some(session), Some(host)) = (&run.session_id, &run.host_id) {
            text.push_str(&format!(" in session {session} on {host}"));
        }
        if let Some(message) = &run.message {
            text.push_str(&format!(": {}", quote(message)));
        }
        text.push_str(
            ". Look at its session if the person should hear about it; otherwise note it in \
             the ledger quietly.",
        );
        // A run without a session is from the agent itself, as the note needs a sender.
        let Some(sender) = run
            .session_id
            .clone()
            .or_else(|| self.agent_of(&person).0.map(|agent| agent.session_id))
        else {
            return Ok(());
        };
        let message = AgentMessage {
            sender_session_id: sender,
            message_id: format!("herder-run:{}", run.run_id),
            hop_count: 1,
            permission_ceiling: PermissionMode::FullAccess,
            note: Some(Box::new(NoteAbout {
                line: format!("Scheduled job \"{}\" {state}", job.spec.name),
                request: None,
            })),
        };
        self.send(&person, AgentNote { text, message }).await
    }

    /// Keeps `note` for `person`'s agent and sends it there when its machine is connected;
    /// otherwise it goes once the agent runs on a connected machine.
    async fn send(&self, person: &PersonId, note: AgentNote) -> anyhow::Result<()> {
        let (owner, kept) = (person.clone(), note.clone());
        blocking(&self.store, move |store| {
            store.put_agent_note(&owner, &kept)
        })
        .await?;
        match self.agent_of(person).0 {
            Some(agent) if self.schedules.connected(&agent.host_id) => {
                self.deliver(person, &agent, note);
            }
            _ => info!(%person, "a personal agent is away; a note waits for it"),
        }
        Ok(())
    }

    /// Notes `person`'s agent about the request `body`, event `seq` of `host`'s session
    /// `summary`, held for it: as it notes a watched session's requests, keyed alike, so one
    /// noted both ways reaches it once.
    pub(crate) async fn note_ask(
        &self,
        person: &PersonId,
        host: &HostId,
        summary: &SessionSummary,
        seq: u64,
        body: &EventBody,
    ) -> anyhow::Result<()> {
        let session = &summary.session_id;
        let helper = summary.parent.as_ref().is_some_and(|parent| {
            self.agent_of(person)
                .0
                .is_some_and(|agent| agent.session_id == *parent)
        });
        let hops = self.lock().turns.get(session).map_or(0, |turn| turn.hops);
        let Some(text) = note_text(summary, host, body, &Turn::default(), false, helper) else {
            return Ok(());
        };
        let message = AgentMessage {
            sender_session_id: session.clone(),
            message_id: note_id(session, seq),
            hop_count: hops + 1,
            permission_ceiling: PermissionMode::FullAccess,
            note: Some(Box::new(NoteAbout {
                line: note_line(summary, body, helper),
                request: asks(body),
            })),
        };
        self.send(person, AgentNote { text, message }).await
    }

    /// Takes back the notes about the requests of `session` that `resolved` settles: those kept
    /// for `person`'s agent, and those in its queue.
    pub(crate) async fn withdraw(
        &self,
        person: &PersonId,
        session: &SessionId,
        resolved: ResolvedRequests,
    ) -> anyhow::Result<()> {
        let (owner, sender, settled) = (person.clone(), session.clone(), resolved.clone());
        blocking(&self.store, move |store| {
            for note in store.agent_notes(&owner)? {
                let message = &note.message;
                if message.sender_session_id == sender && withdrawn(message, &settled) {
                    store.delete_agent_note(&owner, &message.message_id)?;
                }
            }
            Ok(())
        })
        .await?;
        if let Some(agent) = self.agent_of(person).0 {
            self.schedules.send_to(
                &agent.host_id,
                HubMessage::WithdrawNote(NoteWithdrawal {
                    session_id: agent.session_id,
                    sender_session_id: session.clone(),
                    resolved,
                }),
            );
        }
        Ok(())
    }

    /// Tells the machine `agent` runs on what `person`'s agent is called, when its session's
    /// `title` is something else: once for each name on each connection of the machine, as
    /// an older one does nothing with it.
    async fn name(
        &self,
        person: &PersonId,
        agent: &LedgerSession,
        title: Option<String>,
    ) -> anyhow::Result<()> {
        let Some(connection) = self.schedules.connection(&agent.host_id) else {
            return Ok(());
        };
        let user = UserId::new(person.as_str());
        let name = blocking(&self.store, move |store| {
            super::personal_agent::name_of(store, &user)
        })
        .await?;
        let named = PersonalAgentNamed {
            session_id: agent.session_id.clone(),
            name,
        };
        if title.as_ref() == Some(&named.name) {
            return Ok(());
        }
        let message = HubMessage::NamePersonalAgent(named.clone());
        let told = (connection, named);
        let known = {
            let state = self.lock();
            let agent = state.agents.get(person);
            agent.is_some_and(|agent| agent.named.as_ref() == Some(&told))
        };
        if !known && self.schedules.send_to(&agent.host_id, message) {
            let mut state = self.lock();
            state.agents.entry(person.clone()).or_default().named = Some(told);
        }
        Ok(())
    }

    /// Sends every note kept for `person`'s agent to it at `agent`.
    async fn resend(&self, person: &PersonId, agent: &LedgerSession) -> anyhow::Result<()> {
        let owner = person.clone();
        let notes = blocking(&self.store, move |store| store.agent_notes(&owner)).await?;
        // Those sent before and not answered are sent again; the agent's machine takes each
        // message id once.
        self.lock().notes.retain(|_, sent| sent.person != *person);
        if !notes.is_empty() {
            info!(%person, notes = notes.len(), "sending a personal agent the notes kept for it");
        }
        for note in notes {
            self.deliver(person, agent, note);
        }
        Ok(())
    }

    /// Sends `note` to `person`'s agent at `agent`, and follows it until its machine answers.
    fn deliver(&self, person: &PersonId, agent: &LedgerSession, note: AgentNote) {
        let request_id = {
            let mut state = self.lock();
            state.last_note = state.last_note.max(FIRST_NOTE) + 1;
            let request_id = state.last_note;
            state.notes.insert(
                request_id,
                SentNote {
                    host: agent.host_id.clone(),
                    person: person.clone(),
                    message_id: note.message.message_id.clone(),
                },
            );
            request_id
        };
        let sent = self.schedules.send_to(
            &agent.host_id,
            HubMessage::SessionMessage(SessionMessage {
                request_id,
                person: person.clone(),
                session_id: agent.session_id.clone(),
                text: note.text,
                message: note.message,
            }),
        );
        if !sent {
            // Kept: it goes when the machine is back or the agent moves.
            self.lock().notes.remove(&request_id);
        }
    }

    /// Takes `host`'s answer to a note; false when `result` is not about one. A note taken,
    /// or one its machine never will take, is no longer kept; any other waits for the next
    /// time the notes are sent.
    pub(crate) fn note_result(&self, host: &HostId, result: &SessionMessageResult) -> bool {
        let sent = {
            let mut state = self.lock();
            let ours = state
                .notes
                .get(&result.request_id)
                .is_some_and(|sent| sent.host == *host);
            if !ours {
                return false;
            }
            state.notes.remove(&result.request_id)
        };
        let Some(sent) = sent else { return true };
        let done = match &result.outcome {
            SessionMessageOutcome::Delivered { .. } => true,
            SessionMessageOutcome::Refused { reason, message } => {
                info!(person = %sent.person, %message, "an agent's machine did not take a note");
                // Kept, and sent again once the machine has room.
                if let SessionMessageRefusal::HostBusy { retry_after_secs } = reason {
                    let at = Instant::now() + Duration::from_secs(u64::from(*retry_after_secs));
                    self.lock().busy.insert(sent.person.clone(), at);
                }
                *reason == SessionMessageRefusal::NotAllowed
            }
        };
        if done {
            let store = Arc::clone(&self.store);
            tokio::spawn(async move {
                let (person, message_id) = (sent.person, sent.message_id);
                if let Err(err) = blocking(&store, move |store| {
                    store.delete_agent_note(&person, &message_id)
                })
                .await
                {
                    warn!("cannot forget a note an agent took: {err:#}");
                }
            });
        }
        true
    }
}

impl PersonalAgents {
    /// The agent of `person`, who wrote to or pressed Stop in one of `host`'s bots; else why
    /// none takes it, for the person.
    fn reach(&self, host: &HostId, person: &PersonId) -> Result<LedgerSession, String> {
        if !self.schedules.owned_host(host) {
            return Err(
                "This bot's machine is not one of its hub owners' machines, so the hub \
                 takes no messages from its bots."
                    .to_owned(),
            );
        }
        if self.auth.role(&UserId::new(person.as_str())).is_none() {
            return Err(
                "You are not on this bot's hub, so you have no personal agent: an owner \
                 invites you in the herder app."
                    .to_owned(),
            );
        }
        if !self.enabled() {
            return Err(format!("Your personal agent does not run: {OFF}."));
        }
        let (agent, waiting) = self.agent_of(person);
        let Some(agent) = agent else {
            return Err(match waiting {
                Some(waiting) => format!("Your personal agent is waiting: {waiting}."),
                None => "Your personal agent is starting: try again in a moment.".to_owned(),
            });
        };
        if !self.schedules.connected(&agent.host_id) {
            return Err(
                "Your personal agent's machine is away: the hub starts your agent on \
                 another one in a few minutes. Try again then."
                    .to_owned(),
            );
        }
        Ok(agent)
    }

    /// Notes a prompt from a thread, or a stop, forwarded from `from` to `agent`'s machine; the
    /// hub's id of it.
    fn forward(
        &self,
        agent: &LedgerSession,
        from: &HostId,
        request_id: u64,
        prompt: Option<(PromptId, Thread)>,
    ) -> u64 {
        let mut state = self.lock();
        state
            .forwarded
            .retain(|_, forwarded| forwarded.sent.elapsed() < PROMPT_TTL);
        state.last_prompt += 1;
        let id = state.last_prompt;
        if let Some((prompt_id, thread)) = &prompt {
            let chat = state
                .chats
                .agents
                .entry(agent.session_id.clone())
                .or_default();
            chat.sent
                .insert(prompt_id.as_str().to_owned(), thread.clone());
        }
        state.forwarded.insert(
            id,
            Forwarded {
                to: agent.host_id.clone(),
                from: from.clone(),
                request_id,
                session: agent.session_id.clone(),
                prompt,
                sent: Instant::now(),
            },
        );
        id
    }

    /// Takes `prompt`, a person's message to one of `host`'s bots, for their agent: forwards it
    /// to the agent's machine, as the answer to the question the agent asked in its thread if
    /// one is open, or answers why no agent takes it.
    pub(crate) fn prompt(&self, host: &HostId, prompt: AgentPrompt) -> Option<HubMessage> {
        let request_id = prompt.request_id;
        let agent = match self.reach(host, &prompt.person) {
            Ok(agent) => agent,
            Err(message) => return Some(refused(request_id, message)),
        };
        let thread = Thread {
            host: host.clone(),
            link: prompt.thread.clone(),
        };
        let question_id = self
            .lock()
            .chats
            .agents
            .get(&agent.session_id)
            .and_then(|chat| chat.question.as_ref())
            .filter(|(_, asked_in)| asked_in.is(&thread))
            .map(|(question_id, _)| question_id.clone());
        let prompt_id = PromptId::new(ulid::Ulid::generate().to_string());
        let id = self.forward(&agent, host, request_id, Some((prompt_id.clone(), thread)));
        let person = prompt.person.clone();
        let kept = agent_todos::kept_prompt(
            prompt_id.clone(),
            agent.session_id.clone(),
            &prompt.text,
            self.clock.now(),
        );
        let forwarded = AgentPrompt {
            request_id: id,
            session_id: Some(agent.session_id.clone()),
            prompt_id: Some(prompt_id),
            question_id,
            ..prompt
        };
        if self
            .schedules
            .send_to(&agent.host_id, HubMessage::AgentPrompt(forwarded))
        {
            self.keep_prompt(&person, kept);
            return None;
        }
        self.unsent(id);
        Some(refused(
            request_id,
            "Your personal agent's machine just went away: try again in a few minutes.".into(),
        ))
    }

    /// Takes `stop`, a person's press of Stop in a thread of one of `host`'s bots: forwards it
    /// to their agent's machine, which stops the agent's running turn, or answers why no agent
    /// takes it.
    pub(crate) fn stop(&self, host: &HostId, stop: AgentStop) -> Option<HubMessage> {
        let request_id = stop.request_id;
        let agent = match self.reach(host, &stop.person) {
            Ok(agent) => agent,
            Err(message) => return Some(refused(request_id, message)),
        };
        let id = self.forward(&agent, host, request_id, None);
        let forwarded = AgentStop {
            request_id: id,
            session_id: Some(agent.session_id.clone()),
            ..stop
        };
        if self
            .schedules
            .send_to(&agent.host_id, HubMessage::AgentStop(forwarded))
        {
            return None;
        }
        self.unsent(id);
        Some(refused(
            request_id,
            "Your personal agent's machine just went away: try again in a few minutes.".into(),
        ))
    }

    /// Takes the answer of `host`, an agent's machine, to a prompt or stop the hub forwarded,
    /// and sends it on to the bot's machine. A prompt that answered the agent's question starts
    /// no turn: the running turn answers in its thread instead.
    pub(crate) fn prompted(&self, host: &HostId, mut result: AgentPromptResult) {
        let from_target = self
            .lock()
            .forwarded
            .get(&result.request_id)
            .is_some_and(|forwarded| forwarded.to == *host);
        if !from_target {
            return;
        }
        let forwarded = match &result.outcome {
            AgentPromptOutcome::Refused { .. } => self.unsent(result.request_id),
            AgentPromptOutcome::Delivered { answered: true, .. } => {
                let forwarded = self.unsent(result.request_id);
                if let Some(Forwarded {
                    session,
                    prompt: Some((_, thread)),
                    ..
                }) = &forwarded
                {
                    self.lock().chats.answered(session, thread);
                }
                forwarded
            }
            AgentPromptOutcome::Delivered { .. } => {
                self.lock().forwarded.remove(&result.request_id)
            }
        };
        let Some(forwarded) = forwarded else { return };
        // A message that started no turn of its own was refused, or answered a question.
        let own_turn = matches!(
            result.outcome,
            AgentPromptOutcome::Delivered {
                answered: false,
                ..
            }
        );
        if let (false, Some((prompt_id, _))) = (own_turn, &forwarded.prompt) {
            self.forget_prompt(prompt_id.clone());
        }
        result.request_id = forwarded.request_id;
        // A bot's machine that went away gave up on it.
        self.schedules
            .send_to(&forwarded.from, HubMessage::AgentPromptResult(result));
    }

    /// Forgets the forwarded prompt or stop `id`, which no turn will start.
    fn unsent(&self, id: u64) -> Option<Forwarded> {
        let mut state = self.lock();
        let forwarded = state.forwarded.remove(&id)?;
        if let Some((prompt_id, _)) = &forwarded.prompt
            && let Some(chat) = state.chats.agents.get_mut(&forwarded.session)
        {
            chat.sent.remove(prompt_id.as_str());
        }
        Some(forwarded)
    }

    /// Notes that `person`'s agent put `session` in its ledger: work started from the thread
    /// whose prompt runs now, unless it was started from one before.
    pub(crate) async fn ledger_put(&self, person: &PersonId, session: &SessionId) {
        if let Some(agent) = self.agent_of(person).0 {
            self.started_work(person, &agent.session_id, session).await;
        }
    }

    /// Notes that `person`'s agent `agent` started `work` now: from the thread whose prompt
    /// runs, if one does and the work has no thread yet. Kept in the database too.
    async fn started_work(&self, person: &PersonId, agent: &SessionId, work: &SessionId) {
        let Some(thread) = self.lock().chats.started_work(agent, work) else {
            return;
        };
        let (person, work) = (person.clone(), work.clone());
        let kept = blocking(&self.store, move |store| {
            store.put_work_thread(&person, &work, &thread.host, &thread.link)
        })
        .await;
        if let Err(err) = kept {
            warn!("cannot keep the thread work was started from: {err:#}");
        }
    }

    /// Follows `events` of `person`'s agent `session`, and posts what its turns end with to
    /// the chats they concern.
    fn agent_said(&self, person: &PersonId, session: &SessionId, events: &[JournalRecord]) {
        let (posts, last): (Vec<_>, _) = {
            let mut state = self.lock();
            let before = state.chats.last_thread.get(person).cloned();
            let posts = events
                .iter()
                .filter_map(|record| state.chats.follow(person, session, record.body.decode()))
                .collect();
            let last = state.chats.last_thread.get(person).cloned();
            (posts, last.filter(|last| before.as_ref() != Some(last)))
        };
        if let Some(thread) = last {
            let (store, person) = (Arc::clone(&self.store), person.clone());
            tokio::spawn(async move {
                let kept = blocking(&store, move |store| {
                    store.set_last_thread(&person, &thread.host, &thread.link)
                })
                .await;
                if let Err(err) = kept {
                    warn!("cannot keep the thread a person wrote in last: {err:#}");
                }
            });
        }
        for (thread, text, reply) in posts {
            let post = AgentPost {
                person: person.clone(),
                thread: thread.link,
                text,
                reply,
            };
            if !self
                .schedules
                .send_to(&thread.host, HubMessage::AgentPost(post))
            {
                info!(%person, host_id = %thread.host, "a bot's machine is away; a personal agent's post was dropped");
            }
        }
    }
}

impl PersonalAgents {
    /// The task loop's clock, for tests to move ahead.
    pub(crate) fn clock(&self) -> AgentClock {
        self.clock.clone()
    }

    /// Carries `text`, `person`'s reply to their task `entry`, to their agent: as the answer
    /// to the question the task waits on, else as their prompt. Either way its prompt id
    /// joins the task's `from`, and its failed checks count afresh. With `send_back`, the
    /// checking task goes back to active once the agent took the reply. The task as it is
    /// then.
    pub(crate) async fn reply_to_task(
        &self,
        person: &PersonId,
        entry: LedgerEntry,
        text: String,
        send_back: bool,
    ) -> Result<CommandResult, ErrorInfo> {
        let text = if send_back {
            format!("Sent back from checking: {text}")
        } else {
            text
        };
        let away = |message: String| ErrorInfo {
            code: ErrorCode::Unavailable,
            message,
        };
        let agent = self
            .agent_of(person)
            .0
            .filter(|agent| self.schedules.connected(&agent.host_id))
            .ok_or_else(|| {
                away("Your personal agent is away: reply again once it is back.".into())
            })?;
        // Only a question the agent asked itself: another session's goes to the agent as a
        // prompt, which the agent answers there.
        let question_id = match (entry.spec.status, entry.spec.blocked_on.as_deref()) {
            (
                LedgerStatus::Blocked,
                Some(LedgerWait::Question {
                    session_id,
                    question_id,
                }),
            ) if *session_id == agent.session_id => Some(question_id.clone()),
            _ => None,
        };
        let prompt_id = PromptId::new(ulid::Ulid::generate().to_string());
        let (answer, answered) = oneshot::channel();
        let request_id = {
            let mut state = self.lock();
            state.last_prompt += 1;
            let id = state.last_prompt;
            state.replies.insert(id, (agent.host_id.clone(), answer));
            id
        };
        let reply = TaskReply {
            request_id,
            person: person.clone(),
            session_id: agent.session_id.clone(),
            entry_id: entry.entry_id.clone(),
            text,
            question_id,
            prompt_id: prompt_id.clone(),
        };
        if !self
            .schedules
            .send_to(&agent.host_id, HubMessage::TaskReply(reply))
        {
            self.lock().replies.remove(&request_id);
            return Err(away(
                "Your personal agent's machine just went away: try again in a few minutes.".into(),
            ));
        }
        let outcome = tokio::time::timeout(REPLY_TTL, answered).await;
        self.lock().replies.remove(&request_id);
        match outcome {
            Ok(Ok(TaskReplyOutcome::Taken { .. })) => {}
            Ok(Ok(TaskReplyOutcome::Refused { reason })) => return Err(away(reason)),
            _ => {
                // A host from before P43.1 skips the message, so it never answers.
                return Err(away(
                    "Your personal agent's machine did not take the reply: it may run a herder \
                     too old for replies to tasks, so update it, or it is away"
                        .into(),
                ));
            }
        }
        // The reply is the person's, so the task's reminders go on as they were.
        let (user, id) = (UserId::new(person.as_str()), entry.entry_id.clone());
        let kept = blocking(&self.store, move |store| {
            let Some(mut entry) = store.ledger_entry(&user, &id)? else {
                return Ok(None);
            };
            let mut changed = reply_from(&mut entry, prompt_id);
            if send_back && entry.spec.status == LedgerStatus::Checking {
                entry.spec.status = LedgerStatus::Active;
                changed = true;
            }
            if changed {
                store.put_ledger_entry(&user, &entry)?;
            }
            // Its person answered: the failed checks that brought it to them count afresh.
            if entry.check_failures > 0 {
                store.set_ledger_check(&user, &id, entry.checked_by.as_ref(), 0)?;
                entry.check_failures = 0;
            }
            Ok(Some(entry))
        })
        .await
        .map_err(|err| ErrorInfo {
            code: ErrorCode::Internal,
            message: format!("{err:#}"),
        })?;
        match kept {
            Some(entry) => Ok(CommandResult::LedgerEntry { entry }),
            None => Err(ErrorInfo {
                code: ErrorCode::NotFound,
                message: "the task went away while the agent took the reply".into(),
            }),
        }
    }

    /// Notes whether `person`'s agent put a task as a machine from before tasks (P43.2) does:
    /// without the `tasks` mark.
    pub(crate) fn agent_put(&self, person: &PersonId, older: bool) {
        let mut state = self.lock();
        if older {
            state.older.insert(person.clone());
        } else {
            state.older.remove(person);
        }
    }

    /// Takes the answer of `host`, an agent's machine, to a reply to a task the hub sent it.
    pub(crate) fn replied(&self, host: &HostId, result: TaskReplyResult) {
        let mut state = self.lock();
        let sent_there = state
            .replies
            .get(&result.request_id)
            .is_some_and(|(to, _)| to == host);
        // Another machine's answer leaves the reply waiting for its own.
        if sent_there && let Some((_, answer)) = state.replies.remove(&result.request_id) {
            let _ = answer.send(result.outcome);
        }
    }

    /// Whether `person` has a personal agent to take the tasks they start: the Personal agent
    /// integration is on, and they are on the hub, so the hub keeps an agent for them, even
    /// one away or being placed again.
    pub(crate) fn takes_tasks(&self, person: &PersonId) -> bool {
        self.enabled() && self.auth.role(&UserId::new(person.as_str())).is_some()
    }

    /// Tells `person`'s agent how the check of `entry` ended: done, waiting for its person,
    /// or back to active with what failed.
    pub(crate) async fn task_checked(&self, person: &PersonId, entry: &LedgerEntry) {
        let Some(agent) = self.agent_of(person).0 else {
            return;
        };
        let note = agent_todos::checked_note(entry, &agent.session_id);
        if let Err(err) = self.send(person, note).await {
            warn!(%person, "cannot tell a personal agent how a check went: {err:#}");
        }
    }

    /// Tells `person`'s agent that they started `entry`, a native task. The note waits on the
    /// hub while the agent is away; an agent never placed yet gets none, and its task's
    /// reminders bring it there instead.
    pub(crate) async fn task_started(&self, person: &PersonId, entry: &LedgerEntry) {
        let Some(agent) = self.agent_of(person).0 else {
            info!(%person, "a task was started before the person's agent ever ran");
            return;
        };
        let note = agent_todos::started_note(entry, &agent.session_id);
        if let Err(err) = self.send(person, note).await {
            warn!(%person, "cannot tell a personal agent about a task: {err:#}");
        }
    }

    /// Keeps `prompt`, just forwarded to `person`'s agent, until it is checked for a task.
    fn keep_prompt(&self, person: &PersonId, prompt: KeptPrompt) {
        let (store, person) = (Arc::clone(&self.store), person.clone());
        tokio::spawn(async move {
            if let Err(err) = blocking(&store, move |store| {
                store.put_agent_prompt(&person, &prompt)
            })
            .await
            {
                warn!("cannot keep a message forwarded to a personal agent: {err:#}");
            }
        });
    }

    /// Forgets the forwarded message `prompt_id`, which starts no turn of its own.
    fn forget_prompt(&self, prompt_id: PromptId) {
        let store = Arc::clone(&self.store);
        tokio::spawn(async move {
            if let Err(err) =
                blocking(&store, move |store| store.forget_agent_prompt(&prompt_id)).await
            {
                warn!("cannot forget a message forwarded to a personal agent: {err:#}");
            }
        });
    }

    /// Follows what `events` of `host`'s `session` mean for the tasks, in order: the turns of
    /// the messages forwarded to it, if it is an agent, which are checked for a task once they
    /// end; and a question answered that a blocked task waits on. Read from the hub's own
    /// records, not from which agents it knows of, so it holds while it starts.
    fn follow_todos(
        self: &Arc<Self>,
        host: &HostId,
        session: &SessionId,
        events: &[JournalRecord],
    ) {
        let seen = seen(session, events);
        // A batch that says nothing for the tasks is followed again, to no effect, should the
        // hub stop before a later one.
        let (Some(last), false) = (events.last(), seen.is_empty()) else {
            return;
        };
        // A hub shutting down takes no more.
        let _ = self.following.send(Followed {
            host: host.clone(),
            session: session.clone(),
            seen,
            last: last.seq,
        });
    }

    /// Takes what [`Self::follow_todos`] sends, in order, after what the hub had not followed
    /// when it last stopped.
    async fn follow(self: Arc<Self>, mut followed: mpsc::UnboundedReceiver<Followed>) {
        let mut done: HashMap<(HostId, SessionId), u64> = HashMap::new();
        if let Err(err) = self.follow_missed(&mut done).await {
            warn!("cannot follow what the personal agents did while the hub was down: {err:#}");
        }
        while let Some(followed) = followed.recv().await {
            self.take_followed(&mut done, followed).await;
        }
    }

    /// Follows the agent sessions' events the hub had not followed when it stopped.
    async fn follow_missed(
        &self,
        done: &mut HashMap<(HostId, SessionId), u64>,
    ) -> anyhow::Result<()> {
        for (host, session, mut after) in
            blocking(&self.store, |store| store.todo_unfollowed()).await?
        {
            loop {
                let (from, of) = (host.clone(), session.clone());
                let events = blocking(&self.store, move |store| {
                    store.records(&from, &of, after, 500)
                })
                .await?;
                let Some(last) = events.last() else {
                    break;
                };
                after = last.seq;
                let followed = Followed {
                    host: host.clone(),
                    session: session.clone(),
                    seen: seen(&session, &events),
                    last: after,
                };
                self.take_followed(done, followed).await;
            }
        }
        Ok(())
    }

    /// Takes `followed`, but for what `done` says was taken already, and notes how far.
    async fn take_followed(
        &self,
        done: &mut HashMap<(HostId, SessionId), u64>,
        followed: Followed,
    ) {
        let Followed {
            host,
            session,
            seen,
            last,
        } = followed;
        let key = (host.clone(), session.clone());
        let taken = done.get(&key).copied().unwrap_or(0);
        if last <= taken {
            return;
        }
        // Only an agent's turns are its person's messages; any session's question may be one
        // a task waits on. One the hub has no summary of yet is taken for an agent.
        let (of, at) = (host.clone(), session.clone());
        let agent = blocking(&self.store, move |store| store.summary(&of, &at))
            .await
            .map_or(true, |summary| {
                summary.is_none_or(|summary| summary.personal_agent.is_some())
            });
        for (seq, seen) in seen {
            if seq <= taken || (!agent && !matches!(seen, Seen::Answered(_))) {
                continue;
            }
            let result = match seen {
                Seen::Started(typed, by, reply_to) => {
                    let session = session.clone();
                    blocking(&self.store, move |store| {
                        // Best effort: the turn's start is kept whatever becomes of it.
                        if let (Some(by), Some(reply_to)) = (&by, &reply_to)
                            && let Err(err) = joins_task(
                                store,
                                &UserId::new(by.as_str()),
                                &typed.prompt_id,
                                reply_to,
                            )
                        {
                            warn!(%session, "cannot add a reply to its task: {err:#}");
                        }
                        store.agent_prompt_started(&session, &typed, by.as_deref(), seq)
                    })
                    .await
                }
                Seen::Ended { stopped } => self.ended(&session, stopped).await,
                Seen::Aside(at) => {
                    let session = session.clone();
                    blocking(&self.store, move |store| {
                        store.agent_prompts_aside(&session, at)
                    })
                    .await
                }
                Seen::Resumed(prompt) => {
                    let session = session.clone();
                    blocking(&self.store, move |store| {
                        store.agent_prompt_resumed(&session, &prompt)
                    })
                    .await
                }
                Seen::Answered(question) => self.question_answered(session.clone(), question).await,
            };
            if let Err(err) = result {
                warn!(%session, "cannot follow a personal agent's tasks: {err:#}");
            }
        }
        done.insert(key, last);
        // Only agents' sessions are followed again after a restart.
        if !agent {
            return;
        }
        let saved = blocking(&self.store, move |store| {
            store.set_todo_followed(&host, &session, last)
        })
        .await;
        if let Err(err) = saved {
            warn!("cannot note how far the hub followed a session: {err:#}");
        }
    }

    /// Notes that a turn of `session` ended, and checks the messages forwarded to it, if it is
    /// an agent, for a task; the messages of a turn its person `stopped` are let go.
    async fn ended(&self, session: &SessionId, stopped: bool) -> anyhow::Result<()> {
        let (agent, now) = (session.clone(), self.clock.now());
        let older = self.lock().older.clone();
        let notes = blocking(&self.store, move |store| {
            let mut notes = Vec::new();
            for person in store.agent_prompts_ended(&agent, stopped)? {
                let older = older.contains(&person);
                if let Some(note) = capture(store, &person, &agent, now, older)? {
                    notes.push((person, note));
                }
            }
            Ok(notes)
        })
        .await?;
        for (person, note) in notes {
            info!(%person, "a personal agent left messages without a task");
            self.send(&person, note).await?;
        }
        Ok(())
    }

    /// Wakes the blocked tasks that wait on `question` of `session`, just answered.
    async fn question_answered(
        &self,
        session: SessionId,
        question: QuestionId,
    ) -> anyhow::Result<()> {
        let agents: HashMap<PersonId, SessionId> = self
            .lock()
            .agents
            .iter()
            .filter_map(|(person, agent)| {
                let current = agent.current.as_ref()?;
                Some((person.clone(), current.session_id.clone()))
            })
            // A person no longer on the hub gets no more notes about tasks.
            .filter(|(person, _)| self.auth.role(&UserId::new(person.as_str())).is_some())
            .collect();
        let notes = blocking(&self.store, move |store| {
            agent_todos::answered(store, &session, &question, |person| {
                agents.get(person).cloned()
            })
        })
        .await?;
        for (person, note) in notes {
            self.send(&person, note).await?;
        }
        Ok(())
    }

    /// `person`'s task `entry` just stalled: the third reminder went unheeded. P43.4 pushes
    /// the person from here.
    fn task_stalled(&self, person: &PersonId, entry: &LedgerEntry) {
        info!(%person, entry_id = %entry.entry_id, "a personal agent's task stalled");
    }

    /// `person`'s task `entry` just became blocked on them: it waits for their answer to
    /// `question`. Called once per question. P43.4 pushes the person from here.
    fn task_needs_person(&self, person: &PersonId, entry: &LedgerEntry, question: &QuestionId) {
        info!(%person, entry_id = %entry.entry_id, %question, "a personal agent's task waits on its person");
    }

    /// One look at every running agent's tasks and the messages forwarded to it: the notes
    /// they are owed.
    async fn todos(&self) -> anyhow::Result<()> {
        if !self.enabled() {
            return Ok(());
        }
        let agents: Vec<(PersonId, LedgerSession, bool)> = {
            let state = self.lock();
            state
                .agents
                .iter()
                .filter_map(|(person, agent)| {
                    let current = agent.current.as_ref()?;
                    let older = state.older.contains(person);
                    Some((person.clone(), current.clone(), older))
                })
                .collect()
        };
        let now = self.clock.now();
        for (person, current, older) in agents {
            // A person no longer on the hub gets no more reminders.
            if self.auth.role(&UserId::new(person.as_str())).is_none() {
                continue;
            }
            // One person's trouble holds up nobody else's tasks.
            if let Err(err) = self.todos_of(&person, &current, older, now).await {
                warn!(%person, "cannot keep a personal agent on its tasks: {err:#}");
            }
        }
        Ok(())
    }

    /// One look at `person`'s tasks, for their agent at `current`.
    async fn todos_of(
        &self,
        person: &PersonId,
        current: &LedgerSession,
        older: bool,
        now: herder_protocol::Timestamp,
    ) -> anyhow::Result<()> {
        {
            let resend = {
                let mut state = self.lock();
                let due = state
                    .busy
                    .get(person)
                    .is_some_and(|at| *at <= Instant::now());
                if due {
                    state.busy.remove(person);
                }
                due
            };
            if resend && self.schedules.connected(&current.host_id) {
                self.resend(person, current).await?;
            }
            let (owner, agent) = (person.clone(), current.session_id.clone());
            let (swept, captured) = blocking(&self.store, move |store| {
                let swept = agent_todos::sweep(store, &owner, &agent, now)?;
                let captured = capture(store, &owner, &agent, now, older)?;
                Ok((swept, captured))
            })
            .await?;
            for note in swept.notes.into_iter().chain(captured) {
                self.send(person, note).await?;
            }
            for entry in &swept.stalled {
                self.task_stalled(person, entry);
            }
            for (entry, question) in &swept.need_person {
                self.task_needs_person(person, entry, question);
            }
        }
        Ok(())
    }
}

impl Chats {
    /// Notes that a prompt from `thread` answered the question the agent `agent` asked: its
    /// running turn answers there, as one the thread started.
    fn answered(&mut self, agent: &SessionId, thread: &Thread) {
        let Some(chat) = self.agents.get_mut(agent) else {
            return;
        };
        chat.question = None;
        chat.failed = false;
        chat.source = Source::Thread(thread.clone());
    }

    /// Notes that the agent `agent` started `work` now: from the thread whose prompt runs, if
    /// one does and the work has no thread yet. The thread it notes, if any.
    fn started_work(&mut self, agent: &SessionId, work: &SessionId) -> Option<Thread> {
        if self.work.contains_key(work) {
            return None;
        }
        let Some(Chat {
            source: Source::Thread(thread),
            ..
        }) = self.agents.get(agent)
        else {
            return None;
        };
        self.work.insert(work.clone(), thread.clone());
        Some(thread.clone())
    }

    /// Follows `body`, of `person`'s agent `session`: what it posts in a chat, if anything,
    /// with the thread, and whether it answers a prompt from there.
    fn follow(
        &mut self,
        person: &PersonId,
        session: &SessionId,
        body: EventBody,
    ) -> Option<(Thread, String, bool)> {
        let chat = self.agents.entry(session.clone()).or_default();
        match body {
            // The turn answers once the agent went on with it, so its end posts nothing.
            EventBody::ItemAdded { item } if aside::set_aside(&item).is_some() => {
                let of = aside::set_aside(&item).unwrap_or_default().to_owned();
                let source = std::mem::take(&mut chat.source);
                let replied = std::mem::take(&mut chat.replied);
                chat.aside
                    .insert(of, (source, chat.message.take(), replied));
                None
            }
            EventBody::ItemAdded { item } if item.parent_call_id.is_none() => match item.body {
                ItemBody::UserMessage { .. } => {
                    chat.message = None;
                    chat.failed = false;
                    chat.replied = false;
                    let of = item.agent_message.as_ref().and_then(aside::resumed);
                    if let Some(of) = of {
                        // Not known after a restart of the hub: it posts nothing then, rather
                        // than in a thread that did not ask.
                        (chat.source, chat.message, chat.replied) =
                            chat.aside.remove(of).unwrap_or_default();
                        return None;
                    }
                    chat.source = match item.agent_message {
                        Some(message) => Source::Note(message.sender_session_id),
                        None => match chat.sent.remove(item.id.as_str()) {
                            Some(thread) => {
                                self.last_thread.insert(person.clone(), thread.clone());
                                Source::Thread(thread)
                            }
                            None => Source::Person,
                        },
                    };
                    None
                }
                // A reply is posted as it comes, where the turn's answer goes; the first in its
                // prompt's thread answers it.
                ItemBody::AssistantMessage { text } if item.reply_to.is_some() => {
                    if text.trim().is_empty() || text.trim() == QUIET {
                        return None;
                    }
                    // What it said on the way to a reply is not what the turn came to.
                    chat.message = None;
                    let (thread, reply) = match &chat.source {
                        Source::Thread(thread) => (thread, !chat.replied),
                        Source::Note(about) => (
                            self.work
                                .get(about)
                                .or_else(|| self.last_thread.get(person))?,
                            false,
                        ),
                        Source::Person => return None,
                    };
                    if reply {
                        chat.replied = true;
                    }
                    let quote = item.reply_to.and_then(|reply_to| reply_to.quote);
                    Some((thread.clone(), reply_post(quote.as_deref(), &text), reply))
                }
                ItemBody::AssistantMessage { text } => {
                    // A thread that waits for an answer gets what was said before it.
                    let quiet = text.trim() == QUIET;
                    if !(quiet && matches!(chat.source, Source::Thread(_))) {
                        chat.message = Some(text);
                    }
                    None
                }
                _ => None,
            },
            EventBody::QuestionAsked {
                question_id,
                text,
                choices,
                ..
            } => {
                let (thread, reply) = match &chat.source {
                    Source::Thread(thread) => (thread, true),
                    Source::Note(about) => (
                        self.work
                            .get(about)
                            .or_else(|| self.last_thread.get(person))?,
                        false,
                    ),
                    Source::Person => return None,
                };
                chat.question = Some((question_id, thread.clone()));
                Some((thread.clone(), question_text(&text, &choices), reply))
            }
            EventBody::QuestionAnswered { question_id, .. } => {
                if chat
                    .question
                    .as_ref()
                    .is_some_and(|(open, _)| *open == question_id)
                {
                    chat.question = None;
                }
                None
            }
            EventBody::TurnCompleted { .. } => {
                chat.question = None;
                let message = chat.message.take();
                let message = message.filter(|message| message.trim() != QUIET);
                let replied = std::mem::take(&mut chat.replied);
                match std::mem::take(&mut chat.source) {
                    // Its replies answered the thread already.
                    Source::Thread(thread) if replied => Some((thread, message?, false)),
                    Source::Thread(thread) => {
                        Some((thread, message.unwrap_or_else(|| "Done.".into()), true))
                    }
                    Source::Note(about) => {
                        let thread = self
                            .work
                            .get(&about)
                            .or_else(|| self.last_thread.get(person))?;
                        Some((thread.clone(), message?, false))
                    }
                    Source::Person => None,
                }
            }
            EventBody::TurnFailed { error, .. } => {
                chat.message = None;
                chat.question = None;
                // One tried again, or set aside until it is, still answers whom it did.
                let (source, replied) = match retried(&error) {
                    true => (chat.source.clone(), chat.replied),
                    false => (
                        std::mem::take(&mut chat.source),
                        std::mem::take(&mut chat.replied),
                    ),
                };
                let told = std::mem::replace(&mut chat.failed, true);
                let Source::Thread(thread) = source else {
                    return None;
                };
                if told && retried(&error) {
                    return None;
                }
                let text = format!(
                    "Your personal agent stopped on an error: {}",
                    quote(&error.message)
                );
                Some((thread, text, !replied))
            }
            EventBody::TurnInterrupted { .. } => {
                chat.message = None;
                chat.question = None;
                let replied = std::mem::take(&mut chat.replied);
                let Source::Thread(thread) = std::mem::take(&mut chat.source) else {
                    return None;
                };
                Some((thread, "Stopped.".into(), !replied))
            }
            _ => None,
        }
    }
}

/// A `reply` of the agent's as a chat shows it: the words it answers quoted on the line before
/// it.
fn reply_post(quote: Option<&str>, text: &str) -> String {
    match quote.map(str::trim).filter(|quote| !quote.is_empty()) {
        Some(quote) => format!("> {quote}\n\n{}", text.trim()),
        None => text.trim().to_owned(),
    }
}

/// A question the agent asks its person, as a chat shows it: with its choices, and how to
/// answer.
fn question_text(text: &str, choices: &[String]) -> String {
    let mut out = text.trim().to_owned();
    if !choices.is_empty() {
        out.push('\n');
        for choice in choices {
            out.push_str(&format!("\n• {choice}"));
        }
    }
    out.push_str("\n\nReply here to answer.");
    out
}

/// The hub's answer that no agent took the prompt or stop `request_id`, with why.
fn refused(request_id: u64, message: String) -> HubMessage {
    HubMessage::AgentPromptResult(AgentPromptResult {
        request_id,
        outcome: AgentPromptOutcome::Refused { message },
    })
}

/// The person whose live agent `summary` is: marked as theirs, and neither archived nor moved.
fn live_agent(summary: &SessionSummary) -> Option<PersonId> {
    let live = !matches!(
        summary.status,
        SessionStatus::Archived | SessionStatus::Moved
    );
    summary.personal_agent.clone().filter(|_| live)
}

/// Whether `record`, of `body`, is a prompt someone wrote, not an agent's message.
fn direct(record: &JournalRecord, body: &EventBody) -> bool {
    record.by.is_some()
        && matches!(body, EventBody::ItemAdded { item }
            if item.parent_call_id.is_none()
                && item.agent_message.is_none()
                && matches!(item.body, ItemBody::UserMessage { .. }))
}

/// Whether `host`'s `session` was prompted before `seq`.
fn prompted_before(
    store: &HubStore,
    host: &HostId,
    session: &SessionId,
    seq: herder_protocol::Seq,
) -> super::store::Result<bool> {
    let before = usize::try_from(seq.saturating_sub(1)).unwrap_or(usize::MAX);
    Ok(store
        .records(host, session, 0, before)?
        .into_iter()
        .any(|record| {
            matches!(record.body.decode(), EventBody::ItemAdded { item }
                if item.parent_call_id.is_none()
                    && matches!(item.body, ItemBody::UserMessage { .. }))
        }))
}

/// Follows a session's turn: its prompt's relay depth and its latest message.
fn follow(turn: &mut Turn, body: &EventBody) {
    match body {
        EventBody::TurnStarted { .. } => turn.message = None,
        EventBody::ItemAdded { item } if item.parent_call_id.is_none() => match &item.body {
            ItemBody::UserMessage { .. } => {
                turn.hops = item
                    .agent_message
                    .as_ref()
                    .map_or(0, |message| message.hop_count);
            }
            ItemBody::AssistantMessage { text } => turn.message = Some(text.clone()),
            _ => {}
        },
        _ => {}
    }
}

/// The request `body` asks someone to answer, if it does.
pub(crate) fn asks(body: &EventBody) -> Option<NoteRequest> {
    match body {
        EventBody::QuestionAsked { question_id, .. } => Some(NoteRequest::Question {
            question_id: question_id.clone(),
        }),
        EventBody::ApprovalRequested { approval_id, .. } => Some(NoteRequest::Approval {
            approval_id: approval_id.clone(),
        }),
        _ => None,
    }
}

/// The id of the note about event `seq` of `session`.
fn note_id(session: &SessionId, seq: u64) -> String {
    format!("herder-note:{session}:{seq}")
}

/// The request the note `message` is about, if it is about one.
pub(crate) fn asked_in(message: &AgentMessage) -> Option<&NoteRequest> {
    message.note.as_ref()?.request.as_ref()
}

/// The requests that `body`, event `seq` of its session, resolves, if it resolves any.
pub(crate) fn resolves(seq: u64, body: &EventBody) -> Option<ResolvedRequests> {
    let request = match body {
        EventBody::QuestionAnswered { question_id, .. } => NoteRequest::Question {
            question_id: question_id.clone(),
        },
        EventBody::ApprovalResolved { approval_id, .. } => NoteRequest::Approval {
            approval_id: approval_id.clone(),
        },
        EventBody::TurnCompleted { .. }
        | EventBody::TurnFailed { .. }
        | EventBody::TurnInterrupted { .. } => {
            return Some(ResolvedRequests::Turn { ended_seq: seq });
        }
        _ => return None,
    };
    Some(ResolvedRequests::Request { request })
}

/// Whether `resolved` settles `asked`, a request its session made with event `seq`, if there
/// is one.
fn settles(resolved: &ResolvedRequests, asked: Option<&NoteRequest>, seq: u64) -> bool {
    match resolved {
        ResolvedRequests::Request { request } => asked == Some(request),
        ResolvedRequests::Turn { ended_seq } => asked.is_some() && seq < *ended_seq,
    }
}

/// Whether the note `message` is about a request that `resolved`, of the session it is from,
/// settles. One that does not say which event it is about is about none before it.
pub(crate) fn withdrawn(message: &AgentMessage, resolved: &ResolvedRequests) -> bool {
    let seq = message.message_id.rsplit(':').next();
    let seq = seq.and_then(|seq| seq.parse().ok()).unwrap_or(u64::MAX);
    settles(resolved, asked_in(message), seq)
}

/// What a note about `body`, of `summary`'s session, says in a line for the person: "PR 1342
/// helper finished".
fn note_line(summary: &SessionSummary, body: &EventBody, helper: bool) -> String {
    let kind = if helper { "helper" } else { "session" };
    let unnamed = summary.prs.is_empty() && summary.title.is_none() && summary.task.is_none();
    let name = match (
        summary.prs.last(),
        summary.title.as_ref().or(summary.task.as_ref()),
    ) {
        (Some(pr), _) => format!("PR {} {kind}", pr.number),
        (None, Some(title)) => format!("{title} ({kind})"),
        (None, None) => format!("A {kind}"),
    };
    match body {
        EventBody::TurnFailed { .. } => format!("{name} stopped on an error"),
        EventBody::QuestionAsked { .. } => format!("{name} asked a question"),
        EventBody::ApprovalRequested { .. } => format!("{name} asked for approval"),
        EventBody::ItemAdded { .. } if unnamed => format!("You wrote to a {kind}"),
        EventBody::ItemAdded { .. } => format!("You wrote to {name}"),
        _ => format!("{name} finished"),
    }
}

/// The note an event of `summary`'s session makes for an agent watching it, if any: `wrote`
/// when the agent's person sent it, `helper` when the session is the agent's own child.
fn note_text(
    summary: &SessionSummary,
    host: &HostId,
    body: &EventBody,
    turn: &Turn,
    wrote: bool,
    helper: bool,
) -> Option<String> {
    let session = &summary.session_id;
    let name = match (&summary.title, &summary.task) {
        (Some(title), _) | (None, Some(title)) => format!(" \"{title}\""),
        (None, None) => String::new(),
    };
    let what = if helper {
        format!("Your helper {session}{name}")
    } else {
        format!("Session {session}{name} on {host}")
    };
    let prs = summary
        .prs
        .iter()
        .map(|pr| format!("{} ({:?})", pr.url, pr.state).to_lowercase())
        .collect::<Vec<_>>();
    let text = match body {
        EventBody::TurnCompleted { .. } => {
            let mut text = format!("[herder] {what} finished a turn");
            if let Some(message) = &turn.message {
                text.push_str(&format!(". Its final message: {}", quote(message)));
            }
            if !prs.is_empty() {
                text.push_str(&format!(". Its pull requests: {}", prs.join(", ")));
            }
            text.push_str(
                ". Update its ledger entry. Tell your person only when the work is done \
                 (merged, deployed), blocked, or needs their decision.",
            );
            text
        }
        EventBody::TurnFailed { error, .. } => format!(
            "[herder] {what} stopped on an error: {}. Retry it, work around it, or tell your \
             person when it blocks the work.",
            quote(&error.message)
        ),
        EventBody::QuestionAsked {
            question_id,
            text,
            choices,
            multi_select,
            routed_to,
            ..
        } => {
            let mut note = format!(
                "[herder] {what} asks (question_id {question_id}): {}",
                quote(text)
            );
            if !choices.is_empty() {
                let listed: Vec<String> = choices
                    .iter()
                    .enumerate()
                    .map(|(index, choice)| format!("{index}. {choice}"))
                    .collect();
                note.push_str(&format!(
                    " Choices{}: {}",
                    if *multi_select {
                        ", several allowed"
                    } else {
                        ""
                    },
                    listed.join("; ")
                ));
            }
            note.push_str(&answer_how(
                helper && *routed_to == Route::Primary,
                "question",
            ));
            note
        }
        EventBody::ApprovalRequested {
            approval_id,
            summary: asked,
            routed_to,
            ..
        } => {
            let mut note = format!(
                "[herder] {what} asks to run (approval_id {approval_id}): {}",
                quote(asked)
            );
            note.push_str(&answer_how(
                helper && *routed_to == Route::Primary,
                "approval",
            ));
            note
        }
        EventBody::ItemAdded { item } if wrote && item.agent_message.is_none() => {
            let ItemBody::UserMessage { text, .. } = &item.body else {
                return None;
            };
            format!(
                "[herder] Your person wrote to {} directly: {}. Update its ledger entry if this \
                 changes the work; do not answer it for them.",
                what.trim_start_matches("Your helper ")
                    .trim_start_matches("Session "),
                quote(text)
            )
        }
        _ => return None,
    };
    Some(text)
}

/// How to answer a question or approval of the session: an approval the agent always
/// decides itself; a question about what its person gets it asks them first.
fn answer_how(helper: bool, kind: &str) -> String {
    let with = if helper {
        "`answer`".to_owned()
    } else {
        format!("`command` and `answer_{kind}` for that session")
    };
    if kind == "approval" {
        format!(
            " Decide it yourself with {with}: allow what the work needs, deny what is \
             destructive outside the work, and say why in one line. Never pass a tool approval \
             to your person."
        )
    } else {
        format!(
            " Answer it yourself with {with} when it is about how the work is done. Only when \
             it is about what your person gets (scope, product behaviour, UX trade-offs), ask \
             them as your own question, then answer it with what they said."
        )
    }
}

/// `text` cut to [`QUOTED`] characters, on one line.
fn quote(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= QUOTED {
        return line;
    }
    let cut: String = line.chars().take(QUOTED).collect();
    format!("{cut}…")
}

/// The first prompt of `person`'s agent: what it is, its ledger and memory, and the recent
/// conversation of `previous`, the agent it carries on from.
fn seed(
    store: &HubStore,
    person: &UserId,
    previous: Option<&LedgerSession>,
) -> super::store::Result<String> {
    let (default_name, prompt) = store.agent_defaults()?;
    let name = store.agent_name(person)?.unwrap_or(default_name);
    let ledger = store.ledger(person)?;
    let facts = store.personal_facts(person)?;
    let recent = match previous {
        Some(previous) => recent(store, previous)?,
        None => Vec::new(),
    };
    Ok(seed_text(
        &name,
        &prompt,
        &ledger,
        &facts,
        &recent,
        previous.is_some(),
    ))
}

/// The recent conversation of the agent `previous`, oldest first, as lines of who said what.
fn recent(store: &HubStore, previous: &LedgerSession) -> super::store::Result<Vec<String>> {
    let held = store.held(&previous.host_id, &previous.session_id)?;
    let from = held.saturating_sub(RECENT_EVENTS as u64);
    let records = store.records(&previous.host_id, &previous.session_id, from, RECENT_EVENTS)?;
    let items: Vec<_> = records
        .into_iter()
        .filter_map(|record| match record.body.decode() {
            EventBody::ItemAdded { item } => Some(item),
            _ => None,
        })
        .collect();
    Ok(crate::handoff::transcript(items, RECENT_TOKENS)
        .into_iter()
        .filter_map(|item| match item.body {
            ItemBody::UserMessage { text, .. } if item.agent_message.is_some() => {
                Some(format!("note: {}", quote(&text)))
            }
            ItemBody::UserMessage { text, .. } => Some(format!("person: {}", quote(&text))),
            ItemBody::AssistantMessage { text } => Some(format!("you: {}", quote(&text))),
            _ => None,
        })
        .collect())
}

fn seed_text(
    name: &str,
    prompt: &str,
    ledger: &[LedgerEntry],
    facts: &[PersonalFact],
    recent: &[String],
    moved: bool,
) -> String {
    let mut text = format!(
        "[herder] You are {name}, your person's personal agent. herder's instructions for \
         this session say how you run their work. "
    );
    text.push_str(if moved {
        "Your machine went away, so you carry on here, on another machine, from your ledger, \
         your memory and your recent conversation below. Nothing needs saying to your person \
         about the move."
    } else {
        "You start now. Reply with one short line: who you are and that you are ready."
    });
    if !prompt.is_empty() {
        text.push_str(&format!("\n\nThe hub's agent prompt:\n{prompt}"));
    }
    text.push_str("\n\nYour ledger:");
    if ledger.is_empty() {
        text.push_str(" empty.");
    }
    for entry in ledger {
        let spec = &entry.spec;
        let status = match spec.status {
            LedgerStatus::Open => "open",
            LedgerStatus::Active => "active",
            LedgerStatus::Checking => "checking",
            LedgerStatus::Blocked => "blocked",
            LedgerStatus::Done => "done",
            LedgerStatus::Dropped => "dropped",
        };
        text.push_str(&format!(
            "\n- [{status}] {} ({})",
            spec.goal, entry.entry_id
        ));
        for session in &spec.sessions {
            text.push_str(&format!(
                ", session {} on {}",
                session.session_id, session.host_id
            ));
        }
        for (label, list) in [
            ("decisions", &spec.decisions),
            ("PRs", &spec.prs),
            ("open questions", &spec.open_questions),
        ] {
            if !list.is_empty() {
                text.push_str(&format!("; {label}: {}", list.join(" | ")));
            }
        }
    }
    text.push_str("\n\nWhat you know about your person:");
    if facts.is_empty() {
        text.push_str(" nothing yet.");
    }
    for fact in facts {
        text.push_str(&format!("\n- {} ({})", fact.text, fact.id));
    }
    if !recent.is_empty() {
        text.push_str("\n\nYour recent conversation, condensed:\n");
        text.push_str(&recent.join("\n"));
    }
    text
}

/// Adds the reply `prompt_id` to the messages `entry` came from, unless it is there already or
/// would take the entry over its cap: the reply still went, only unlisted. Whether it was added.
fn reply_from(entry: &mut LedgerEntry, prompt_id: PromptId) -> bool {
    if entry.spec.from.contains(&prompt_id) {
        return false;
    }
    entry.spec.from.push(prompt_id);
    if entry.spec.text_len() > herder_protocol::MAX_LEDGER_ENTRY_BYTES {
        entry.spec.from.pop();
        return false;
    }
    true
}

/// A person's message `prompt`, sent as a reply to `reply_to`, joins the `from` of the task it
/// is about: the one the reply names, else the only one that came from the message it answers.
/// The task's reminders go on as they were, as for `reply_to_task`.
fn joins_task(
    store: &mut HubStore,
    person: &UserId,
    prompt: &PromptId,
    reply_to: &ReplyTo,
) -> super::store::Result<()> {
    let answered = PromptId::new(reply_to.item_id.as_str());
    let mut ledger = store.ledger(person)?.into_iter();
    let entry = match &reply_to.task {
        Some(task) => ledger.find(|entry| entry.entry_id == *task),
        None => {
            let mut from = ledger.filter(|entry| entry.spec.from.contains(&answered));
            match (from.next(), from.next()) {
                (Some(entry), None) => Some(entry),
                _ => None,
            }
        }
    };
    if let Some(mut entry) = entry
        && reply_from(&mut entry, prompt.clone())
    {
        store.put_ledger_entry(person, &entry)?;
    }
    Ok(())
}

/// What `events` of `session` say about its turns and questions, for the tasks.
fn seen(session: &SessionId, events: &[JournalRecord]) -> Vec<(u64, Seen)> {
    events
        .iter()
        .filter_map(|record| {
            let seen = match record.body.decode() {
                EventBody::ItemAdded { item } if aside::set_aside(&item).is_some() => {
                    Seen::Aside(record.at)
                }
                EventBody::ItemAdded { item }
                    if item
                        .agent_message
                        .as_ref()
                        .is_some_and(|message| aside::resumed(message).is_some()) =>
                {
                    let of = item.agent_message.as_ref().and_then(aside::resumed);
                    Seen::Resumed(PromptId::new(of.unwrap_or_default()))
                }
                EventBody::ItemAdded { item }
                    if item.parent_call_id.is_none()
                        && item.agent_message.is_none()
                        && item.follow_up.is_none() =>
                {
                    let ItemBody::UserMessage { text, .. } = &item.body else {
                        return None;
                    };
                    let typed = agent_todos::kept_prompt(
                        PromptId::new(item.id.as_str()),
                        session.clone(),
                        text,
                        record.at,
                    );
                    let by = record.by.as_ref().map(|by| by.as_str().to_owned());
                    Seen::Started(typed, by, item.reply_to.clone().map(|reply_to| *reply_to))
                }
                // A turn its session retries, failed over to another account or waiting for its
                // limit to reset, goes on: the message it runs has not had its answer yet.
                EventBody::TurnFailed { error, .. } if retried(&error) => return None,
                EventBody::TurnCompleted { .. } | EventBody::TurnFailed { .. } => {
                    Seen::Ended { stopped: false }
                }
                EventBody::TurnInterrupted { .. } => Seen::Ended { stopped: true },
                EventBody::QuestionAnswered { question_id, .. } => Seen::Answered(question_id),
                _ => return None,
            };
            Some((record.seq, seen))
        })
        .collect()
}

/// [`agent_todos::capture`] for `person`'s agent `agent`; when it runs on an older machine,
/// which fills in no `from`, its messages are let go instead of all coming back in notes.
fn capture(
    store: &mut HubStore,
    person: &PersonId,
    agent: &SessionId,
    now: herder_protocol::Timestamp,
    older: bool,
) -> super::store::Result<Option<AgentNote>> {
    if !older {
        return agent_todos::capture(store, person, agent, now);
    }
    let prompts: Vec<PromptId> = store
        .agent_prompts(person)?
        .into_iter()
        .map(|prompt| prompt.prompt_id)
        .collect();
    store.forget_agent_prompts(person, &prompts)?;
    Ok(None)
}

/// Whether a turn that failed with `error` may be tried again by its session: a spent limit or
/// an unreachable endpoint fails over to another account, or waits for the limit to reset, and
/// a refused login puts the prompt back until the account is logged in again. The journal does
/// not say whether it was, so one that was not stays started until its session's next turn
/// ends, or a day passes ([`agent_todos::RUNNING`]).
pub(crate) fn retried(error: &herder_protocol::TurnError) -> bool {
    matches!(
        error.class,
        herder_protocol::ErrorClass::LimitReached
            | herder_protocol::ErrorClass::Unreachable
            | herder_protocol::ErrorClass::Auth
    )
}

#[cfg(test)]
mod tests {
    use herder_protocol::{FactId, LedgerEntryId, LedgerEntrySpec, Timestamp};

    use super::*;

    #[tokio::test]
    async fn a_name_goes_once_to_each_connection_of_the_agents_machine() {
        let dir = tempfile::tempdir().unwrap();
        let auth = Arc::new(Auth::open(dir.path()).unwrap());
        let store = HubStore::open(dir.path().join("hub.db")).unwrap();
        let store = Arc::new(Mutex::new(store));
        let schedules = Arc::new(Schedules::new(
            Arc::clone(&store),
            Arc::clone(&auth),
            Arc::default(),
        ));
        let agents = PersonalAgents::new(Arc::clone(&schedules), auth, store);
        let person = PersonId::new("ann");
        let agent = LedgerSession {
            session_id: SessionId::new("s1"),
            host_id: HostId::new("mac"),
        };
        let told = HubMessage::NamePersonalAgent(PersonalAgentNamed {
            session_id: agent.session_id.clone(),
            name: herder_protocol::DEFAULT_AGENT_NAME.into(),
        });
        let (_, mut first) = schedules.connect(&agent.host_id);
        for _ in 0..2 {
            agents.name(&person, &agent, None).await.unwrap();
        }
        assert_eq!(first.try_recv().unwrap(), told);
        assert!(first.try_recv().is_err());

        // It connects again before the hub saw it gone: what it was told may be lost.
        let (_, mut second) = schedules.connect(&agent.host_id);
        agents.name(&person, &agent, None).await.unwrap();
        assert_eq!(second.try_recv().unwrap(), told);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn what_the_hub_stored_and_never_followed_is_followed_once_it_starts() {
        use herder_protocol::{
            Batch, Item, ItemBody, ItemId, JournalRecord, RawEventBody, SessionSummary, TurnId,
        };
        let dir = tempfile::tempdir().unwrap();
        let auth = Arc::new(Auth::open(dir.path()).unwrap());
        let mut store = HubStore::open(dir.path().join("hub.db")).unwrap();
        let (ann, host, agent) = (
            PersonId::new("ann"),
            HostId::new("mac"),
            SessionId::new("agent"),
        );
        let summary = SessionSummary {
            session_id: agent.clone(),
            project_id: herder_protocol::ProjectId::new("p"),
            chat: true,
            repo: "/repo".into(),
            branch: None,
            status: SessionStatus::Running,
            prs: Vec::new(),
            parent: None,
            parent_host: None,
            task: None,
            title: None,
            summary: None,
            head_seq: 3,
            updated_at: Timestamp::now(),
            origin: None,
            personal_agent: Some(ann.clone()),
            schedule_run: None,
        };
        store.put_summary(&host, &summary).unwrap();
        // Ann's messages to her agent, stored as the hub stopped: the hub's own first one,
        // and one she typed in the app, whose turn has not ended.
        let event = |seq, body: EventBody| JournalRecord {
            seq,
            at: Timestamp::now(),
            by: Some(UserId::new("ann")),
            body: RawEventBody::encode(&body).unwrap(),
        };
        let typed = |id: &str, text: &str| EventBody::ItemAdded {
            item: Item {
                agent_message: None,
                follow_up: None,
                parent_call_id: None,
                reply_to: None,
                id: ItemId::new(id),
                turn_id: TurnId::new(id),
                body: ItemBody::UserMessage {
                    text: text.into(),
                    attachments: Vec::new(),
                },
            },
        };
        let batch = Batch {
            session_id: agent.clone(),
            events: vec![
                event(1, typed("p1", "Start.")),
                event(
                    2,
                    EventBody::TurnCompleted {
                        turn_id: TurnId::new("p1"),
                        usage: None,
                    },
                ),
                event(3, typed("p3", "Rename the app.")),
            ],
        };
        store.append(&host, &batch).unwrap();
        let store = Arc::new(Mutex::new(store));
        let schedules = Arc::new(Schedules::new(
            Arc::clone(&store),
            Arc::clone(&auth),
            Arc::default(),
        ));
        let agents = Arc::new(PersonalAgents::new(schedules, auth, Arc::clone(&store)));

        // Started, the hub follows them: the typed message waits for its turn's end.
        let mut done = HashMap::new();
        agents.follow_missed(&mut done).await.unwrap();
        let kept = store.lock().unwrap().agent_prompts(&ann).unwrap();
        let ids: Vec<&str> = kept
            .iter()
            .map(|prompt| prompt.prompt_id.as_str())
            .collect();
        assert_eq!(ids, ["p3"]);
        // Once followed, never again.
        assert!(store.lock().unwrap().todo_unfollowed().unwrap().is_empty());

        // A session that is no agent's: its turns are nobody's messages, and nothing of it is
        // kept to follow again.
        let mut work = summary.clone();
        work.session_id = SessionId::new("work");
        work.personal_agent = None;
        store.lock().unwrap().put_summary(&host, &work).unwrap();
        let events = vec![
            event(1, typed("w1", "Start.")),
            event(2, typed("w2", "Go on.")),
        ];
        let followed = Followed {
            host: host.clone(),
            session: work.session_id.clone(),
            seen: seen(&work.session_id, &events),
            last: 2,
        };
        agents.take_followed(&mut done, followed).await;
        let store = store.lock().unwrap();
        assert_eq!(store.agent_prompts(&ann).unwrap().len(), 1);
        let kept =
            store.count_for_test("SELECT COUNT(*) FROM todo_followed WHERE session_id = 'work'");
        assert_eq!(kept, 0);
    }

    #[test]
    fn an_agent_on_an_older_machine_gets_no_capture_note() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = HubStore::open(dir.path().join("hub.db")).unwrap();
        let (ada, agent) = (PersonId::new("ada"), SessionId::new("agent"));
        let t0: Timestamp = "2027-01-15T08:00:00Z".parse().unwrap();
        let ended = |id: &str, store: &mut HubStore| {
            let mut prompt =
                agent_todos::kept_prompt(PromptId::new(id), agent.clone(), "Fix it.", t0);
            prompt.state = crate::hub::store::agent_todos::PromptState::Ended;
            store.put_agent_prompt(&ada, &prompt).unwrap();
        };
        // Its puts fill in no `from`: its messages are let go, not all noted back.
        ended("p1", &mut store);
        assert!(
            capture(&mut store, &ada, &agent, t0, true)
                .unwrap()
                .is_none()
        );
        assert!(store.agent_prompts(&ada).unwrap().is_empty());
        // On a machine that knows tasks, a message no task came from is noted.
        ended("p2", &mut store);
        let note = capture(&mut store, &ada, &agent, t0, false)
            .unwrap()
            .unwrap();
        assert!(note.text.contains("p2"), "{}", note.text);
    }

    #[test]
    fn a_turn_its_session_may_try_again_has_not_ended() {
        use herder_protocol::{ErrorClass, JournalRecord, RawEventBody, TurnError, TurnId};
        let session = SessionId::new("agent");
        let failed = |class| EventBody::TurnFailed {
            turn_id: TurnId::new("t1"),
            error: TurnError {
                class,
                message: "no".into(),
            },
        };
        let ends = |body: EventBody| {
            let record = JournalRecord {
                seq: 1,
                at: Timestamp::now(),
                by: None,
                body: RawEventBody::encode(&body).unwrap(),
            };
            match seen(&session, &[record]).pop() {
                Some((_, Seen::Ended { stopped })) => Some(stopped),
                _ => None,
            }
        };
        // Failed over, waiting for a limit to reset, or for its account's login.
        for class in [
            ErrorClass::LimitReached,
            ErrorClass::Unreachable,
            ErrorClass::Auth,
        ] {
            assert_eq!(ends(failed(class)), None, "{class:?}");
        }
        for class in [ErrorClass::Transient, ErrorClass::Fatal] {
            assert_eq!(ends(failed(class)), Some(false), "{class:?}");
        }
        let stopped = EventBody::TurnInterrupted {
            turn_id: TurnId::new("t1"),
        };
        assert_eq!(ends(stopped), Some(true));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn one_persons_broken_ledger_holds_up_nobody_elses_reminders() {
        use crate::auth::authenticator::enroll_known;
        use herder_protocol::Role;
        let dir = tempfile::tempdir().unwrap();
        let auth = Arc::new(Auth::open(dir.path()).unwrap());
        enroll_known(&auth, "alice", Role::Owner, "fp-alice");
        enroll_known(&auth, "bob", Role::Member, "fp-bob");
        let person = |name: &str| {
            auth.people()
                .into_iter()
                .find(|person| person.name == name)
                .unwrap()
                .person_id
        };
        let (alice, bob) = (person("alice"), person("bob"));
        let mut store = HubStore::open(dir.path().join("hub.db")).unwrap();
        store.set_personal_agent_enabled(true).unwrap();
        // Each has a task nobody worked on for an hour; alice's no longer reads back.
        let hour_ago = Timestamp::now()
            .checked_sub(jiff::SignedDuration::from_hours(1))
            .unwrap();
        for (who, id) in [(&alice, "e-alice"), (&bob, "e-bob")] {
            let entry = LedgerEntry {
                entry_id: LedgerEntryId::new(id),
                spec: LedgerEntrySpec {
                    goal: "Write the notes".into(),
                    sessions: Vec::new(),
                    status: LedgerStatus::Open,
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
                created_at: hour_ago,
                updated_at: hour_ago,
                stalled: false,
                write_backs: Vec::new(),
                answered_at: None,
                seen_at: None,
                checked_by: None,
                check_failures: 0,
            };
            let user = UserId::new(who.as_str());
            assert!(store.put_ledger_entry(&user, &entry).unwrap());
        }
        store.execute_for_test(
            "UPDATE ledger_entries SET decisions = 'not json' WHERE entry_id = 'e-alice'",
        );
        let store = Arc::new(Mutex::new(store));
        let schedules = Arc::new(Schedules::new(
            Arc::clone(&store),
            Arc::clone(&auth),
            Arc::default(),
        ));
        let agents = PersonalAgents::new(schedules, auth, Arc::clone(&store));
        for (who, session) in [(&alice, "agent-alice"), (&bob, "agent-bob")] {
            let agent = Agent {
                current: Some(LedgerSession {
                    session_id: SessionId::new(session),
                    host_id: HostId::new("mac"),
                }),
                ..Agent::default()
            };
            agents.lock().agents.insert(who.clone(), agent);
        }

        agents.todos().await.unwrap();
        let kept = store.lock().unwrap().agent_notes(&bob).unwrap();
        assert!(
            kept.iter().any(|note| note.text.contains("e-bob")),
            "{kept:?}"
        );
    }

    #[test]
    fn replies_name_a_task_only_while_it_has_room() {
        let mut entry = LedgerEntry {
            entry_id: LedgerEntryId::new("e1"),
            spec: LedgerEntrySpec {
                goal: "x".repeat(herder_protocol::MAX_LEDGER_ENTRY_BYTES - 60),
                sessions: Vec::new(),
                status: LedgerStatus::Open,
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
            created_at: Timestamp::now(),
            updated_at: Timestamp::now(),
            stalled: false,
            write_backs: Vec::new(),
            answered_at: None,
            seen_at: None,
            checked_by: None,
            check_failures: 0,
        };
        let id = |n: u32| PromptId::new(format!("01J9REPLY{n:017}"));
        assert!(reply_from(&mut entry, id(1)));
        assert!(!reply_from(&mut entry, id(1)), "named once");
        // However many more come, the task stays within its cap.
        for n in 2..20 {
            reply_from(&mut entry, id(n));
        }
        assert!(entry.spec.text_len() <= herder_protocol::MAX_LEDGER_ENTRY_BYTES);
        assert!(entry.spec.from.len() < 19, "{}", entry.spec.from.len());
    }

    #[test]
    fn a_turns_end_settles_the_requests_before_it_and_no_later_one() {
        let session = SessionId::new("s1");
        let question = |id: &str| NoteRequest::Question {
            question_id: QuestionId::new(id),
        };
        let note = |message_id: String, request| AgentMessage {
            sender_session_id: session.clone(),
            message_id,
            hop_count: 1,
            permission_ceiling: PermissionMode::FullAccess,
            note: Some(Box::new(NoteAbout {
                line: "Checks asked a question".into(),
                request,
            })),
        };
        let first = note(note_id(&session, 4), Some(question("q1")));
        let later = note(note_id(&session, 9), Some(question("q2")));
        let done = note(note_id(&session, 4), None);
        let foreign = note("another-id".into(), Some(question("q3")));
        let ended = EventBody::TurnInterrupted {
            turn_id: herder_protocol::TurnId::new("t1"),
        };
        let ended = resolves(7, &ended).unwrap();
        assert!(withdrawn(&first, &ended));
        // Asked after it, however late the turn's end is told of.
        assert!(!withdrawn(&later, &ended));
        assert!(!withdrawn(&done, &ended));
        assert!(!withdrawn(&foreign, &ended));

        let answered = ResolvedRequests::Request {
            request: question("q2"),
        };
        assert!(!withdrawn(&first, &answered));
        assert!(withdrawn(&later, &answered));
        assert!(!withdrawn(&done, &answered));
    }

    #[test]
    fn a_moved_agent_is_seeded_with_its_ledger_memory_and_conversation() {
        let entry = LedgerEntry {
            entry_id: LedgerEntryId::new("e1"),
            spec: LedgerEntrySpec {
                goal: "Fix the padding".into(),
                sessions: vec![LedgerSession {
                    session_id: SessionId::new("s1"),
                    host_id: HostId::new("mac"),
                }],
                status: LedgerStatus::Active,
                decisions: vec!["Use the system inset".into()],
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
            created_at: Timestamp::now(),
            updated_at: Timestamp::now(),
            stalled: false,
            write_backs: Vec::new(),
            answered_at: None,
            seen_at: None,
            checked_by: None,
            check_failures: 0,
        };
        let fact = PersonalFact {
            id: FactId::new("f1"),
            text: "Prefers squash merges".into(),
            learned_at: Timestamp::now(),
        };
        let text = seed_text(
            "Rex",
            "Answer briefly.",
            &[entry],
            &[fact],
            &["person: how is the padding going?".into()],
            true,
        );
        assert!(text.starts_with("[herder] You are Rex"));
        assert!(text.contains("carry on here"));
        assert!(text.contains("Answer briefly."));
        assert!(text.contains(
            "- [active] Fix the padding (e1), session s1 on mac; decisions: Use the system inset"
        ));
        assert!(text.contains("- Prefers squash merges (f1)"));
        assert!(text.ends_with("person: how is the padding going?"));
        let fresh = seed_text("Collie", "", &[], &[], &[], false);
        assert!(fresh.contains("Your ledger: empty."));
        assert!(fresh.contains("You start now"));
    }

    fn thread(id: &str) -> Thread {
        Thread {
            host: HostId::new("linux"),
            link: herder_protocol::ThreadLink {
                kind: herder_protocol::BotKind::Slack,
                bot_id: herder_protocol::BotId::new("trash-can"),
                channel_id: "C1".into(),
                thread_id: id.into(),
                url: None,
            },
        }
    }

    fn item(id: &str, body: ItemBody, agent_message: Option<AgentMessage>) -> EventBody {
        EventBody::ItemAdded {
            item: herder_protocol::Item {
                agent_message,
                follow_up: None,
                parent_call_id: None,
                reply_to: None,
                id: herder_protocol::ItemId::new(id),
                turn_id: herder_protocol::TurnId::new("t"),
                body,
            },
        }
    }

    /// A prompt queued as `id`, saying `text`.
    fn prompt(id: &str, text: &str) -> EventBody {
        let text = text.into();
        item(
            id,
            ItemBody::UserMessage {
                text,
                attachments: Vec::new(),
            },
            None,
        )
    }

    fn note(about: &str) -> EventBody {
        let message = AgentMessage {
            sender_session_id: SessionId::new(about),
            message_id: format!("herder-note:{about}:1"),
            hop_count: 1,
            permission_ceiling: PermissionMode::FullAccess,
            note: None,
        };
        let body = ItemBody::UserMessage {
            text: "[herder] a note".into(),
            attachments: Vec::new(),
        };
        item("n", body, Some(message))
    }

    fn says(text: &str) -> EventBody {
        item("a", ItemBody::AssistantMessage { text: text.into() }, None)
    }

    fn done() -> EventBody {
        EventBody::TurnCompleted {
            turn_id: herder_protocol::TurnId::new("t"),
            usage: None,
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_sessions_batches_are_noted_in_order() {
        const TURNS: u64 = 40;
        let dir = tempfile::tempdir().unwrap();
        let auth = Arc::new(Auth::open(dir.path()).unwrap());
        let mut store = HubStore::open(dir.path().join("hub.db")).unwrap();
        let (person, host) = (PersonId::new("ann"), HostId::new("mac"));
        let session = SessionId::new("s1");
        let summary = SessionSummary {
            session_id: session.clone(),
            project_id: herder_protocol::ProjectId::new("p"),
            chat: false,
            repo: "/repo".into(),
            branch: None,
            status: SessionStatus::Idle,
            prs: Vec::new(),
            parent: None,
            parent_host: None,
            task: None,
            title: None,
            summary: None,
            head_seq: 0,
            updated_at: Timestamp::now(),
            origin: None,
            personal_agent: None,
            schedule_run: None,
        };
        store.put_summary(&host, &summary).unwrap();
        let entry = LedgerEntry {
            entry_id: LedgerEntryId::new("e1"),
            spec: LedgerEntrySpec {
                goal: "Fix the padding".into(),
                sessions: vec![LedgerSession {
                    session_id: session.clone(),
                    host_id: host.clone(),
                }],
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
            },
            created_at: Timestamp::now(),
            updated_at: Timestamp::now(),
            stalled: false,
            write_backs: Vec::new(),
            answered_at: None,
            seen_at: None,
            checked_by: None,
            check_failures: 0,
        };
        let user = UserId::new(person.as_str());
        assert!(store.put_ledger_entry(&user, &entry).unwrap());
        let store = Arc::new(Mutex::new(store));
        let schedules = Arc::new(Schedules::new(
            Arc::clone(&store),
            Arc::clone(&auth),
            Arc::default(),
        ));
        let agents = Arc::new(PersonalAgents::new(schedules, auth, Arc::clone(&store)));

        // Each turn's reply and end come in batches of their own.
        for turn in 0..TURNS {
            for (seq, body) in [
                (turn * 2 + 1, says(&format!("Reply {turn}."))),
                (turn * 2 + 2, done()),
            ] {
                let record = JournalRecord {
                    seq,
                    at: Timestamp::now(),
                    by: None,
                    body: herder_protocol::RawEventBody::encode(&body).unwrap(),
                };
                agents.stored(&host, &session, &[record]);
            }
        }
        let deadline = Instant::now() + Duration::from_secs(20);
        let notes = loop {
            let notes = store.lock().unwrap().agent_notes(&person).unwrap();
            if notes.len() as u64 == TURNS {
                break notes;
            }
            assert!(Instant::now() < deadline, "{} notes", notes.len());
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        for (turn, note) in notes.iter().enumerate() {
            let reply = format!("Reply {turn}.");
            assert!(note.text.contains(&reply), "{reply} not in {}", note.text);
        }
    }

    #[test]
    fn a_chats_prompt_is_answered_in_its_thread_and_work_from_it_reports_there() {
        let (alice, agent) = (PersonId::new("alice"), SessionId::new("agent"));
        let mut chats = Chats::default();
        let follow = |chats: &mut Chats, body| chats.follow(&alice, &agent, body);
        let entry = chats.agents.entry(agent.clone()).or_default();
        entry.sent.insert("p1".into(), thread("t1"));
        entry.sent.insert("p2".into(), thread("t2"));

        // The person writes the same text in the app meanwhile: its turn is not the chat's,
        // so nothing goes to a chat.
        assert_eq!(follow(&mut chats, prompt("app", "Fix the padding")), None);
        assert_eq!(follow(&mut chats, says("Hello")), None);
        assert_eq!(follow(&mut chats, done()), None);

        // The first prompt from a chat starts a turn, which starts work, and answers there.
        assert_eq!(follow(&mut chats, prompt("p1", "Fix the padding")), None);
        assert_eq!(
            chats.started_work(&agent, &SessionId::new("padding")),
            Some(thread("t1"))
        );
        assert_eq!(follow(&mut chats, says("On it.")), None);
        assert_eq!(
            follow(&mut chats, done()),
            Some((thread("t1"), "On it.".into(), true))
        );
        // The second; work it starts later is not counted as its.
        follow(&mut chats, prompt("p2", "And the colours"));
        assert_eq!(
            follow(&mut chats, done()),
            Some((thread("t2"), "Done.".into(), true))
        );
        assert_eq!(chats.started_work(&agent, &SessionId::new("later")), None);
        assert!(!chats.work.contains_key(&SessionId::new("later")));

        // A note about the padding work answers in its thread, one about other work in the
        // thread the person wrote in last, and a quiet one nowhere.
        follow(&mut chats, note("padding"));
        follow(&mut chats, says("The padding fix is merged."));
        assert_eq!(
            follow(&mut chats, done()),
            Some((thread("t1"), "The padding fix is merged.".into(), false))
        );
        follow(&mut chats, note("other"));
        follow(&mut chats, says("The nightly run failed."));
        assert_eq!(
            follow(&mut chats, done()),
            Some((thread("t2"), "The nightly run failed.".into(), false))
        );
        follow(&mut chats, note("other"));
        follow(&mut chats, says(QUIET));
        assert_eq!(follow(&mut chats, done()), None);
    }

    fn asks(id: &str) -> EventBody {
        EventBody::QuestionAsked {
            question_id: QuestionId::new(id),
            turn_id: herder_protocol::TurnId::new("t"),
            text: "A or B?".into(),
            choices: vec!["A".into(), "B".into()],
            multi_select: false,
            routed_to: Route::User,
            reason: None,
        }
    }

    #[test]
    fn a_turn_set_aside_answers_in_its_thread_once_it_was_gone_on_with() {
        let (alice, agent) = (PersonId::new("alice"), SessionId::new("agent"));
        let mut chats = Chats::default();
        let follow = |chats: &mut Chats, body| chats.follow(&alice, &agent, body);
        let entry = chats.agents.entry(agent.clone()).or_default();
        entry.sent.insert("p1".into(), thread("t1"));
        entry.sent.insert("p2".into(), thread("t2"));
        let marker = || {
            let call = ItemBody::ToolCall {
                name: aside::TOOL.into(),
                input: aside::marker("p1").0,
            };
            item("m", call, None)
        };
        let resume = || {
            let (message, text) = aside::resume(&agent, "p1", Some("Fix it"), true, None);
            let body = ItemBody::UserMessage {
                text,
                attachments: Vec::new(),
            };
            item("r", body, Some(message))
        };
        let stopped = || EventBody::TurnInterrupted {
            turn_id: herder_protocol::TurnId::new("t"),
        };

        follow(&mut chats, prompt("p1", "Fix it"));
        follow(&mut chats, says("Looking."));
        // Set aside twice before it is done, each time without a word in its thread.
        follow(&mut chats, marker());
        assert_eq!(follow(&mut chats, stopped()), None);
        follow(&mut chats, prompt("p2", "Status?"));
        assert_eq!(
            follow(&mut chats, done()),
            Some((thread("t2"), "Done.".into(), true))
        );
        follow(&mut chats, resume());
        follow(&mut chats, marker());
        assert_eq!(follow(&mut chats, stopped()), None);
        follow(&mut chats, prompt("app", "Hi"));
        assert_eq!(follow(&mut chats, done()), None);
        follow(&mut chats, resume());
        follow(&mut chats, says("Fixed."));
        assert_eq!(
            follow(&mut chats, done()),
            Some((thread("t1"), "Fixed.".into(), true))
        );

        // It was done as it was set aside: the thread gets what it said then.
        let entry = chats.agents.entry(agent.clone()).or_default();
        entry.sent.insert("p1".into(), thread("t1"));
        follow(&mut chats, prompt("p1", "Fix it"));
        follow(&mut chats, says("All fixed."));
        follow(&mut chats, marker());
        follow(&mut chats, stopped());
        follow(&mut chats, resume());
        follow(&mut chats, says(QUIET));
        assert_eq!(
            follow(&mut chats, done()),
            Some((thread("t1"), "All fixed.".into(), true))
        );

        // It hit a limit, and was set aside only once its person wrote again.
        let entry = chats.agents.entry(agent.clone()).or_default();
        entry.sent.insert("p1".into(), thread("t1"));
        follow(&mut chats, prompt("p1", "Fix it"));
        let failed = || EventBody::TurnFailed {
            turn_id: herder_protocol::TurnId::new("t"),
            error: herder_protocol::TurnError {
                class: herder_protocol::ErrorClass::LimitReached,
                message: "limit".into(),
            },
        };
        assert!(follow(&mut chats, failed()).is_some());
        assert_eq!(follow(&mut chats, failed()), None, "said once");
        follow(&mut chats, marker());
        follow(&mut chats, prompt("app", "Hi"));
        assert_eq!(follow(&mut chats, done()), None);
        follow(&mut chats, resume());
        follow(&mut chats, says("Fixed."));
        assert_eq!(
            follow(&mut chats, done()),
            Some((thread("t1"), "Fixed.".into(), true))
        );

        // The hub restarted in between: no other thread gets the answer.
        follow(&mut chats, resume());
        follow(&mut chats, says("Fixed."));
        assert_eq!(follow(&mut chats, done()), None);
    }

    #[test]
    fn a_question_goes_to_its_turns_thread_and_an_answer_from_a_chat_takes_the_turn() {
        let (alice, agent) = (PersonId::new("alice"), SessionId::new("agent"));
        let mut chats = Chats::default();
        let follow = |chats: &mut Chats, body| chats.follow(&alice, &agent, body);
        let open = |chats: &Chats| chats.agents[&agent].question.clone();
        let question = "A or B?\n\n• A\n• B\n\nReply here to answer.".to_owned();

        // A turn started in the app asks in no chat.
        follow(&mut chats, prompt("app", "Hi"));
        assert_eq!(follow(&mut chats, asks("q1")), None);
        assert_eq!(open(&chats), None);
        follow(&mut chats, done());

        // A turn a thread started asks there, ending its wait for an answer.
        chats
            .agents
            .entry(agent.clone())
            .or_default()
            .sent
            .insert("p1".into(), thread("t1"));
        follow(&mut chats, prompt("p1", "Fix it"));
        chats.started_work(&agent, &SessionId::new("work"));
        assert_eq!(
            follow(&mut chats, asks("q2")),
            Some((thread("t1"), question.clone(), true))
        );
        assert_eq!(open(&chats), Some((QuestionId::new("q2"), thread("t1"))));
        follow(&mut chats, done());
        assert_eq!(open(&chats), None, "a turn's end closes its question");

        // A note's turn asks in the work's thread; answered from another thread, the turn
        // answers there.
        follow(&mut chats, note("work"));
        assert_eq!(
            follow(&mut chats, asks("q3")),
            Some((thread("t1"), question, false))
        );
        chats.answered(&agent, &thread("t2"));
        assert_eq!(open(&chats), None);
        follow(&mut chats, says("Went with B."));
        assert_eq!(
            follow(&mut chats, done()),
            Some((thread("t2"), "Went with B.".into(), true))
        );

        // One answered in the app is no longer open.
        follow(&mut chats, note("work"));
        follow(&mut chats, asks("q4"));
        follow(
            &mut chats,
            EventBody::QuestionAnswered {
                question_id: QuestionId::new("q4"),
                answer: herder_protocol::Answer::Choice { index: 0 },
                answered_by: herder_protocol::Answerer::User,
            },
        );
        assert_eq!(open(&chats), None);
    }

    fn replies(text: &str, quote: Option<&str>) -> EventBody {
        let mut body = says(text);
        if let EventBody::ItemAdded { item } = &mut body {
            item.reply_to = Some(Box::new(herder_protocol::ReplyTo {
                item_id: herder_protocol::ItemId::new("p1"),
                quote: quote.map(str::to_owned),
                task: None,
            }));
        }
        body
    }

    #[test]
    fn replies_are_posted_where_the_turn_answers_and_the_first_answers_the_thread() {
        let (alice, agent) = (PersonId::new("alice"), SessionId::new("agent"));
        let mut chats = Chats::default();
        let follow = |chats: &mut Chats, body| chats.follow(&alice, &agent, body);
        let entry = chats.agents.entry(agent.clone()).or_default();
        entry.sent.insert("p1".into(), thread("t1"));
        entry.sent.insert("p2".into(), thread("t2"));

        // Each reply goes at once, quoting what it answers; only the first ends the thread's
        // wait, and a turn that ends `(quiet)` after them posts nothing more.
        follow(&mut chats, prompt("p1", "Invites in spam, and Stripe v15"));
        chats.started_work(&agent, &SessionId::new("stripe"));
        follow(&mut chats, says("I'll add both to your ledger."));
        assert_eq!(
            follow(&mut chats, replies("On it.", Some("Stripe v15"))),
            Some((thread("t1"), "> Stripe v15\n\nOn it.".into(), true))
        );
        assert_eq!(
            follow(&mut chats, replies("Looking.", None)),
            Some((thread("t1"), "Looking.".into(), false))
        );
        assert_eq!(follow(&mut chats, says(QUIET)), None);
        assert_eq!(follow(&mut chats, done()), None);

        // Something said beyond the replies still goes, as what the agent says on its own.
        follow(&mut chats, prompt("p2", "And the colours"));
        follow(&mut chats, replies("Will do.", Some("colours")));
        follow(&mut chats, says("Also: the nightly run failed."));
        assert_eq!(
            follow(&mut chats, done()),
            Some((thread("t2"), "Also: the nightly run failed.".into(), false))
        );

        // A note's reply goes to the thread its work was started from, and a quiet end with it
        // posts nothing more.
        follow(&mut chats, note("stripe"));
        assert_eq!(
            follow(&mut chats, replies("Merged #418.", Some("Stripe v15"))),
            Some((thread("t1"), "> Stripe v15\n\nMerged #418.".into(), false))
        );
        follow(&mut chats, says(QUIET));
        assert_eq!(follow(&mut chats, done()), None);

        // A turn started in the app replies in no chat.
        follow(&mut chats, prompt("app", "Hi"));
        assert_eq!(follow(&mut chats, replies("Hello.", None)), None);
        assert_eq!(follow(&mut chats, done()), None);
    }

    #[test]
    fn a_note_says_nothing_in_a_chat_before_its_person_wrote_in_one() {
        let (alice, agent) = (PersonId::new("alice"), SessionId::new("agent"));
        let mut chats = Chats::default();
        chats.follow(&alice, &agent, note("other"));
        chats.follow(&alice, &agent, says("Merged."));
        assert_eq!(chats.follow(&alice, &agent, done()), None);
    }

    #[test]
    fn a_long_message_is_quoted_on_one_line_and_cut() {
        assert_eq!(quote("one\ntwo   three"), "one two three");
        let long = "x".repeat(QUOTED + 10);
        assert_eq!(quote(&long).chars().count(), QUOTED + 1);
    }
}
