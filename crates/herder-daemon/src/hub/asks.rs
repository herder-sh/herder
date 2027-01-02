//! The hub's pending asks (`docs/specs/asks.md`, The agent decides before the person and One
//! list of the person's asks).
//!
//! # The list
//!
//! The hub follows every session's questions and approval requests as hosts replicate them
//! ([`Asks::stored`]). An ask is open from its `question_asked` or `approval_requested` until
//! it is answered, withdrawn, or its turn ends, or its session is archived or moved. It waits
//! for a person once it was routed to the user, when asked or when escalated later. It joins
//! the list once it waits for a person and is not held for an agent.
//!
//! Each person gets the listed asks of the sessions on the machines they are an owner or a
//! member of, as the machines last reported their people; a personal agent's own asks go to
//! its person only. The hub sends a person's list to each of their clients when they connect
//! and whenever it changes ([`Fanout::pending_asks`]), and pushes a notification to their
//! devices when an ask joins it, and only then ([`Pusher::ask`]).
//!
//! # The hold
//!
//! An ask that waits for a person is first held for a personal agent, when all of these hold:
//!
//! - its session is work the agent runs: it, or its primary, is on the person's ledger in a
//!   live task, or its primary is the agent itself (a helper);
//! - its session acts for that person, who is an owner of its machine. It acts for the user
//!   who prompted it last, or, for a child, for its primary's; one nobody prompted acts for
//!   the person whose work it is;
//! - it is not a secret's request, and its session is no personal agent.
//!
//! The agent is noted about it as it is about a watched session's requests: the hub notes the
//! requests of the children of watched sessions here, which [`PersonalAgents`] does not watch
//! themselves. The ask joins the list once the agent has not settled it within
//! [`AGENT_TIMEOUT`], or as soon as the agent no longer runs or is being placed.
//!
//! # After a restart
//!
//! The hub reads the asks of the sessions that need someone back from the recent events it
//! holds of them. Those it listed before are listed again without a push, and their agents
//! are not noted again: the notes it kept wait for them in its database.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use herder_protocol::{
    ApprovalDecision, AskRequest, CommandResult, ErrorCode, ErrorInfo, EscalationReason, EventBody,
    HostId, JournalRecord, LedgerEntryId, NoteRequest, PendingAsk, PersonId, ResolvedRequests,
    Route, SessionAnswerBody, SessionAnswerOutcome, SessionId, SessionMessageRefusal,
    SessionStatus, SessionSummary, Timestamp, UserId,
};
use tokio::sync::{Notify, mpsc};
use tokio_util::sync::CancellationToken;
use tracing::warn;

use super::agent_todos::AgentClock;
use super::hub_sessions::SessionMessages;
use super::personal_agents::{PersonalAgents, resolves};
use super::push::{Notification, Pusher, plain};
use super::schedules::Schedules;
use super::{HubStore, blocking};
use crate::auth::Auth;
use crate::fanout::Fanout;

/// How long an ask held for an agent waits for it before it joins its person's list.
pub(crate) const AGENT_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// How often the holds are looked at besides when something changed.
const TICK: Duration = Duration::from_secs(1);

/// Events of a session that needs someone the hub reads back after a restart.
const REBUILD_EVENTS: usize = 2_000;

/// Events of a session read to tell whom it acts for.
const ACTS_FOR_EVENTS: usize = 5_000;

/// How many primaries up a child's prompter is looked for.
const ACTS_FOR_DEPTH: usize = 4;

/// The events that open, route or settle an ask.
const ASK_EVENTS: [&str; 10] = [
    "question_asked",
    "approval_requested",
    "question_escalated",
    "approval_escalated",
    "question_answered",
    "approval_resolved",
    "turn_completed",
    "turn_failed",
    "turn_interrupted",
    "session_status_changed",
];

/// The hub's pending asks.
pub(crate) struct Asks {
    store: Arc<Mutex<HubStore>>,
    auth: Arc<Auth>,
    schedules: Arc<Schedules>,
    agents: Arc<PersonalAgents>,
    fanout: Arc<Fanout>,
    pusher: Pusher,
    messages: Arc<SessionMessages>,
    clock: AgentClock,
    /// Batches to take, in the order they were stored, by one task [`Self::run`] starts.
    batches: mpsc::UnboundedSender<Stored>,
    taking: Mutex<Option<mpsc::UnboundedReceiver<Stored>>>,
    wake: Notify,
    state: Mutex<State>,
}

/// Events of a session new to the hub.
struct Stored {
    host: HostId,
    session: SessionId,
    events: Vec<JournalRecord>,
}

#[derive(Default)]
struct State {
    /// The open asks, oldest first.
    open: Vec<Open>,
    /// The owners and members each machine last reported.
    people: HashMap<HostId, People>,
}

#[derive(Clone, Default)]
struct People {
    owners: Vec<PersonId>,
    members: Vec<PersonId>,
}

impl People {
    fn has(&self, person: &PersonId) -> bool {
        self.owners.contains(person) || self.members.contains(person)
    }
}

/// An open ask.
struct Open {
    host: HostId,
    session: SessionId,
    /// What it asks, by id.
    request: NoteRequest,
    /// The seq of the event that asked.
    seq: u64,
    /// The event that asked.
    body: EventBody,
    asked: AskRequest,
    reason: Option<EscalationReason>,
    asked_at: Timestamp,
    /// When it went to the user, if it did.
    to_user: Option<Timestamp>,
    /// What its session's summary says for its card, once read.
    card: Option<Card>,
    hold: Hold,
    /// Whether it is on its people's lists.
    listed: bool,
    /// When it was read back after a restart, if it was: it notes nobody again, and pushes
    /// only if it was not listed then ([`pushes`]).
    quiet: Option<Timestamp>,
    /// The person whose agent the hub noted about it here.
    noted: Option<PersonId>,
}

/// What a card of an ask shows of its session.
#[derive(Clone)]
struct Card {
    parent: Option<SessionId>,
    project_id: herder_protocol::ProjectId,
    title: Option<String>,
    /// The session's personal agent's person, for an agent's own ask.
    agent_of: Option<PersonId>,
    /// Each person's live task whose sessions include the session or its primary.
    tasks: Vec<(PersonId, LedgerEntryId)>,
}

/// Whom an ask that went to the user is held for.
#[derive(Clone, PartialEq)]
enum Hold {
    /// Not decided yet: its session's machine has not said who its people are, or its
    /// summary is not here yet.
    Undecided,
    /// Nobody: it is listed at once.
    Nobody,
    /// That person's agent, while it runs.
    For(PersonId),
}

impl Asks {
    pub(crate) fn new(
        store: Arc<Mutex<HubStore>>,
        auth: Arc<Auth>,
        schedules: Arc<Schedules>,
        agents: Arc<PersonalAgents>,
        fanout: Arc<Fanout>,
        pusher: Pusher,
        messages: Arc<SessionMessages>,
    ) -> Self {
        let (batches, taking) = mpsc::unbounded_channel();
        let clock = agents.clock();
        Self {
            store,
            auth,
            schedules,
            agents,
            fanout,
            pusher,
            messages,
            clock,
            batches,
            taking: Mutex::new(Some(taking)),
            wake: Notify::new(),
            state: Mutex::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // Every change is a few field writes, so a poisoned state is consistent.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes `events` of `host`'s `session`, new to the hub, in the background, in order.
    pub(crate) fn stored(&self, host: &HostId, session: &SessionId, events: &[JournalRecord]) {
        let events: Vec<JournalRecord> = events
            .iter()
            .filter(|record| ASK_EVENTS.contains(&record.body.event_type()))
            .cloned()
            .collect();
        if events.is_empty() {
            return;
        }
        // A hub shutting down takes no more.
        let _ = self.batches.send(Stored {
            host: host.clone(),
            session: session.clone(),
            events,
        });
    }

    /// Reads back the asks open when the hub stopped, then keeps the list until `shutdown`.
    pub(crate) async fn run(self: Arc<Self>, shutdown: CancellationToken) {
        let taking = self
            .taking
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(mut taking) = taking else { return };
        if let Err(err) = self.rebuild().await {
            warn!("cannot read back the asks open when the hub stopped: {err:#}");
        }
        // What came while the hub read back is news: an ask among it pushes.
        while let Ok(stored) = taking.try_recv() {
            self.take(&stored.host, &stored.session, &stored.events, None);
        }
        loop {
            if let Err(err) = self.turn().await {
                warn!("cannot keep the pending asks: {err:#}");
            }
            tokio::select! {
                () = shutdown.cancelled() => return,
                Some(stored) = taking.recv() => {
                    self.take(&stored.host, &stored.session, &stored.events, None);
                    // What came meanwhile is taken before the next look.
                    while let Ok(stored) = taking.try_recv() {
                        self.take(&stored.host, &stored.session, &stored.events, None);
                    }
                }
                () = self.wake.notified() => {}
                () = self.clock.moved() => {}
                () = tokio::time::sleep(TICK) => {}
            }
        }
    }

    /// Reads back the asks of the sessions that need someone, or run: one of a running session
    /// may wait for its primary, and be escalated to the user later.
    async fn rebuild(&self) -> anyhow::Result<()> {
        let found = blocking(&self.store, |store| {
            let mut found = Vec::new();
            for (host, summary) in store.index()? {
                if !matches!(
                    summary.status,
                    SessionStatus::NeedsYou | SessionStatus::Running
                ) {
                    continue;
                }
                let session = summary.session_id;
                let held = store.held(&host, &session)?;
                let from = held.saturating_sub(REBUILD_EVENTS as u64);
                let records = store.records(&host, &session, from, REBUILD_EVENTS)?;
                found.push((host, session, records));
            }
            Ok(found)
        })
        .await?;
        let now = self.clock.now();
        for (host, session, records) in found {
            self.take(&host, &session, &records, Some(now));
        }
        Ok(())
    }

    /// Follows `events` of `host`'s `session`: the asks they open, route and settle. `quiet`
    /// is when they were read back after a restart, for those.
    fn take(
        &self,
        host: &HostId,
        session: &SessionId,
        events: &[JournalRecord],
        quiet: Option<Timestamp>,
    ) {
        let mut withdrawn = Vec::new();
        {
            let mut state = self.lock();
            for record in events {
                if !ASK_EVENTS.contains(&record.body.event_type()) {
                    continue;
                }
                let body = record.body.decode();
                if let Some(open) = opened(host, session, record, &body, quiet) {
                    let known = state.open.iter_mut().find(|had| {
                        had.host == *host && had.session == *session && had.request == open.request
                    });
                    match known {
                        // Read back as the hub started, and news all the same.
                        Some(had) if quiet.is_none() && !had.listed => had.quiet = None,
                        Some(_) => {}
                        None => state.open.push(open),
                    }
                    continue;
                }
                if let Some((request, reason)) = escalated(&body) {
                    let open = state.open.iter_mut().find(|open| {
                        open.host == *host && open.session == *session && open.request == request
                    });
                    if let Some(open) = open {
                        open.reason = Some(reason);
                        open.to_user.get_or_insert(record.at);
                    }
                    continue;
                }
                let resolved = match &body {
                    EventBody::SessionStatusChanged {
                        status: SessionStatus::Archived | SessionStatus::Moved,
                        ..
                    } => Some(ResolvedRequests::Turn {
                        ended_seq: u64::MAX,
                    }),
                    body => resolves(record.seq, body),
                };
                let Some(resolved) = resolved else { continue };
                state.open.retain(|open| {
                    let settled =
                        open.host == *host && open.session == *session && settles(&resolved, open);
                    if settled && let Some(person) = &open.noted {
                        withdrawn.push((person.clone(), resolved.clone()));
                    }
                    !settled
                });
            }
        }
        if !withdrawn.is_empty() {
            let (agents, session) = (Arc::clone(&self.agents), session.clone());
            tokio::spawn(async move {
                for (person, resolved) in withdrawn {
                    if let Err(err) = agents.withdraw(&person, &session, resolved).await {
                        warn!(%session, "cannot take back a note about an ask: {err:#}");
                    }
                }
            });
        }
        self.wake.notify_one();
    }

    /// One look at the asks: decides the holds not decided yet, notes the agents they are held
    /// for, lists those due, and sends each person's list.
    async fn turn(&self) -> anyhow::Result<()> {
        let undecided: Vec<(HostId, SessionId, NoteRequest)> = {
            let mut state = self.lock();
            let hosts: Vec<HostId> = state.open.iter().map(|open| open.host.clone()).collect();
            for host in hosts {
                if let Some((owners, members)) = self.schedules.people_of(&host) {
                    state.people.insert(host, People { owners, members });
                }
            }
            state
                .open
                .iter()
                .filter(|open| open.hold == Hold::Undecided && open.to_user.is_some())
                .filter(|open| state.people.contains_key(&open.host))
                .map(|open| {
                    (
                        open.host.clone(),
                        open.session.clone(),
                        open.request.clone(),
                    )
                })
                .collect()
        };
        for (host, session, request) in undecided {
            // One ask the hub cannot decide now holds up no other: it is tried again.
            if let Err(err) = self.decide(&host, &session, &request).await {
                warn!(%session, "cannot decide whom an ask is held for: {err:#}");
            }
        }
        self.publish();
        Ok(())
    }

    /// Decides whom the ask `request` of `host`'s `session` is held for, and notes that agent.
    async fn decide(
        &self,
        host: &HostId,
        session: &SessionId,
        request: &NoteRequest,
    ) -> anyhow::Result<()> {
        let (of, id) = (host.clone(), session.clone());
        let read = blocking(&self.store, move |store| {
            let Some(summary) = store.summary(&of, &id)? else {
                return Ok(None);
            };
            let tasks = store.live_tasks_of(&id, summary.parent.as_ref())?;
            let watchers = store.ledger_watchers(&id)?;
            let acts_for = acts_for(store, &of, &summary)?;
            Ok(Some((summary, tasks, watchers, acts_for)))
        })
        .await?;
        let Some((summary, tasks, watchers, acts_for)) = read else {
            return Ok(());
        };
        let tasks: Vec<(PersonId, LedgerEntryId)> = tasks
            .into_iter()
            .map(|(user, entry)| (PersonId::new(user.as_str()), entry))
            .collect();
        let helper_of = summary
            .parent
            .as_ref()
            .and_then(|parent| self.agents.person_of_agent(parent))
            .map(|(person, _)| person);
        let note = {
            let mut state = self.lock();
            let owners = state
                .people
                .get(host)
                .map(|people| people.owners.clone())
                .unwrap_or_default();
            let Some(open) = state.open.iter_mut().find(|open| {
                open.host == *host && open.session == *session && open.request == *request
            }) else {
                return Ok(());
            };
            let secret = matches!(
                &open.asked,
                AskRequest::Approval { secret, secret_request, .. }
                    if secret.is_some() || secret_request.is_some()
            );
            let mut runs_it = tasks.iter().map(|(person, _)| person).chain(&helper_of);
            let held = runs_it.find(|person| {
                owners.contains(person) && acts_for.as_ref().is_none_or(|acts| acts == *person)
            });
            open.hold = match held {
                Some(person) if !secret && summary.personal_agent.is_none() => {
                    Hold::For(person.clone())
                }
                _ => Hold::Nobody,
            };
            open.card = Some(Card {
                parent: summary.parent.clone(),
                project_id: summary.project_id.clone(),
                title: summary.title.clone().or_else(|| summary.task.clone()),
                agent_of: summary.personal_agent.clone(),
                tasks,
            });
            // A session the agent watches itself, on its ledger or as its helper, is noted
            // by the agent's own watch.
            // One read back was noted before the hub stopped: the note waits in its database,
            // and is taken back here once the ask is settled.
            match &open.hold {
                Hold::For(person)
                    if !watchers.iter().any(|user| user.as_str() == person.as_str())
                        && helper_of.as_ref() != Some(person) =>
                {
                    open.noted = Some(person.clone());
                    open.quiet
                        .is_none()
                        .then(|| (person.clone(), open.seq, open.body.clone()))
                }
                _ => None,
            }
        };
        if let Some((person, seq, body)) = note
            && let Err(err) = self
                .agents
                .note_ask(&person, host, &summary, seq, &body)
                .await
        {
            // Decided again, and noted, on the next look.
            let mut state = self.lock();
            let open = state.open.iter_mut().find(|open| {
                open.host == *host && open.session == *session && open.request == *request
            });
            if let Some(open) = open {
                open.hold = Hold::Undecided;
                open.noted = None;
            }
            return Err(err);
        }
        Ok(())
    }

    /// Lists the asks due, sends each person their list, and pushes the asks that joined.
    fn publish(&self) {
        let now = self.clock.now();
        let people: Vec<PersonId> = self
            .auth
            .people()
            .into_iter()
            .map(|person| person.person_id)
            .collect();
        let (lists, joined) = {
            let mut state = self.lock();
            let State { open, people: of } = &mut *state;
            let mut joined = Vec::new();
            for open in open.iter_mut() {
                if open.listed || open.card.is_none() {
                    continue;
                }
                let due = match (&open.hold, open.to_user) {
                    (_, None) | (Hold::Undecided, _) => false,
                    (Hold::Nobody, Some(_)) => true,
                    (Hold::For(person), Some(at)) => {
                        !self.agents.runs(person) || timed_out(at, now)
                    }
                };
                if !due {
                    continue;
                }
                open.listed = true;
                if pushes(open) {
                    let seen_by = seen_by(open, of.get(&open.host));
                    joined.push((seen_by, notification(open)));
                }
            }
            let lists: Vec<(PersonId, Vec<PendingAsk>)> = people
                .iter()
                .map(|person| {
                    let mut asks: Vec<PendingAsk> = open
                        .iter()
                        .filter(|open| open.listed)
                        .filter(|open| seen_by(open, of.get(&open.host)).contains(person))
                        .filter_map(|open| pending(open, person))
                        .collect();
                    asks.sort_by_key(|ask| ask.asked_at);
                    (person.clone(), asks)
                })
                .collect();
            (lists, joined)
        };
        for (person, asks) in lists {
            self.fanout.pending_asks(&person, asks);
        }
        for (people, notification) in joined {
            self.pusher.ask(&people, notification);
        }
    }

    /// Answers `answer` for `by`, a client's user: forwards it to `host`, which has `session`,
    /// as a `session_answer` for their person.
    pub(crate) async fn answer(
        &self,
        by: &UserId,
        host: HostId,
        session: SessionId,
        answer: SessionAnswerBody,
    ) -> Result<CommandResult, ErrorInfo> {
        let Some(person) = self.auth.person_of(by) else {
            return Err(refused(
                ErrorCode::Forbidden,
                "an ask is answered by a person; this device signs in as nobody",
            ));
        };
        let request = match &answer {
            SessionAnswerBody::Question { question_id, .. } => NoteRequest::Question {
                question_id: question_id.clone(),
            },
            SessionAnswerBody::Approval { approval_id, .. } => NoteRequest::Approval {
                approval_id: approval_id.clone(),
            },
        };
        let secret = {
            let state = self.lock();
            let open = state.open.iter().find(|open| {
                open.host == host && open.session == session && open.request == request
            });
            let Some(open) = open else {
                return Err(refused(
                    ErrorCode::NotFound,
                    "the hub has no such open ask: it was answered, or its turn ended",
                ));
            };
            matches!(
                &open.asked,
                AskRequest::Approval { secret, secret_request, .. }
                    if secret.is_some() || secret_request.is_some()
            )
        };
        let allows = matches!(
            answer,
            SessionAnswerBody::Approval {
                decision: ApprovalDecision::Allow,
                ..
            }
        );
        if secret && allows {
            return Err(refused(
                ErrorCode::Forbidden,
                "a secret's value goes through the session's own secret sheet, never the hub: \
                 open the session to supply it",
            ));
        }
        if !self.schedules.connected(&host) {
            return Err(refused(
                ErrorCode::Unavailable,
                "the session's machine is not connected to the hub now; try again later",
            ));
        }
        if !self.schedules.owned_host(&host) {
            return Err(refused(
                ErrorCode::Forbidden,
                "the session is on a machine none of the hub's owners owns, which the hub \
                 carries no answers to",
            ));
        }
        let outcome = self
            .messages
            .answer_for_client(&self.schedules, &host, person, session, answer)
            .await;
        match outcome {
            Some(SessionAnswerOutcome::Answered) => Ok(CommandResult::Applied),
            Some(SessionAnswerOutcome::Refused { reason, message }) => {
                let code = match reason {
                    SessionMessageRefusal::NotFound => ErrorCode::NotFound,
                    SessionMessageRefusal::HostBusy { .. } => ErrorCode::Unavailable,
                    SessionMessageRefusal::NotAllowed => ErrorCode::Forbidden,
                };
                Err(ErrorInfo { code, message })
            }
            None => Err(refused(
                ErrorCode::Unavailable,
                "the session's machine did not take the answer; try again later",
            )),
        }
    }
}

/// The ask `body`, event `record` of `host`'s `session`, opens, if it opens one.
fn opened(
    host: &HostId,
    session: &SessionId,
    record: &JournalRecord,
    body: &EventBody,
    quiet: Option<Timestamp>,
) -> Option<Open> {
    let (request, asked, routed_to, reason) = match body {
        EventBody::QuestionAsked {
            question_id,
            text,
            choices,
            multi_select,
            routed_to,
            reason,
            ..
        } => (
            NoteRequest::Question {
                question_id: question_id.clone(),
            },
            AskRequest::Question {
                question_id: question_id.clone(),
                text: text.clone(),
                choices: choices.clone(),
                multi_select: *multi_select,
            },
            *routed_to,
            *reason,
        ),
        EventBody::ApprovalRequested {
            approval_id,
            summary,
            routed_to,
            reason,
            secret,
            secret_request,
            ..
        } => (
            NoteRequest::Approval {
                approval_id: approval_id.clone(),
            },
            AskRequest::Approval {
                approval_id: approval_id.clone(),
                summary: summary.clone(),
                secret: secret.clone(),
                secret_request: secret_request.clone(),
            },
            *routed_to,
            *reason,
        ),
        _ => return None,
    };
    Some(Open {
        host: host.clone(),
        session: session.clone(),
        request,
        seq: record.seq,
        body: body.clone(),
        asked,
        reason,
        asked_at: record.at,
        to_user: (routed_to == Route::User).then_some(record.at),
        card: None,
        hold: Hold::Undecided,
        listed: false,
        quiet,
        noted: None,
    })
}

/// Whether `open`, as it joins its people's lists, pushes: unless it was read back after a
/// restart and was listed before it, as far as the hub tells. One held for an agent was not
/// listed while its time with the agent had not run out.
fn pushes(open: &Open) -> bool {
    let Some(read_back) = open.quiet else {
        return true;
    };
    match (&open.hold, open.to_user) {
        (Hold::For(_), Some(at)) => !timed_out(at, read_back),
        _ => false,
    }
}

/// The ask `body` escalates to the user, and why, if it escalates one.
fn escalated(body: &EventBody) -> Option<(NoteRequest, EscalationReason)> {
    match body {
        EventBody::QuestionEscalated {
            question_id,
            reason,
            ..
        } => Some((
            NoteRequest::Question {
                question_id: question_id.clone(),
            },
            *reason,
        )),
        EventBody::ApprovalEscalated {
            approval_id,
            reason,
            ..
        } => Some((
            NoteRequest::Approval {
                approval_id: approval_id.clone(),
            },
            *reason,
        )),
        _ => None,
    }
}

/// Whether `resolved`, of the ask's session, settles `open`.
fn settles(resolved: &ResolvedRequests, open: &Open) -> bool {
    match resolved {
        ResolvedRequests::Request { request } => open.request == *request,
        ResolvedRequests::Turn { ended_seq } => open.seq < *ended_seq,
    }
}

/// Whether an ask that went to the user `at` waited for its agent long enough, `now`.
fn timed_out(at: Timestamp, now: Timestamp) -> bool {
    let timeout =
        jiff::SignedDuration::try_from(AGENT_TIMEOUT).unwrap_or(jiff::SignedDuration::MAX);
    at.saturating_add(timeout).is_ok_and(|due| now >= due)
}

/// The people who see `open`, whose session's machine has `people`: an agent's own asks go to
/// its person.
fn seen_by(open: &Open, people: Option<&People>) -> Vec<PersonId> {
    let Some(people) = people else {
        return Vec::new();
    };
    match open.card.as_ref().and_then(|card| card.agent_of.as_ref()) {
        Some(person) if people.has(person) => vec![person.clone()],
        Some(_) => Vec::new(),
        None => {
            let mut seen = people.owners.clone();
            for member in &people.members {
                if !seen.contains(member) {
                    seen.push(member.clone());
                }
            }
            seen
        }
    }
}

/// `open` as `person`'s list shows it.
fn pending(open: &Open, person: &PersonId) -> Option<PendingAsk> {
    let card = open.card.as_ref()?;
    Some(PendingAsk {
        host_id: open.host.clone(),
        session_id: open.session.clone(),
        parent: card.parent.clone(),
        project_id: card.project_id.clone(),
        title: card.title.clone(),
        entry_id: card
            .tasks
            .iter()
            .find(|(of, _)| of == person)
            .map(|(_, entry)| entry.clone()),
        request: open.asked.clone(),
        reason: open.reason,
        asked_at: open.asked_at,
    })
}

/// The notification an ask pushes as it joins its people's lists.
fn notification(open: &Open) -> Notification {
    let title = open.card.as_ref().and_then(|card| card.title.clone());
    let body = match &open.asked {
        AskRequest::Question { text, .. } => plain(text),
        AskRequest::Approval { summary, .. } => plain(summary),
    };
    Notification {
        host_id: open.host.clone(),
        session_id: open.session.clone(),
        title: title.unwrap_or_else(|| "herder".to_owned()),
        body,
    }
}

/// The person `host`'s session `summary` acts for: the user who prompted it last, or for a
/// child its primary's, as the session's own machine tells it; `None` when nobody did.
fn acts_for(
    store: &HubStore,
    host: &HostId,
    summary: &SessionSummary,
) -> super::store::Result<Option<PersonId>> {
    let mut current = summary.clone();
    for _ in 0..ACTS_FOR_DEPTH {
        let child = current.parent.is_some() && current.parent_host.is_none();
        let records = if child {
            store.records(host, &current.session_id, 0, ACTS_FOR_EVENTS)?
        } else {
            let held = store.held(host, &current.session_id)?;
            let from = held.saturating_sub(ACTS_FOR_EVENTS as u64);
            store.records(host, &current.session_id, from, ACTS_FOR_EVENTS)?
        };
        let promoted = records
            .iter()
            .any(|record| record.body.event_type() == "session_promoted");
        if let (true, false, Some(parent)) = (child, promoted, &current.parent) {
            let Some(parent) = store.summary(host, parent)? else {
                return Ok(None);
            };
            current = parent;
            continue;
        }
        return Ok(prompter(&records));
    }
    Ok(None)
}

/// The user who sent the latest prompt of `records`, or forked or promoted their session,
/// as a person: as the session's own machine tells whom it acts for.
fn prompter(records: &[JournalRecord]) -> Option<PersonId> {
    let person = |record: &JournalRecord| {
        let by = record.by.as_ref()?;
        Some(PersonId::new(by.as_str()))
    };
    for record in records.iter().rev() {
        match record.body.event_type() {
            "session_forked" | "session_promoted" => return person(record),
            "item_added" if record.by.is_some() => {
                let prompt = matches!(
                    record.body.decode(),
                    EventBody::ItemAdded { item }
                        if matches!(item.body, herder_protocol::ItemBody::UserMessage { .. })
                );
                if prompt {
                    return person(record);
                }
            }
            _ => {}
        }
    }
    None
}

fn refused(code: ErrorCode, message: &str) -> ErrorInfo {
    ErrorInfo {
        code,
        message: message.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;

    use herder_protocol::{
        Answerer, ApprovalId, ApprovalOutcome, Batch, HostMessage, HubMessage, Item, ItemBody,
        ItemId, LedgerEntry, LedgerEntrySpec, LedgerSession, LedgerStatus, PushEnvironment,
        PushRegistration, RawEventBody, Role, SecretRequest, ServerMessage, SessionAnswerResult,
        TurnId,
    };

    use super::*;
    use crate::auth::authenticator::enroll_known;
    use crate::fanout::Outbox;
    use crate::hub::push::{Delivery, Transport};

    /// APNs, as tests see it: what was sent, by device token.
    #[derive(Default)]
    struct Fake {
        sent: Mutex<Vec<(String, Notification)>>,
    }

    impl Transport for Fake {
        fn send<'a>(
            &'a self,
            to: &'a PushRegistration,
            notification: &'a Notification,
        ) -> Pin<Box<dyn Future<Output = Delivery> + Send + 'a>> {
            self.sent
                .lock()
                .unwrap()
                .push((to.token.clone(), notification.clone()));
            Box::pin(std::future::ready(Delivery::Sent))
        }
    }

    /// A hub with an owner, alice, and two members, bob and carol, each with a device that
    /// takes pushes and a client connected; host `mac` is alice's, with bob as its member.
    struct Hub {
        _dir: tempfile::TempDir,
        store: Arc<Mutex<HubStore>>,
        schedules: Arc<Schedules>,
        agents: Arc<PersonalAgents>,
        messages: Arc<SessionMessages>,
        asks: Asks,
        fake: Arc<Fake>,
        host: HostId,
        to_host: mpsc::UnboundedReceiver<HubMessage>,
        alice: PersonId,
        bob: PersonId,
        carol: PersonId,
        clients: HashMap<PersonId, Arc<Outbox>>,
    }

    async fn hub() -> Hub {
        let dir = tempfile::tempdir().unwrap();
        let auth = Arc::new(Auth::open(dir.path()).unwrap());
        let mut devices = Vec::new();
        for (name, role) in [
            ("alice", Role::Owner),
            ("bob", Role::Member),
            ("carol", Role::Member),
        ] {
            let (_, identity) = enroll_known(&auth, name, role, &format!("fp-{name}"));
            auth.set_push(
                &identity.device_id,
                Some(PushRegistration {
                    token: token(name).into(),
                    environment: PushEnvironment::Production,
                    topic: "sh.herder.Herder".into(),
                }),
            )
            .unwrap();
            devices.push(identity);
        }
        let person = |name: &str| {
            auth.people()
                .into_iter()
                .find(|person| person.name == name)
                .unwrap()
                .person_id
        };
        let (alice, bob, carol) = (person("alice"), person("bob"), person("carol"));
        let store = HubStore::open(dir.path().join("hub.db")).unwrap();
        let store = Arc::new(Mutex::new(store));
        let fanout = Arc::new(Fanout::default());
        let schedules = Arc::new(Schedules::new(
            Arc::clone(&store),
            Arc::clone(&auth),
            Arc::clone(&fanout),
        ));
        let agents = Arc::new(PersonalAgents::new(
            Arc::clone(&schedules),
            Arc::clone(&auth),
            Arc::clone(&store),
        ));
        let pusher = Pusher::new(Arc::clone(&auth), Arc::clone(&store));
        let fake = Arc::new(Fake::default());
        pusher.use_transport(Arc::clone(&fake) as _).unwrap();
        let messages = Arc::new(SessionMessages::default());
        let asks = Asks::new(
            Arc::clone(&store),
            Arc::clone(&auth),
            Arc::clone(&schedules),
            Arc::clone(&agents),
            Arc::clone(&fanout),
            pusher,
            Arc::clone(&messages),
        );
        let host = HostId::new("mac");
        let (_, to_host) = schedules.connect(&host);
        let facts = serde_json::from_value(serde_json::json!({
            "os": "macos",
            "arch": "aarch64",
            "owners": [alice],
            "members": [bob],
            "max_permission": "full_access",
        }))
        .unwrap();
        schedules
            .host_message(&host, HostMessage::HostFacts(facts))
            .await
            .unwrap();
        let mut clients = HashMap::new();
        for identity in devices {
            let outbox = Arc::new(Outbox::default());
            fanout.connect(&outbox, identity.role);
            fanout.connect_person(&outbox, auth.person_of(&identity.user_id));
            clients.insert(auth.person_of(&identity.user_id).unwrap(), outbox);
        }
        Hub {
            _dir: dir,
            store,
            schedules,
            agents,
            messages,
            asks,
            fake,
            host,
            to_host,
            alice,
            bob,
            carol,
            clients,
        }
    }

    /// The push token of `name`'s device, as APNs' hex.
    fn token(name: &str) -> &'static str {
        match name {
            "alice" => "a1",
            "bob" => "b0",
            _ => "c0",
        }
    }

    fn record(seq: u64, by: Option<&PersonId>, body: EventBody) -> JournalRecord {
        JournalRecord {
            seq,
            at: Timestamp::now(),
            by: by.map(|by| UserId::new(by.as_str())),
            body: RawEventBody::encode(&body).unwrap(),
        }
    }

    fn prompt(text: &str) -> EventBody {
        EventBody::ItemAdded {
            item: Item {
                agent_message: None,
                follow_up: None,
                parent_call_id: None,
                id: ItemId::new("p1"),
                turn_id: TurnId::new("t1"),
                body: ItemBody::UserMessage {
                    text: text.into(),
                    attachments: Vec::new(),
                    artifact_comments: Vec::new(),
                },
            },
        }
    }

    fn approval(id: &str, secret_request: Option<SecretRequest>) -> EventBody {
        EventBody::ApprovalRequested {
            approval_id: ApprovalId::new(id),
            turn_id: TurnId::new("t1"),
            tool_call_id: ItemId::new("c1"),
            summary: "Run `cargo test`".into(),
            routed_to: Route::User,
            reason: Some(EscalationReason::ExceedsAuthority),
            secret: None,
            secret_request,
        }
    }

    fn resolved(id: &str) -> EventBody {
        EventBody::ApprovalResolved {
            approval_id: ApprovalId::new(id),
            decision: ApprovalOutcome::Allow,
            answered_by: Answerer::default(),
        }
    }

    impl Hub {
        /// Session `id` of `mac`, a child of `parent` if given, holding `events` from seq 1.
        fn session(
            &self,
            id: &str,
            parent: Option<&str>,
            events: Vec<(Option<&PersonId>, EventBody)>,
        ) {
            let session = SessionId::new(id);
            let summary = SessionSummary {
                session_id: session.clone(),
                project_id: herder_protocol::ProjectId::new("p"),
                chat: false,
                repo: "/repo".into(),
                branch: None,
                status: SessionStatus::NeedsYou,
                prs: Vec::new(),
                parent: parent.map(SessionId::new),
                parent_host: None,
                task: Some(format!("Task {id}")),
                title: None,
                summary: None,
                head_seq: events.len() as u64,
                updated_at: Timestamp::now(),
                origin: None,
                personal_agent: None,
                schedule_run: None,
            };
            let events: Vec<JournalRecord> = events
                .into_iter()
                .enumerate()
                .map(|(at, (by, body))| record(at as u64 + 1, by, body))
                .collect();
            let mut store = self.store.lock().unwrap();
            store.put_summary(&self.host, &summary).unwrap();
            if events.is_empty() {
                return;
            }
            store
                .append(
                    &self.host,
                    &Batch {
                        session_id: session,
                        events,
                    },
                )
                .unwrap();
        }

        /// Puts session `id` of `mac` on `person`'s ledger, in task `entry`.
        fn on_ledger(&self, person: &PersonId, entry: &str, id: &str) {
            let now = Timestamp::now();
            let entry = LedgerEntry {
                entry_id: LedgerEntryId::new(entry),
                spec: LedgerEntrySpec {
                    goal: "Ship it".into(),
                    sessions: vec![LedgerSession {
                        session_id: SessionId::new(id),
                        host_id: self.host.clone(),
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
                created_at: now,
                updated_at: now,
                stalled: false,
                write_backs: Vec::new(),
                answered_at: None,
                seen_at: None,
                checked_by: None,
                check_failures: 0,
            };
            let user = UserId::new(person.as_str());
            assert!(
                self.store
                    .lock()
                    .unwrap()
                    .put_ledger_entry(&user, &entry)
                    .unwrap()
            );
        }

        /// Has `person`'s agent run.
        fn agent_runs(&self, person: &PersonId) {
            let agent = LedgerSession {
                session_id: SessionId::new(format!("agent-{person}")),
                host_id: self.host.clone(),
            };
            self.agents.runs_for_test(person, agent);
        }

        /// The new events of session `id`, as replication hands them over.
        async fn replicate(&self, id: &str, from: u64, events: Vec<EventBody>) {
            let events: Vec<JournalRecord> = events
                .into_iter()
                .enumerate()
                .map(|(at, body)| record(from + at as u64, None, body))
                .collect();
            let session = SessionId::new(id);
            self.store
                .lock()
                .unwrap()
                .append(
                    &self.host,
                    &Batch {
                        session_id: session.clone(),
                        events: events.clone(),
                    },
                )
                .unwrap();
            self.asks.take(&self.host, &session, &events, None);
            self.asks.turn().await.unwrap();
        }

        /// The latest list `person`'s client got, if it got one since asked last.
        fn list(&self, person: &PersonId) -> Option<Vec<PendingAsk>> {
            let outbox = &self.clients[person];
            let mut latest = None;
            while let Some(message) = outbox.pop() {
                if let ServerMessage::PendingAsks { asks } = message {
                    latest = Some(asks);
                }
            }
            latest
        }

        /// Whose devices were pushed to, once the pushes went.
        async fn pushed(&self) -> Vec<&'static str> {
            for _ in 0..20 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let sent = std::mem::take(&mut *self.fake.sent.lock().unwrap());
            let mut to: Vec<&str> = sent
                .into_iter()
                .map(|(sent_to, _)| {
                    ["alice", "bob", "carol"]
                        .into_iter()
                        .find(|name| token(name) == sent_to)
                        .unwrap()
                })
                .collect();
            to.sort();
            to
        }

        fn notes(&self, person: &PersonId) -> Vec<String> {
            let notes = self.store.lock().unwrap().agent_notes(person).unwrap();
            notes.into_iter().map(|note| note.text).collect()
        }
    }

    fn sessions(asks: &[PendingAsk]) -> Vec<&str> {
        asks.iter().map(|ask| ask.session_id.as_str()).collect()
    }

    /// alice's ledger session `work`, which she prompted, and its child `child`.
    fn alices_work(hub: &Hub) {
        hub.on_ledger(&hub.alice, "e1", "work");
        hub.session(
            "work",
            None,
            vec![(Some(&hub.alice), prompt("Fix the login."))],
        );
        hub.session("child", Some("work"), Vec::new());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_owners_agent_run_childs_approval_goes_to_the_agent_then_to_her_once_it_times_out() {
        let hub = hub().await;
        alices_work(&hub);
        hub.agent_runs(&hub.alice);
        hub.replicate("child", 1, vec![approval("a1", None)]).await;

        // Held for her agent: noted to it, and neither listed nor pushed.
        let notes = hub.notes(&hub.alice);
        assert!(
            notes
                .iter()
                .any(|note| note.contains("child") && note.contains("approval_id a1")),
            "{notes:?}"
        );
        assert_eq!(hub.list(&hub.alice).unwrap_or_default(), []);
        assert!(hub.pushed().await.is_empty());

        // Not settled in time: it goes to the people who see the machine, once.
        hub.agents
            .clock()
            .advance(AGENT_TIMEOUT + Duration::from_secs(1));
        hub.asks.turn().await.unwrap();
        let listed = hub.list(&hub.alice).unwrap();
        assert_eq!(sessions(&listed), ["child"]);
        assert_eq!(listed[0].entry_id, Some(LedgerEntryId::new("e1")));
        assert_eq!(listed[0].parent, Some(SessionId::new("work")));
        assert_eq!(listed[0].title.as_deref(), Some("Task child"));
        assert_eq!(sessions(&hub.list(&hub.bob).unwrap()), ["child"]);
        assert_eq!(hub.pushed().await, ["alice", "bob"]);
        hub.asks.turn().await.unwrap();
        assert!(hub.pushed().await.is_empty(), "pushed once");

        // Answered: off every list, and the note taken back.
        hub.replicate("child", 2, vec![resolved("a1")]).await;
        assert_eq!(hub.list(&hub.alice).unwrap(), []);
        assert_eq!(hub.list(&hub.bob).unwrap(), []);
        for _ in 0..50 {
            if hub.notes(&hub.alice).is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(hub.notes(&hub.alice), Vec::<String>::new());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_held_ask_goes_to_its_person_once_the_agent_stops() {
        let hub = hub().await;
        alices_work(&hub);
        hub.agent_runs(&hub.alice);
        hub.replicate("child", 1, vec![approval("a1", None)]).await;
        assert_eq!(hub.list(&hub.alice).unwrap_or_default(), []);
        // An owner turns the personal agent off.
        hub.agents.set_enabled(false);
        hub.asks.turn().await.unwrap();
        assert_eq!(sessions(&hub.list(&hub.alice).unwrap()), ["child"]);
        assert_eq!(hub.pushed().await, ["alice", "bob"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_members_work_is_listed_at_once_for_those_who_see_its_machine() {
        let hub = hub().await;
        hub.on_ledger(&hub.bob, "e2", "bobs");
        hub.session("bobs", None, vec![(Some(&hub.bob), prompt("Rename it."))]);
        hub.agent_runs(&hub.bob);
        hub.replicate("bobs", 2, vec![approval("a1", None)]).await;
        let bobs = hub.list(&hub.bob).unwrap();
        assert_eq!(sessions(&bobs), ["bobs"]);
        assert_eq!(bobs[0].entry_id, Some(LedgerEntryId::new("e2")));
        let alices = hub.list(&hub.alice).unwrap();
        assert_eq!(sessions(&alices), ["bobs"]);
        assert_eq!(alices[0].entry_id, None, "not her task");
        // carol has no role on the machine.
        assert_eq!(hub.list(&hub.carol).unwrap_or_default(), []);
        assert_eq!(hub.pushed().await, ["alice", "bob"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_secrets_request_is_listed_at_once() {
        let hub = hub().await;
        alices_work(&hub);
        hub.agent_runs(&hub.alice);
        let request = SecretRequest {
            set: "default".into(),
            name: "GITHUB_TOKEN".into(),
            description: String::new(),
            replaces: false,
        };
        hub.replicate("child", 1, vec![approval("a1", Some(request))])
            .await;
        assert_eq!(sessions(&hub.list(&hub.alice).unwrap()), ["child"]);
        assert!(hub.notes(&hub.alice).is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_turns_end_clears_its_asks() {
        let hub = hub().await;
        hub.session("solo", None, vec![(Some(&hub.alice), prompt("Go."))]);
        hub.replicate("solo", 2, vec![approval("a1", None)]).await;
        assert_eq!(sessions(&hub.list(&hub.alice).unwrap()), ["solo"]);
        let ended = EventBody::TurnInterrupted {
            turn_id: TurnId::new("t1"),
        };
        hub.replicate("solo", 3, vec![ended]).await;
        assert_eq!(hub.list(&hub.alice).unwrap(), []);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_answer_goes_to_the_sessions_machine_for_the_person() {
        let mut hub = hub().await;
        hub.session("solo", None, vec![(Some(&hub.alice), prompt("Go."))]);
        hub.replicate("solo", 2, vec![approval("a1", None)]).await;
        let alice = UserId::new(hub.alice.as_str());
        let answer = |id: &str| SessionAnswerBody::Approval {
            approval_id: ApprovalId::new(id),
            decision: ApprovalDecision::Allow,
        };

        let unknown = hub
            .asks
            .answer(
                &alice,
                hub.host.clone(),
                SessionId::new("solo"),
                answer("a9"),
            )
            .await;
        assert_eq!(unknown.unwrap_err().code, ErrorCode::NotFound);

        let answering = hub.asks.answer(
            &alice,
            hub.host.clone(),
            SessionId::new("solo"),
            answer("a1"),
        );
        let machine = async {
            let Some(HubMessage::SessionAnswer(sent)) = hub.to_host.recv().await else {
                panic!("no answer went to the machine");
            };
            assert_eq!(sent.person, hub.alice);
            assert_eq!(sent.session_id, SessionId::new("solo"));
            assert_eq!(sent.answer, answer("a1"));
            hub.messages.answered(
                &hub.host,
                SessionAnswerResult {
                    request_id: sent.request_id,
                    outcome: SessionAnswerOutcome::Answered,
                },
                &hub.schedules,
            );
        };
        let (answered, ()) = tokio::join!(answering, machine);
        assert_eq!(answered.unwrap(), CommandResult::Applied);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn allowing_a_secrets_request_is_refused() {
        let hub = hub().await;
        hub.session("solo", None, vec![(Some(&hub.alice), prompt("Go."))]);
        let request = SecretRequest {
            set: "default".into(),
            name: "GITHUB_TOKEN".into(),
            description: String::new(),
            replaces: false,
        };
        hub.replicate("solo", 2, vec![approval("a1", Some(request))])
            .await;
        let allow = SessionAnswerBody::Approval {
            approval_id: ApprovalId::new("a1"),
            decision: ApprovalDecision::Allow,
        };
        let refused = hub
            .asks
            .answer(
                &UserId::new(hub.alice.as_str()),
                hub.host.clone(),
                SessionId::new("solo"),
                allow,
            )
            .await;
        assert_eq!(refused.unwrap_err().code, ErrorCode::Forbidden);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_asks_open_when_the_hub_stopped_are_read_back_and_only_new_ones_push() {
        let hub = hub().await;
        // One listed before the hub stopped, and one its agent still had.
        hub.session(
            "solo",
            None,
            vec![
                (Some(&hub.alice), prompt("Go.")),
                (None, approval("a1", None)),
            ],
        );
        hub.on_ledger(&hub.alice, "e1", "work");
        hub.session("work", None, vec![(Some(&hub.alice), prompt("Fix it."))]);
        hub.session("child", Some("work"), vec![(None, approval("a2", None))]);
        hub.agent_runs(&hub.alice);
        hub.asks.rebuild().await.unwrap();
        hub.asks.turn().await.unwrap();
        assert_eq!(sessions(&hub.list(&hub.alice).unwrap()), ["solo"]);
        assert!(hub.pushed().await.is_empty());

        hub.agents
            .clock()
            .advance(AGENT_TIMEOUT + Duration::from_secs(1));
        hub.asks.turn().await.unwrap();
        assert_eq!(sessions(&hub.list(&hub.alice).unwrap()), ["solo", "child"]);
        assert_eq!(hub.pushed().await, ["alice", "bob"]);
    }
}
