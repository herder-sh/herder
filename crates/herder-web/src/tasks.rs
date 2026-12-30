//! The Tasks board (`docs/specs/agent-todos.md`, Decided in P43.5): the person's native tasks
//! and the tracker items none of them completes, each a card in one column. Needs you, To do,
//! Working, Checking and Done, with lanes by area for one project and by project for All
//! projects. Where a task sits and why it needs its person is `herder-client-core`'s
//! (`task_stage`, `check_count`, `needs_you`); the words on a card are the web app's.

use std::collections::BTreeMap;

use herder_client_core::{CheckCount, NeedsYou, TaskStage, check_count, needs_you, task_stage};
use herder_protocol::{
    AreaId, HostId, LedgerEntry, LedgerEntryId, LedgerEvidence, LedgerRefRole, LedgerRefTarget,
    LedgerStatus, LedgerWait, LedgerWriteBackState, ProjectArea, ProjectId, SessionId,
    SessionStatus, TaskSection, TaskState, Timestamp, Tracker, TrackerTask,
};

use crate::asks::HubAsk;
use crate::fleet::Place;

/// A column of the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Column {
    /// What waits for the person, whatever its stage.
    NeedsYou,
    ToDo,
    Working,
    Checking,
    Done,
}

impl Column {
    /// The columns, left to right.
    pub const ALL: [Column; 5] = [
        Column::NeedsYou,
        Column::ToDo,
        Column::Working,
        Column::Checking,
        Column::Done,
    ];

    /// The stage columns, as the phone's segmented control has them.
    pub const STAGES: [Column; 4] = [
        Column::ToDo,
        Column::Working,
        Column::Checking,
        Column::Done,
    ];

    /// Its place in [`Column::ALL`].
    pub fn index(self) -> usize {
        match self {
            Column::NeedsYou => 0,
            Column::ToDo => 1,
            Column::Working => 2,
            Column::Checking => 3,
            Column::Done => 4,
        }
    }

    /// Its heading.
    pub fn title(self) -> &'static str {
        match self {
            Column::NeedsYou => "Needs you",
            Column::ToDo => "To do",
            Column::Working => "Working",
            Column::Checking => "Checking",
            Column::Done => "Done today",
        }
    }

    /// Its short name, on the phone's segmented control and the stepper.
    pub fn short(self) -> &'static str {
        match self {
            Column::Done => "Done",
            other => other.title(),
        }
    }

    /// Its class, for its dot's colour and for tests.
    pub fn class(self) -> &'static str {
        match self {
            Column::NeedsYou => "needs",
            Column::ToDo => "todo",
            Column::Working => "working",
            Column::Checking => "checking",
            Column::Done => "done",
        }
    }

    fn of(stage: TaskStage) -> Column {
        match stage {
            TaskStage::ToDo => Column::ToDo,
            TaskStage::Working => Column::Working,
            TaskStage::Checking => Column::Checking,
            TaskStage::Done => Column::Done,
        }
    }
}

/// Which card: a native task, or a tracker item.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum CardKey {
    Entry(LedgerEntryId),
    Item {
        tracker: Tracker,
        task_id: String,
    },
    /// A session's ask that names no task on the board, by its [`crate::asks::AskId::attr`].
    Ask(String),
}

impl CardKey {
    /// The key as a page attribute, for keyboard moves and tests.
    pub fn attr(&self) -> String {
        match self {
            CardKey::Entry(id) => format!("entry:{id}"),
            CardKey::Item { tracker, task_id } => format!("{}:{task_id}", tracker.as_str()),
            CardKey::Ask(id) => format!("ask:{id}"),
        }
    }
}

/// The small glyph before a Needs-you card's ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Question,
    Person,
    /// Checks failed: the one red glyph.
    Failed,
    Merge,
    Stalled,
}

/// The one quiet button of a Needs-you card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Answer the agent's question, with `reply_to_task`.
    Answer,
    /// Open the task's page.
    Review,
    /// Open its pull request.
    Merge(Option<String>),
    /// Start the tracker item's run again.
    Retry,
}

impl Action {
    pub fn label(&self) -> &'static str {
        match self {
            Action::Answer => "Answer",
            Action::Review => "Review",
            Action::Merge(_) => "Merge",
            Action::Retry => "Start again",
        }
    }
}

/// What a Needs-you card asks of the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub text: String,
    pub glyph: Glyph,
    pub action: Action,
}

/// Where a card's pull request stands, as far as the board knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrState {
    Open,
    /// Every check passed, and it waits to merge.
    Ready,
    Merged,
}

impl PrState {
    pub fn word(self) -> &'static str {
        match self {
            PrState::Open => "open",
            PrState::Ready => "ready",
            PrState::Merged => "merged",
        }
    }
}

/// A card's pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pr {
    /// "#1520", or the URL when it names no number.
    pub label: String,
    pub url: String,
    pub state: PrState,
}

/// What a card's work is doing now: a session's state, a wait, or its checker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Live {
    pub text: String,
    /// A session of it runs.
    pub running: bool,
    /// It is its checker's.
    pub checker: bool,
}

/// One card of the board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub key: CardKey,
    pub title: String,
    /// The column it shows in: Needs you over its stage.
    pub column: Column,
    /// Its stage, under Needs you too.
    pub stage: Column,
    /// Its herder project; none shows as "No project".
    pub project: Option<(ProjectId, String)>,
    pub area: Option<(AreaId, String)>,
    pub ask: Option<Ask>,
    /// The hub's ask it shows, in place of `ask`: a card of the Needs you column, answered on
    /// the card (`docs/specs/asks.md`).
    pub pending: Option<HubAsk>,
    pub live: Option<Live>,
    pub checks: CheckCount,
    pub pr: Option<Pr>,
    /// The tracker it comes from or completes.
    pub tracker: Option<Tracker>,
    /// "New from Basecamp": a tracker item not started, which Start starts.
    pub intake: Option<String>,
    pub start: bool,
    /// It came from the person's message and has nothing else to show.
    pub from_message: bool,
    /// A done task finished today, which the Done column shows.
    pub today: bool,
    /// When it last changed; a tracker item has none.
    pub updated: Option<Timestamp>,
}

impl Card {
    /// "project · area", "No project", or as much as it has.
    pub fn place(&self) -> String {
        let project = self
            .project
            .as_ref()
            .map_or("No project", |(_, name)| name.as_str());
        match &self.area {
            Some((_, area)) => format!("{project} · {area}"),
            None => project.to_owned(),
        }
    }

    fn matches(&self, search: &str) -> bool {
        let words = search.trim().to_lowercase();
        if words.is_empty() {
            return true;
        }
        let asks = self.pending.as_ref().map(HubAsk::line).unwrap_or_default();
        let haystack = format!("{} {} {asks}", self.title, self.place()).to_lowercase();
        words.split_whitespace().all(|word| haystack.contains(word))
    }
}

/// A session of the fleet, as a card tells of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionSeen {
    pub project: Option<(ProjectId, String)>,
    pub status: SessionStatus,
    pub machine: String,
    pub title: String,
    /// The machine this browser opens it through.
    pub via: HostId,
}

/// Every session of `places`, by id.
pub fn sessions(places: &[Place]) -> BTreeMap<SessionId, SessionSeen> {
    let mut seen = BTreeMap::new();
    for place in places {
        for row in &place.sessions {
            seen.entry(SessionId::new(row.id.clone()))
                .or_insert_with(|| SessionSeen {
                    project: row.project.clone(),
                    status: row.status,
                    machine: place.name.clone(),
                    title: row.title.clone(),
                    via: row.via.clone(),
                });
        }
    }
    seen
}

/// What the board is made from.
pub struct Sources<'a> {
    /// The person's ledger.
    pub entries: &'a [LedgerEntry],
    /// The tracker items they see.
    pub items: &'a [TrackerTask],
    /// Each project's areas, in order.
    pub areas: &'a BTreeMap<ProjectId, Vec<ProjectArea>>,
    /// The fleet's projects, by name.
    pub projects: &'a [(ProjectId, String)],
    /// The fleet's sessions.
    pub sessions: &'a BTreeMap<SessionId, SessionSeen>,
    /// The machines' names, for a tracker item's run.
    pub machines: &'a BTreeMap<HostId, String>,
    /// The start of today, in the person's time zone.
    pub today: Timestamp,
    /// The hub's pending asks, oldest first.
    pub asks: &'a [HubAsk],
    /// Show the Basecamp to-dos assigned to the person from Basecamp projects that feed no
    /// herder project: this device's choice, off at first.
    pub unlinked: bool,
}

impl Sources<'_> {
    fn project(&self, id: &ProjectId) -> (ProjectId, String) {
        let name = self
            .projects
            .iter()
            .find(|(project, _)| project == id)
            .map(|(_, name)| name.clone())
            .unwrap_or_else(|| {
                let id = id.to_string();
                id.rsplit('/').next().unwrap_or(&id).to_owned()
            });
        (id.clone(), name)
    }

    /// The project and name of `area`, whichever project holds it.
    fn area(&self, area: &AreaId) -> Option<(ProjectId, String)> {
        self.areas.iter().find_map(|(project, areas)| {
            areas
                .iter()
                .find(|one| &one.area_id == area)
                .map(|one| (project.clone(), one.name.clone()))
        })
    }
}

/// Every card of the board: the native tasks that are not dropped, and the tracker items no
/// native task stands for; then a card per pending ask: the card of the ask's task when it is
/// on the board and shows no other ask, else a card of the session that asks.
pub fn cards(sources: &Sources) -> Vec<Card> {
    let mut cards: Vec<Card> = sources
        .entries
        .iter()
        .filter_map(|entry| entry_card(sources, entry))
        .collect();
    cards.extend(
        sources
            .items
            .iter()
            .filter(|item| sources.unlinked || !unlinked_basecamp(item))
            .filter(|item| !stands_for(sources.entries, item))
            .filter_map(|item| item_card(sources, item)),
    );
    for ask in sources.asks {
        let task = ask.ask.entry_id.as_ref().and_then(|id| {
            cards
                .iter_mut()
                .find(|card| card.key == CardKey::Entry(id.clone()) && card.pending.is_none())
        });
        match task {
            Some(card) => {
                card.column = Column::NeedsYou;
                card.pending = Some(ask.clone());
            }
            None => cards.push(ask_card(sources, ask)),
        }
    }
    cards
}

/// A Basecamp to-do assigned to the person from a Basecamp project that feeds no herder
/// project: the board hides it unless the person shows them (Decided in P43.9).
pub fn unlinked_basecamp(item: &TrackerTask) -> bool {
    item.task.tracker == Tracker::Basecamp
        && item.section == TaskSection::AssignedToMe
        && item.project_id.is_none()
}

/// The card of a session's ask that names no task on the board: titled by the session, in its
/// project.
fn ask_card(sources: &Sources, ask: &HubAsk) -> Card {
    let title = ask
        .ask
        .title
        .clone()
        .filter(|title| !title.trim().is_empty())
        .or_else(|| {
            sources
                .sessions
                .get(&ask.ask.session_id)
                .map(|seen| seen.title.clone())
        })
        .unwrap_or_else(|| "Session".to_owned());
    Card {
        key: CardKey::Ask(ask.id().attr()),
        title,
        column: Column::NeedsYou,
        stage: Column::Working,
        project: Some(sources.project(&ask.ask.project_id)),
        area: None,
        ask: None,
        pending: Some(ask.clone()),
        live: None,
        checks: CheckCount::default(),
        pr: None,
        tracker: None,
        intake: None,
        start: false,
        from_message: false,
        today: false,
        updated: Some(ask.ask.asked_at),
    }
}

/// Whether a native task stands for `item`: the hub names one, or one not dropped completes
/// it.
fn stands_for(entries: &[LedgerEntry], item: &TrackerTask) -> bool {
    item.entry_id.is_some()
        || entries.iter().any(|entry| {
            entry.spec.status != LedgerStatus::Dropped
                && entry.spec.refs.iter().any(|one| {
                    one.role == LedgerRefRole::Completes
                        && matches!(&one.target, LedgerRefTarget::Task(task)
                            if task.tracker == item.task.tracker && task.task_id == item.task.task_id)
                })
        })
}

fn entry_card(sources: &Sources, entry: &LedgerEntry) -> Option<Card> {
    let stage = Column::of(task_stage(entry)?);
    let spec = &entry.spec;
    let main = spec
        .sessions
        .first()
        .and_then(|session| sources.sessions.get(&session.session_id));
    let area = spec.area.as_ref().and_then(|id| {
        sources
            .area(id)
            .map(|(project, name)| (project, (id.clone(), name)))
    });
    let project = match &area {
        Some((project, _)) => Some(sources.project(project)),
        None => main.and_then(|session| session.project.clone()),
    };
    let checks = check_count(entry);
    let ask = needs_you(entry).map(|needs| ask(&needs));
    let pr = pr(entry, ask.as_ref());
    let tracker = spec.refs.iter().find_map(|one| match &one.target {
        LedgerRefTarget::Task(task) => Some(task.tracker),
        LedgerRefTarget::Url(_) => None,
    });
    let live = live(sources, entry, stage, checks);
    Some(Card {
        key: CardKey::Entry(entry.entry_id.clone()),
        title: spec.goal.clone(),
        column: if ask.is_some() {
            Column::NeedsYou
        } else {
            stage
        },
        stage,
        project,
        area: area.map(|(_, area)| area),
        from_message: !spec.from.is_empty() && spec.refs.is_empty() && live.is_none(),
        ask,
        pending: None,
        live,
        checks,
        pr,
        tracker,
        intake: None,
        start: false,
        today: stage == Column::Done && entry.updated_at >= sources.today,
        updated: Some(entry.updated_at),
    })
}

/// The words of a Needs-you card, and its button.
pub fn ask(needs: &NeedsYou) -> Ask {
    match needs {
        NeedsYou::Question { question } => Ask {
            text: question.as_ref().map_or_else(
                || "Asks you a question".to_owned(),
                |question| format!("Asks: {question}"),
            ),
            glyph: Glyph::Question,
            action: Action::Answer,
        },
        NeedsYou::NeedsPerson { criterion, .. } => Ask {
            text: format!("Needs your call: {criterion}"),
            glyph: Glyph::Person,
            action: Action::Review,
        },
        NeedsYou::ChecksFailed {
            failures,
            criterion,
            evidence,
        } => {
            let mut text = match failures {
                1 => "Checks failed once".to_owned(),
                2 => "Checks failed twice".to_owned(),
                n => format!("Checks failed {n} times"),
            };
            if let Some(why) = evidence.as_deref().or(criterion.as_deref()) {
                text.push_str(" · ");
                text.push_str(why);
            }
            Ask {
                text,
                glyph: Glyph::Failed,
                action: Action::Review,
            }
        }
        NeedsYou::ReadyToMerge { checks, pr } => Ask {
            text: format!(
                "Checks passed {} of {} · ready to merge",
                checks.passed, checks.total
            ),
            glyph: Glyph::Merge,
            action: Action::Merge(pr.clone()),
        },
        NeedsYou::Stalled => Ask {
            text: "Stalled: the agent stopped coming back to it".to_owned(),
            glyph: Glyph::Stalled,
            action: Action::Review,
        },
    }
}

/// "#1520" for a pull request's URL.
pub fn pr_label(url: &str) -> String {
    url.trim_end_matches('/')
        .rsplit_once("/pull/")
        .map_or_else(|| url.to_owned(), |(_, number)| format!("#{number}"))
}

fn pr(entry: &LedgerEntry, ask: Option<&Ask>) -> Option<Pr> {
    let spec = &entry.spec;
    let url = spec
        .evidence
        .iter()
        .find_map(|evidence| match evidence {
            LedgerEvidence::Pr { url } => Some(url.clone()),
            _ => None,
        })
        .or_else(|| spec.prs.last().cloned())?;
    let state = if spec.status == LedgerStatus::Done {
        PrState::Merged
    } else if matches!(
        ask,
        Some(Ask {
            action: Action::Merge(_),
            ..
        })
    ) {
        PrState::Ready
    } else {
        PrState::Open
    };
    Some(Pr {
        label: pr_label(&url),
        url,
        state,
    })
}

fn live(sources: &Sources, entry: &LedgerEntry, stage: Column, checks: CheckCount) -> Option<Live> {
    let spec = &entry.spec;
    let quiet = |text: String| Live {
        text,
        running: false,
        checker: false,
    };
    if stage == Column::Checking {
        let checker = entry
            .checked_by
            .as_ref()
            .and_then(|id| sources.sessions.get(id));
        return Some(Live {
            text: match (&entry.checked_by, checks.total) {
                (None, _) => "Waiting for a checker".to_owned(),
                (Some(_), 0) => "Checker at work".to_owned(),
                (Some(_), total) => format!("Checker: {} of {total} passed", checks.passed),
            },
            running: checker.is_some_and(|seen| seen.status == SessionStatus::Running),
            checker: true,
        });
    }
    if spec.status == LedgerStatus::Blocked {
        return Some(quiet(match spec.blocked_on.as_deref() {
            Some(LedgerWait::Session { .. }) => "Waiting on a session".to_owned(),
            Some(LedgerWait::Question { .. }) => "Waiting for your answer".to_owned(),
            Some(LedgerWait::Pr { url }) => format!("Waiting on PR {}", pr_label(url)),
            Some(LedgerWait::Text { text }) => format!("Waiting: {text}"),
            Some(LedgerWait::Unknown) | None => "Waiting".to_owned(),
        }));
    }
    if stage == Column::Done {
        return None;
    }
    let session = spec
        .sessions
        .first()
        .and_then(|session| sources.sessions.get(&session.session_id))?;
    Some(Live {
        text: match session.status {
            SessionStatus::Running => format!("Running on {}", session.machine),
            status => format!(
                "{} on {}",
                crate::fleet::status_text(status),
                session.machine
            ),
        },
        running: session.status == SessionStatus::Running,
        checker: false,
    })
}

fn tracker_name(tracker: Tracker) -> &'static str {
    match tracker {
        Tracker::Basecamp => "Basecamp",
        Tracker::Jira => "Jira",
    }
}

fn item_card(sources: &Sources, item: &TrackerTask) -> Option<Card> {
    let project = item.project_id.as_ref().map(|id| sources.project(id));
    let area = item
        .area_id
        .as_ref()
        .and_then(|id| sources.area(id).map(|(_, name)| (id.clone(), name)));
    let machine = || {
        item.host_id
            .as_ref()
            .and_then(|host| sources.machines.get(host).cloned())
    };
    let (stage, live, ask) = match item.state {
        TaskState::New => (Column::ToDo, None, None),
        TaskState::Queued => (
            Column::Working,
            Some(Live {
                text: "Queued to start".to_owned(),
                running: false,
                checker: false,
            }),
            None,
        ),
        TaskState::Running | TaskState::PrOpen => (
            Column::Working,
            Some(Live {
                text: machine().map_or_else(
                    || "Running".to_owned(),
                    |machine| format!("Running on {machine}"),
                ),
                running: item.state == TaskState::Running,
                checker: false,
            }),
            None,
        ),
        TaskState::Failed => (
            Column::Working,
            None,
            Some(Ask {
                text: item.message.as_ref().map_or_else(
                    || "Its run failed".to_owned(),
                    |why| format!("Its run failed: {why}"),
                ),
                glyph: Glyph::Stalled,
                action: Action::Retry,
            }),
        ),
        TaskState::ClosedInTracker => return None,
    };
    let new = item.state == TaskState::New;
    Some(Card {
        key: CardKey::Item {
            tracker: item.task.tracker,
            task_id: item.task.task_id.clone(),
        },
        title: item.title.clone(),
        column: if ask.is_some() {
            Column::NeedsYou
        } else {
            stage
        },
        stage,
        project,
        area,
        ask,
        pending: None,
        live,
        checks: CheckCount::default(),
        pr: item.pr_url.as_ref().map(|url| Pr {
            label: pr_label(url),
            url: url.clone(),
            state: PrState::Open,
        }),
        tracker: Some(item.task.tracker),
        intake: new.then(|| match item.task.tracker {
            Tracker::Basecamp => "New from Basecamp".to_owned(),
            Tracker::Jira => format!("New from Jira · {}", item.task.task_id),
        }),
        start: new,
        from_message: false,
        today: false,
        updated: None,
    })
}

/// What the board shows of the cards.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    /// One project; all of them when none.
    pub project: Option<ProjectId>,
    /// One area of that project.
    pub area: Option<AreaId>,
    pub search: String,
}

/// The cards `filter` shows.
pub fn shown(cards: &[Card], filter: &Filter) -> Vec<Card> {
    cards
        .iter()
        .filter(|card| {
            filter
                .project
                .as_ref()
                .is_none_or(|project| card.project.as_ref().is_some_and(|(id, _)| id == project))
        })
        .filter(|card| {
            filter
                .area
                .as_ref()
                .is_none_or(|area| card.area.as_ref().is_some_and(|(id, _)| id == area))
        })
        .filter(|card| card.matches(&filter.search))
        .cloned()
        .collect()
}

/// Whether the Done column shows a done card: today's, or every one with All done.
pub fn on_board(card: &Card, all_done: bool) -> bool {
    card.column != Column::Done || card.today || all_done
}

/// The cards of each column, in [`Column::ALL`]'s order: the hub's asks first, oldest first;
/// then the latest change first, and the tracker items, which have no time, after the native
/// tasks by title.
pub fn columns(cards: &[Card]) -> [Vec<Card>; 5] {
    let mut columns: [Vec<Card>; 5] = Default::default();
    for card in cards {
        columns[card.column.index()].push(card.clone());
    }
    let asked = |card: &Card| card.pending.as_ref().map(|ask| ask.ask.asked_at);
    for column in &mut columns {
        column.sort_by(|a, b| match (asked(a), asked(b)) {
            (Some(a), Some(b)) => a.cmp(&b),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => b
                .updated
                .cmp(&a.updated)
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase())),
        });
    }
    columns
}

/// How the board is cut into lanes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaneBy {
    /// One lane per area of the project, in its order.
    Area,
    /// One lane per project, by name, "No project" last.
    Project,
}

/// A lane across the columns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lane {
    pub title: String,
    pub cards: Vec<Card>,
}

impl Lane {
    pub fn columns(&self) -> [Vec<Card>; 5] {
        columns(&self.cards)
    }
}

/// The lanes of `cards`. By area: each of `areas` not archived, even with no cards, as each
/// area has its lane, then "No area" when a card has none. By project: each project with a
/// card, then "No project".
pub fn lanes(cards: &[Card], by: &LaneBy, areas: &[ProjectArea]) -> Vec<Lane> {
    let mut lanes = Vec::new();
    match by {
        LaneBy::Area => {
            for area in areas.iter().filter(|area| !area.archived) {
                lanes.push(Lane {
                    title: area.name.clone(),
                    cards: cards
                        .iter()
                        .filter(|card| {
                            card.area
                                .as_ref()
                                .is_some_and(|(id, _)| *id == area.area_id)
                        })
                        .cloned()
                        .collect(),
                });
            }
            let lost: Vec<Card> = cards
                .iter()
                .filter(|card| {
                    card.area.as_ref().is_none_or(|(id, _)| {
                        !areas
                            .iter()
                            .any(|area| !area.archived && area.area_id == *id)
                    })
                })
                .cloned()
                .collect();
            if !lost.is_empty() {
                lanes.push(Lane {
                    title: "No area".to_owned(),
                    cards: lost,
                });
            }
        }
        LaneBy::Project => {
            let mut by_project: BTreeMap<(String, String), Vec<Card>> = BTreeMap::new();
            let mut none = Vec::new();
            for card in cards {
                match &card.project {
                    Some((id, name)) => by_project
                        .entry((name.to_lowercase(), id.to_string()))
                        .or_default()
                        .push(card.clone()),
                    None => none.push(card.clone()),
                }
            }
            for (_, cards) in by_project {
                let title = cards
                    .first()
                    .and_then(|card| card.project.as_ref())
                    .map(|(_, name)| name.clone())
                    .unwrap_or_default();
                lanes.push(Lane { title, cards });
            }
            if !none.is_empty() {
                lanes.push(Lane {
                    title: "No project".to_owned(),
                    cards: none,
                });
            }
        }
    }
    lanes
}

/// Each area's count of `cards`, for the chip bar.
pub fn area_counts(cards: &[Card], areas: &[ProjectArea]) -> Vec<(ProjectArea, usize)> {
    areas
        .iter()
        .filter(|area| !area.archived)
        .map(|area| {
            let count = cards
                .iter()
                .filter(|card| {
                    card.area
                        .as_ref()
                        .is_some_and(|(id, _)| *id == area.area_id)
                })
                .count();
            (area.clone(), count)
        })
        .collect()
}

/// "3 working · 2 checking · 6 done today", the toolbar's line: what each column shows,
/// so a task that needs the person counts there and not as working.
pub fn counts(cards: &[Card]) -> Vec<(Column, String)> {
    let count = |column: Column| {
        cards
            .iter()
            .filter(|card| card.column == column && (column != Column::Done || card.today))
            .count()
    };
    [
        (Column::Working, "working"),
        (Column::Checking, "checking"),
        (Column::Done, "done today"),
    ]
    .into_iter()
    .map(|(column, word)| (column, format!("{} {word}", count(column))))
    .collect()
}

/// What a link of an area says: "Basecamp to-do list", and its list, component or label.
pub fn link_words(link: &herder_protocol::AreaLink) -> (&'static str, String) {
    match link {
        herder_protocol::AreaLink::BasecampList { list_id } => {
            ("Basecamp to-do list", list_id.clone())
        }
        herder_protocol::AreaLink::JiraComponent { name } => ("Jira component", name.clone()),
        herder_protocol::AreaLink::JiraLabel { name } => ("Jira label", name.clone()),
    }
}

/// The tracker's name, as "From Basecamp" says it.
pub fn source_name(tracker: Tracker) -> &'static str {
    tracker_name(tracker)
}

/// What a task's record says happened to it, oldest first: when it was made, answered,
/// completed in its tracker, and last changed.
pub fn timeline(entry: &LedgerEntry) -> Vec<(Timestamp, String)> {
    let made = if entry.spec.from.is_empty() {
        "Task made"
    } else {
        "Task made from your message"
    };
    let mut events = vec![(entry.created_at, made.to_owned())];
    if let Some(answered) = entry.answered_at {
        events.push((answered, "Answered".to_owned()));
    }
    for write_back in &entry.write_backs {
        if let LedgerWriteBackState::Made { at } = write_back.state {
            let tracker = tracker_name(write_back.task.tracker);
            events.push((at, format!("Completed in {tracker}")));
        }
    }
    if entry.updated_at > entry.created_at {
        let stage = task_stage(entry).map_or("Dropped", |stage| match stage {
            TaskStage::ToDo => "To do",
            TaskStage::Working => "Working",
            TaskStage::Checking => "Checking",
            TaskStage::Done => "Done",
        });
        events.push((entry.updated_at, format!("Last change · {stage}")));
    }
    events.sort_by_key(|(at, _)| *at);
    events
}

/// The columns a task's stepper walks, and where it is.
pub fn stepper(stage: Column) -> Vec<(Column, Step)> {
    let at = Column::STAGES
        .iter()
        .position(|one| *one == stage)
        .unwrap_or(0);
    Column::STAGES
        .iter()
        .enumerate()
        .map(|(i, column)| {
            let step = match i.cmp(&at) {
                std::cmp::Ordering::Less => Step::Past,
                std::cmp::Ordering::Equal => Step::Now,
                std::cmp::Ordering::Greater => Step::Ahead,
            };
            (*column, step)
        })
        .collect()
}

/// A step of the stepper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Past,
    Now,
    Ahead,
}

#[cfg(test)]
mod tests {
    use herder_protocol::{
        AreaLink, LedgerCriterion, LedgerCriterionState, LedgerEntrySpec, LedgerKind, LedgerRef,
        LedgerSession, LedgerWriteBack, PromptId, QuestionId, TaskRef, TaskSection,
    };

    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    fn entry(id: &str, goal: &str, status: LedgerStatus) -> LedgerEntry {
        LedgerEntry {
            entry_id: LedgerEntryId::new(id),
            spec: LedgerEntrySpec {
                goal: goal.into(),
                sessions: Vec::new(),
                status,
                decisions: Vec::new(),
                prs: Vec::new(),
                open_questions: Vec::new(),
                from: Vec::new(),
                refs: Vec::new(),
                evidence: Vec::new(),
                blocked_on: None,
                kind: LedgerKind::Work,
                answer: None,
                criteria: Vec::new(),
                area: None,
                tasks: true,
                checks: true,
            },
            created_at: at("2026-12-28T08:00:00Z"),
            updated_at: at("2026-12-28T09:00:00Z"),
            stalled: false,
            write_backs: Vec::new(),
            answered_at: None,
            seen_at: None,
            checked_by: None,
            check_failures: 0,
        }
    }

    fn area(id: &str, name: &str) -> ProjectArea {
        ProjectArea {
            area_id: AreaId::new(id),
            name: name.into(),
            default: false,
            archived: false,
            links: Vec::new(),
        }
    }

    fn item(task_id: &str, title: &str, state: TaskState) -> TrackerTask {
        TrackerTask {
            task: TaskRef {
                tracker: Tracker::Basecamp,
                task_id: task_id.into(),
                url: format!("https://3.basecamp.com/1/todos/{task_id}"),
            },
            title: title.into(),
            tracker_project: "1".into(),
            tracker_project_name: "Web".into(),
            section: TaskSection::AssignedToMe,
            project_id: Some(ProjectId::new("github.com/acme/web")),
            state,
            host_id: None,
            session_id: None,
            pr_url: None,
            message: None,
            entry_id: None,
            area_id: Some(AreaId::new("support")),
        }
    }

    struct World {
        entries: Vec<LedgerEntry>,
        items: Vec<TrackerTask>,
        areas: BTreeMap<ProjectId, Vec<ProjectArea>>,
        projects: Vec<(ProjectId, String)>,
        sessions: BTreeMap<SessionId, SessionSeen>,
        machines: BTreeMap<HostId, String>,
        asks: Vec<HubAsk>,
        unlinked: bool,
    }

    impl World {
        fn new() -> Self {
            let web = ProjectId::new("github.com/acme/web");
            let api = ProjectId::new("github.com/acme/api");
            let mut areas = BTreeMap::new();
            areas.insert(
                web.clone(),
                vec![area("support", "Support"), area("bugs", "Bugs")],
            );
            let mut sessions = BTreeMap::new();
            sessions.insert(
                SessionId::new("s-api"),
                SessionSeen {
                    project: Some((api.clone(), "api".into())),
                    status: SessionStatus::Running,
                    machine: "devbox".into(),
                    title: "Rate limits".into(),
                    via: HostId::new("devbox"),
                },
            );
            Self {
                entries: Vec::new(),
                items: Vec::new(),
                areas,
                projects: vec![(api, "api".into()), (web, "web".into())],
                sessions,
                machines: BTreeMap::new(),
                asks: Vec::new(),
                unlinked: false,
            }
        }

        fn cards(&self) -> Vec<Card> {
            cards(&Sources {
                entries: &self.entries,
                items: &self.items,
                areas: &self.areas,
                projects: &self.projects,
                sessions: &self.sessions,
                machines: &self.machines,
                today: at("2026-12-28T00:00:00Z"),
                asks: &self.asks,
                unlinked: self.unlinked,
            })
        }
    }

    fn titles(cards: &[Card]) -> Vec<&str> {
        cards.iter().map(|card| card.title.as_str()).collect()
    }

    #[test]
    fn each_pending_ask_is_a_needs_you_card_above_the_ledgers() {
        use crate::asks::tests::{approval, question};
        let mut world = World::new();
        let mut failed = entry("1", "Fix the header", LedgerStatus::Active);
        failed.check_failures = 2;
        failed.spec.criteria = vec![LedgerCriterion {
            text: "Padding".into(),
            state: LedgerCriterionState::Failed,
            evidence: None,
        }];
        world.entries = vec![failed, entry("2", "Write the docs", LedgerStatus::Active)];
        let hub = HostId::new("hub");
        // An ask of task 2, and one of a session no task names.
        let mut of_task = question(
            "s2",
            "Which tone?\nMore",
            &["Plain", "Warm"],
            "2026-12-28T09:30:00Z",
        );
        of_task.entry_id = Some(LedgerEntryId::new("2"));
        let mut loose = approval("s-api", "Run `cargo test`", "2026-12-28T09:00:00Z");
        loose.title = None;
        loose.project_id = ProjectId::new("github.com/acme/api");
        world.asks = vec![
            HubAsk {
                hub: hub.clone(),
                ask: loose.clone(),
            },
            HubAsk { hub, ask: of_task },
        ];
        let cards = world.cards();
        let needs = &columns(&cards)[Column::NeedsYou.index()];
        // The asks first, oldest first, then the ledger's own.
        assert_eq!(
            titles(needs),
            ["Rate limits", "Write the docs", "Fix the header"]
        );
        let session_card = &needs[0];
        assert_eq!(session_card.key, CardKey::Ask(world.asks[0].id().attr()));
        assert_eq!(session_card.place(), "api");
        assert_eq!(
            session_card.pending.as_ref().map(HubAsk::line).as_deref(),
            Some("Run `cargo test`")
        );
        // The task's own card shows its ask, and stays its stage underneath.
        assert_eq!(needs[1].key, CardKey::Entry(LedgerEntryId::new("2")));
        assert_eq!(needs[1].stage, Column::Working);
        assert_eq!(
            needs[1].pending.as_ref().map(HubAsk::line).as_deref(),
            Some("Which tone?")
        );
        // Searching finds an ask by what it says.
        let found = shown(
            &cards,
            &Filter {
                search: "cargo".into(),
                ..Filter::default()
            },
        );
        assert_eq!(titles(&found), ["Rate limits"]);
    }

    #[test]
    fn each_task_sits_in_its_stage_column_and_needs_you_over_it() {
        let mut world = World::new();
        world.entries = vec![
            entry("1", "Open one", LedgerStatus::Open),
            entry("2", "Active one", LedgerStatus::Active),
            entry("3", "Blocked one", LedgerStatus::Blocked),
            entry("4", "Checking one", LedgerStatus::Checking),
            entry("5", "Done today", LedgerStatus::Done),
            entry("6", "Dropped one", LedgerStatus::Dropped),
        ];
        let mut asked = entry("7", "Asks something", LedgerStatus::Blocked);
        asked.spec.blocked_on = Some(Box::new(LedgerWait::Question {
            session_id: SessionId::new("agent"),
            question_id: QuestionId::new("question-1"),
        }));
        asked.spec.open_questions = vec!["Direct offer first, or the quiz?".into()];
        world.entries.push(asked);
        let mut old = entry("8", "Done last week", LedgerStatus::Done);
        old.updated_at = at("2026-12-20T09:00:00Z");
        world.entries.push(old);

        let cards = world.cards();
        let columns = columns(&cards);
        assert_eq!(titles(&columns[0]), ["Asks something"]);
        assert_eq!(titles(&columns[1]), ["Open one"]);
        assert_eq!(titles(&columns[2]), ["Active one", "Blocked one"]);
        assert_eq!(titles(&columns[3]), ["Checking one"]);
        assert_eq!(titles(&columns[4]), ["Done today", "Done last week"]);
        // The asking card keeps its stage for its page's stepper.
        assert_eq!(columns[0][0].stage, Column::Working);
        let today: Vec<&Card> = columns[4].iter().filter(|c| on_board(c, false)).collect();
        assert_eq!(today.len(), 1);
        assert!(columns[4].iter().all(|c| on_board(c, true)));
    }

    #[test]
    fn a_needs_you_card_says_why_with_one_button() {
        let question = ask(&NeedsYou::Question {
            question: Some("Direct offer first, or the quiz?".into()),
        });
        assert_eq!(question.text, "Asks: Direct offer first, or the quiz?");
        assert_eq!(question.action, Action::Answer);
        let failed = ask(&NeedsYou::ChecksFailed {
            failures: 2,
            criterion: Some("Card padding is 16 pt".into()),
            evidence: None,
        });
        assert_eq!(failed.text, "Checks failed twice · Card padding is 16 pt");
        assert_eq!(failed.glyph, Glyph::Failed);
        assert_eq!(failed.action.label(), "Review");
        let merge = ask(&NeedsYou::ReadyToMerge {
            checks: CheckCount {
                passed: 6,
                total: 6,
            },
            pr: Some("https://github.com/acme/web/pull/1573".into()),
        });
        assert_eq!(merge.text, "Checks passed 6 of 6 · ready to merge");
        assert_eq!(
            merge.action,
            Action::Merge(Some("https://github.com/acme/web/pull/1573".into()))
        );
        let person = ask(&NeedsYou::NeedsPerson {
            criterion: "The card looks right".into(),
            evidence: None,
        });
        assert_eq!(person.text, "Needs your call: The card looks right");
        assert_eq!(person.glyph, Glyph::Person);
        // Only failed checks are red.
        for other in [&question, &merge, &person, &ask(&NeedsYou::Stalled)] {
            assert_ne!(other.glyph, Glyph::Failed);
        }
    }

    #[test]
    fn a_ready_card_shows_its_pr_and_checks() {
        let mut world = World::new();
        let mut ready = entry("1", "Opt-in runs", LedgerStatus::Checking);
        ready.checked_by = Some(SessionId::new("checker"));
        ready.spec.criteria = vec![LedgerCriterion {
            text: "Runs only with opt-in".into(),
            state: LedgerCriterionState::Passed,
            evidence: None,
        }];
        ready.spec.evidence = vec![LedgerEvidence::Pr {
            url: "https://github.com/acme/web/pull/1573".into(),
        }];
        world.entries = vec![ready];
        let card = &world.cards()[0];
        assert_eq!(card.column, Column::NeedsYou);
        assert_eq!(
            card.checks,
            CheckCount {
                passed: 1,
                total: 1
            }
        );
        let pr = card.pr.as_ref().unwrap();
        assert_eq!((pr.label.as_str(), pr.state), ("#1573", PrState::Ready));
    }

    #[test]
    fn a_native_task_takes_its_project_from_its_area_else_its_session() {
        let mut world = World::new();
        let mut in_area = entry("1", "In an area", LedgerStatus::Active);
        in_area.spec.area = Some(AreaId::new("bugs"));
        let mut with_session = entry("2", "With a session", LedgerStatus::Active);
        with_session.spec.sessions = vec![LedgerSession {
            session_id: SessionId::new("s-api"),
            host_id: HostId::new("devbox"),
        }];
        let bare = entry("3", "Bare", LedgerStatus::Open);
        world.entries = vec![in_area, with_session, bare];
        let cards = world.cards();
        assert_eq!(cards[0].place(), "web · Bugs");
        assert_eq!(cards[1].place(), "api");
        assert_eq!(
            cards[1].live.as_ref().map(|live| live.text.as_str()),
            Some("Running on devbox")
        );
        assert_eq!(cards[2].place(), "No project");
    }

    #[test]
    fn a_tracker_item_waits_in_to_do_until_a_task_stands_for_it() {
        let mut world = World::new();
        world.items = vec![
            item("11", "Review assistant replies", TaskState::New),
            item("12", "Completed by a task", TaskState::New),
            item("13", "Closed there", TaskState::ClosedInTracker),
        ];
        let mut completes = entry("1", "Completes 12", LedgerStatus::Active);
        completes.spec.refs = vec![LedgerRef {
            target: LedgerRefTarget::Task(world.items[1].task.clone()),
            role: LedgerRefRole::Completes,
            title: None,
        }];
        world.entries = vec![completes];
        let cards = world.cards();
        assert_eq!(titles(&cards), ["Completes 12", "Review assistant replies"]);
        let new = &cards[1];
        assert_eq!(new.column, Column::ToDo);
        assert_eq!(new.intake.as_deref(), Some("New from Basecamp"));
        assert!(new.start);
        assert_eq!(new.place(), "web · Support");
        assert_eq!(new.key.attr(), "basecamp:11");
        // A dropped task frees the item again.
        world.entries[0].spec.status = LedgerStatus::Dropped;
        assert_eq!(world.cards().len(), 2);
    }

    #[test]
    fn assigned_basecamp_to_dos_of_unlinked_projects_show_only_when_asked() {
        let mut world = World::new();
        let unlinked = |id: &str, title: &str, state: TaskState| TrackerTask {
            project_id: None,
            area_id: None,
            ..item(id, title, state)
        };
        let mut jira = unlinked("PAY-1", "Jira, unlinked", TaskState::New);
        jira.task.tracker = Tracker::Jira;
        let mut for_the_agent = unlinked("23", "For the agent, unlinked", TaskState::New);
        for_the_agent.section = TaskSection::ForTheAgent;
        world.items = vec![
            item("11", "Linked", TaskState::New),
            unlinked("21", "Unlinked", TaskState::New),
            unlinked("22", "Unlinked, failed", TaskState::Failed),
            jira,
            for_the_agent,
        ];
        let sizes =
            |cards: &[Card]| -> Vec<usize> { columns(cards).iter().map(Vec::len).collect() };
        let cards = world.cards();
        assert_eq!(
            titles(&cards),
            ["Linked", "Jira, unlinked", "For the agent, unlinked"]
        );
        assert_eq!(sizes(&cards), [0, 3, 0, 0, 0]);
        world.unlinked = true;
        let cards = world.cards();
        assert_eq!(cards.len(), 5);
        assert_eq!(sizes(&cards), [1, 4, 0, 0, 0]);
    }

    #[test]
    fn lanes_by_area_follow_the_projects_order_and_by_project_its_name() {
        let mut world = World::new();
        let mut bug = entry("1", "A bug", LedgerStatus::Active);
        bug.spec.area = Some(AreaId::new("bugs"));
        let mut loose = entry("2", "Loose", LedgerStatus::Open);
        loose.spec.sessions = vec![LedgerSession {
            session_id: SessionId::new("s-api"),
            host_id: HostId::new("devbox"),
        }];
        let bare = entry("3", "Bare", LedgerStatus::Open);
        world.entries = vec![bug, loose, bare];
        world.items = vec![item("11", "Support item", TaskState::New)];
        let cards = world.cards();

        let web = ProjectId::new("github.com/acme/web");
        let in_web = shown(
            &cards,
            &Filter {
                project: Some(web.clone()),
                ..Filter::default()
            },
        );
        let by_area = lanes(&in_web, &LaneBy::Area, &world.areas[&web]);
        let summary: Vec<(&str, Vec<&str>)> = by_area
            .iter()
            .map(|lane| (lane.title.as_str(), titles(&lane.cards)))
            .collect();
        assert_eq!(
            summary,
            [("Support", vec!["Support item"]), ("Bugs", vec!["A bug"])]
        );

        let by_project = lanes(&cards, &LaneBy::Project, &[]);
        let summary: Vec<(&str, Vec<&str>)> = by_project
            .iter()
            .map(|lane| (lane.title.as_str(), titles(&lane.cards)))
            .collect();
        assert_eq!(
            summary,
            [
                ("api", vec!["Loose"]),
                ("web", vec!["A bug", "Support item"]),
                ("No project", vec!["Bare"]),
            ]
        );
    }

    #[test]
    fn an_area_filters_the_board_and_counts_its_cards() {
        let mut world = World::new();
        let mut bug = entry("1", "A bug", LedgerStatus::Active);
        bug.spec.area = Some(AreaId::new("bugs"));
        let mut other = entry("2", "Another bug", LedgerStatus::Checking);
        other.spec.area = Some(AreaId::new("bugs"));
        world.entries = vec![bug, other];
        world.items = vec![item("11", "Support item", TaskState::New)];
        let cards = world.cards();
        let web = ProjectId::new("github.com/acme/web");
        let counts: Vec<(String, usize)> = area_counts(&cards, &world.areas[&web])
            .into_iter()
            .map(|(area, n)| (area.name, n))
            .collect();
        assert_eq!(counts, [("Support".into(), 1), ("Bugs".into(), 2)]);
        let bugs = shown(
            &cards,
            &Filter {
                project: Some(web),
                area: Some(AreaId::new("bugs")),
                search: String::new(),
            },
        );
        assert_eq!(titles(&bugs), ["A bug", "Another bug"]);
        let searched = shown(
            &cards,
            &Filter {
                search: "SUPPORT item".into(),
                ..Filter::default()
            },
        );
        assert_eq!(titles(&searched), ["Support item"]);
    }

    #[test]
    fn a_checking_card_tells_of_its_checker_and_a_blocked_one_of_its_wait() {
        let mut world = World::new();
        let mut checking = entry("1", "Checked", LedgerStatus::Checking);
        checking.checked_by = Some(SessionId::new("checker"));
        checking.spec.criteria = vec![
            LedgerCriterion {
                text: "a".into(),
                state: LedgerCriterionState::Passed,
                evidence: None,
            },
            LedgerCriterion {
                text: "b".into(),
                state: LedgerCriterionState::Pending,
                evidence: None,
            },
        ];
        let mut waiting = entry("2", "Waits", LedgerStatus::Blocked);
        waiting.spec.blocked_on = Some(Box::new(LedgerWait::Pr {
            url: "https://github.com/acme/web/pull/7".into(),
        }));
        world.entries = vec![checking, waiting];
        let cards = world.cards();
        let live: Vec<&str> = cards
            .iter()
            .map(|card| card.live.as_ref().unwrap().text.as_str())
            .collect();
        assert_eq!(live, ["Checker: 1 of 2 passed", "Waiting on PR #7"]);
        assert!(cards[0].live.as_ref().unwrap().checker);
    }

    #[test]
    fn a_tasks_timeline_is_what_its_record_holds() {
        let mut done = entry("1", "Fix the card", LedgerStatus::Done);
        done.spec.from = vec![PromptId::new("p1")];
        done.answered_at = Some(at("2026-12-28T08:30:00Z"));
        done.write_backs = vec![LedgerWriteBack {
            task: TaskRef {
                tracker: Tracker::Jira,
                task_id: "WEB-88".into(),
                url: "https://acme.atlassian.net/browse/WEB-88".into(),
            },
            state: LedgerWriteBackState::Made {
                at: at("2026-12-28T08:45:00Z"),
            },
        }];
        let said: Vec<String> = timeline(&done).into_iter().map(|(_, what)| what).collect();
        assert_eq!(
            said,
            [
                "Task made from your message",
                "Answered",
                "Completed in Jira",
                "Last change · Done",
            ]
        );

        let mut fresh = entry("2", "New", LedgerStatus::Active);
        fresh.updated_at = fresh.created_at;
        let said: Vec<String> = timeline(&fresh).into_iter().map(|(_, what)| what).collect();
        assert_eq!(said, ["Task made"]);
    }

    #[test]
    fn the_browser_tests_fixture_is_a_board() {
        let fixture =
            include_str!("../tests/tasks_board.json").replace("NOW", "2026-12-28T10:00:00Z");
        let answers: Vec<serde_json::Value> = serde_json::from_str(&fixture).unwrap();
        let mut world = World::new();
        world.areas.clear();
        for answer in answers {
            match serde_json::from_value(answer["result"].clone()).unwrap() {
                herder_protocol::CommandResult::Ledger { entries } => world.entries = entries,
                herder_protocol::CommandResult::Tasks { tasks } => world.items = tasks,
                herder_protocol::CommandResult::ProjectAreas { project_id, areas } => {
                    world.areas.insert(project_id, areas);
                }
                other => panic!("{other:?}"),
            }
        }
        let cards = world.cards();
        let on: Vec<Card> = cards
            .iter()
            .filter(|c| on_board(c, false))
            .cloned()
            .collect();
        let sizes: Vec<usize> = columns(&on).iter().map(Vec::len).collect();
        assert_eq!(sizes, [3, 6, 3, 2, 4]);
    }

    #[test]
    fn the_toolbar_counts_and_an_areas_links_read_as_words() {
        let mut world = World::new();
        world.entries = vec![
            entry("1", "a", LedgerStatus::Active),
            entry("2", "b", LedgerStatus::Done),
        ];
        let words: Vec<String> = counts(&world.cards()).into_iter().map(|(_, w)| w).collect();
        assert_eq!(words, ["1 working", "0 checking", "1 done today"]);
        assert_eq!(
            link_words(&AreaLink::JiraLabel { name: "ui".into() }),
            ("Jira label", "ui".to_owned())
        );
        assert_eq!(
            stepper(Column::Checking)
                .into_iter()
                .map(|(_, step)| step)
                .collect::<Vec<_>>(),
            [Step::Past, Step::Past, Step::Now, Step::Ahead]
        );
    }
}
