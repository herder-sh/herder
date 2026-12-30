//! What the Tasks board shows (`docs/specs/agent-todos.md`, Decided in P43.5), worked out apart
//! from its widgets: one card per native task and per tracker item no task took up, the column
//! each sits in, the lanes they fall into and the words each card says. The stage, the checks
//! and whether a task needs its person come from `herder_client_core`'s `task_stage`,
//! `check_count` and `needs_you`; only the wording is this app's.

use crate::asks::{AskId, HubAsk};
use herder_client_core::{
    CheckCount, Machine, NeedsYou, TaskStage, check_count, needs_you, task_stage,
};
use herder_protocol::{
    AreaId, CiStatus, HostId, LedgerEntry, LedgerEntryId, LedgerEvidence, LedgerRefTarget, PrState,
    ProjectArea, ProjectId, PullRequest, SessionId, SessionStatus, TaskSection, TaskState,
    Timestamp, Tracker, TrackerTask,
};

/// A native task as a hub listed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubEntry {
    pub hub: HostId,
    pub entry: LedgerEntry,
}

/// A tracker item as a hub listed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubTask {
    pub hub: HostId,
    pub task: TrackerTask,
}

/// A project's areas as a hub listed them, archived ones included, in their order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubAreas {
    pub hub: HostId,
    pub project: ProjectId,
    pub areas: Vec<ProjectArea>,
}

/// What the window knows of a session beyond the machines' list: what it does now, and its PRs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionFacts {
    pub activity: String,
    pub prs: Vec<PullRequest>,
}

/// A column of the board, left to right.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Column {
    NeedsYou,
    ToDo,
    Working,
    Checking,
    Done,
}

pub const COLUMNS: [Column; 5] = [
    Column::NeedsYou,
    Column::ToDo,
    Column::Working,
    Column::Checking,
    Column::Done,
];

impl Column {
    pub fn title(self) -> &'static str {
        match self {
            Column::NeedsYou => "Needs you",
            Column::ToDo => "To do",
            Column::Working => "Working",
            Column::Checking => "Checking",
            Column::Done => "Done today",
        }
    }

    /// Its place in [`COLUMNS`].
    pub fn index(self) -> usize {
        COLUMNS.iter().position(|c| *c == self).unwrap_or(0)
    }

    fn of(stage: TaskStage) -> Self {
        match stage {
            TaskStage::ToDo => Column::ToDo,
            TaskStage::Working => Column::Working,
            TaskStage::Checking => Column::Checking,
            TaskStage::Done => Column::Done,
        }
    }
}

/// A stage's dot: the `ds-dot` class that colours it.
pub fn stage_dot(stage: TaskStage) -> &'static str {
    match stage {
        TaskStage::ToDo => "neutral",
        TaskStage::Working => "info",
        TaskStage::Checking => "checking",
        TaskStage::Done => "success",
    }
}

/// A stage's word, as the stepper and the counts say it.
pub fn stage_word(stage: TaskStage) -> &'static str {
    match stage {
        TaskStage::ToDo => "To do",
        TaskStage::Working => "Working",
        TaskStage::Checking => "Checking",
        TaskStage::Done => "Done",
    }
}

/// The stages in their order, for the stepper.
pub const STAGES: [TaskStage; 4] = [
    TaskStage::ToDo,
    TaskStage::Working,
    TaskStage::Checking,
    TaskStage::Done,
];

/// Which card: a native task, or a tracker item no task took up.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum CardKey {
    Entry {
        hub: HostId,
        entry_id: LedgerEntryId,
    },
    Item {
        hub: HostId,
        tracker: Tracker,
        task_id: String,
    },
    /// A pending ask of a session no task on the board holds.
    Ask(AskId),
}

/// The one button a Needs-you card has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Reply to the agent's question.
    Answer,
    /// Open the task's page.
    Review,
    /// Open the task's page and its PR.
    Merge,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Action::Answer => "Answer",
            Action::Review => "Review",
            Action::Merge => "Merge",
        }
    }
}

/// What a Needs-you card asks, in one line, with its glyph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub text: String,
    pub icon: &'static str,
    /// Red: only for failed checks.
    pub failure: bool,
    pub action: Action,
}

/// "twice", "3 times".
fn times(n: u32) -> String {
    match n {
        1 => "once".to_owned(),
        2 => "twice".to_owned(),
        n => format!("{n} times"),
    }
}

/// The line a Needs-you card says under its title, its glyph and its button.
pub fn ask(needs: &NeedsYou) -> Ask {
    match needs {
        NeedsYou::Question { question } => Ask {
            text: match question.as_deref().map(str::trim) {
                Some(question) if !question.is_empty() => format!("Asks: {question}"),
                _ => "Asks you a question".to_owned(),
            },
            icon: "chat-message-new-symbolic",
            failure: false,
            action: Action::Answer,
        },
        NeedsYou::NeedsPerson { criterion, .. } => Ask {
            text: format!("Needs your call: {criterion}"),
            icon: "avatar-default-symbolic",
            failure: false,
            action: Action::Review,
        },
        NeedsYou::ChecksFailed {
            failures,
            criterion,
            evidence,
        } => {
            let mut text = format!("Checks failed {}", times(*failures));
            if let Some(why) = evidence.as_deref().or(criterion.as_deref()) {
                text.push_str(" · ");
                text.push_str(why);
            }
            Ask {
                text,
                icon: "window-close-symbolic",
                failure: true,
                action: Action::Review,
            }
        }
        NeedsYou::ReadyToMerge { checks, .. } => Ask {
            text: format!(
                "Checks passed {} of {} · ready to merge",
                checks.passed, checks.total
            ),
            icon: "herder-merge-symbolic",
            failure: false,
            action: Action::Merge,
        },
        NeedsYou::Stalled => Ask {
            text: "Stalled: the agent stopped coming back to it".to_owned(),
            icon: "media-playback-pause-symbolic",
            failure: false,
            action: Action::Review,
        },
    }
}

/// Where a card belongs: its project and area, by id and name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub project: Option<ProjectId>,
    pub area: Option<AreaId>,
    pub area_name: Option<String>,
}

/// A PR's mark on a card: "#3410", and a dot and word for its state when it is known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrMark {
    pub url: String,
    pub number: Option<u64>,
    /// The `ds-dot` class and the word: ("success", "merged").
    pub state: Option<(&'static str, &'static str)>,
}

impl PrMark {
    pub fn label(&self) -> String {
        self.number
            .map_or_else(|| "PR".to_owned(), |number| format!("#{number}"))
    }
}

/// A PR's state as its mark says it.
pub fn pr_state(pr: &PullRequest) -> (&'static str, &'static str) {
    match (pr.state, pr.ci) {
        (PrState::Merged, _) => ("success", "merged"),
        (PrState::Closed, _) => ("neutral", "closed"),
        (_, CiStatus::Pending) => ("info", "CI"),
        (_, CiStatus::Passing) => ("success", "CI"),
        (_, CiStatus::Failing) => ("danger", "CI"),
        (PrState::Draft, _) => ("neutral", "draft"),
        _ => ("neutral", "open"),
    }
}

/// What a card shows of a session at work: its activity, and whether it is the checker's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Live {
    pub text: String,
    pub checker: bool,
}

/// One card of the board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub key: CardKey,
    pub title: String,
    pub column: Column,
    /// Its stage, under the Needs-you overlay; none for a tracker item.
    pub stage: Option<TaskStage>,
    pub place: Place,
    pub ask: Option<Ask>,
    pub live: Option<Live>,
    pub checks: CheckCount,
    pub pr: Option<PrMark>,
    pub tracker: Option<Tracker>,
    /// "New from Basecamp", on a tracker item not started yet.
    pub intake: Option<String>,
    /// Whether it has Start.
    pub start: bool,
    /// "From your message", on a task the person asked for that names no tracker item.
    pub from_message: bool,
    /// When it last changed; a done one counts as today's from it.
    pub changed: Timestamp,
    /// Why a tracker item's run failed.
    pub failed: Option<String>,
    /// The hub's pending ask the card shows and answers in place, over its `ask`.
    pub pending: Option<HubAsk>,
}

/// What the board shows: every card, and the areas and projects to file them under.
pub struct Sources<'a> {
    pub entries: &'a [HubEntry],
    pub items: &'a [HubTask],
    pub areas: &'a [HubAreas],
    pub machines: &'a [Machine],
    pub facts: &'a dyn Fn(&HostId, &SessionId) -> Option<SessionFacts>,
    /// The person's pending asks, oldest first ([`crate::asks::all`]).
    pub asks: &'a [HubAsk],
    /// Show the Basecamp to-dos assigned to the person from Basecamp projects that feed no
    /// herder project: this device's choice, off at first.
    pub unlinked: bool,
}

/// A Basecamp to-do assigned to the person from a Basecamp project that feeds no herder
/// project: the board hides it unless the person shows them (Decided in P43.9).
pub fn unlinked_basecamp(task: &TrackerTask) -> bool {
    task.task.tracker == Tracker::Basecamp
        && task.section == TaskSection::AssignedToMe
        && task.project_id.is_none()
}

/// The area `id` and the project it belongs to, from any hub's list.
pub fn find_area<'a>(
    areas: &'a [HubAreas],
    id: &AreaId,
) -> Option<(&'a ProjectId, &'a ProjectArea)> {
    areas.iter().find_map(|list| {
        list.areas
            .iter()
            .find(|area| &area.area_id == id)
            .map(|area| (&list.project, area))
    })
}

/// A session's head and whether it runs, as the machines list it.
fn head<'a>(
    machines: &'a [Machine],
    host: &HostId,
    session: &SessionId,
) -> Option<&'a herder_protocol::SessionHead> {
    machines.iter().find_map(|machine| {
        machine.sessions.iter().find(|head| {
            &head.session_id == session && head.host_id.as_ref().unwrap_or(&machine.host_id) == host
        })
    })
}

/// A session is at work while it runs.
fn running(machines: &[Machine], host: &HostId, session: &SessionId) -> bool {
    head(machines, host, session).is_some_and(|head| head.status == SessionStatus::Running)
}

/// The project a native task belongs to: its area's, else its main session's.
fn entry_place(entry: &LedgerEntry, sources: &Sources) -> Place {
    if let Some(area) = &entry.spec.area
        && let Some((project, found)) = find_area(sources.areas, area)
    {
        return Place {
            project: Some(project.clone()),
            area: Some(area.clone()),
            area_name: Some(found.name.clone()),
        };
    }
    let project = entry.spec.sessions.first().and_then(|main| {
        head(sources.machines, &main.host_id, &main.session_id)
            .and_then(|head| head.project_id.clone())
    });
    Place {
        project,
        area: None,
        area_name: None,
    }
}

/// The PR a native task names: its evidence, else the latest it lists.
fn entry_pr(entry: &LedgerEntry) -> Option<String> {
    entry
        .spec
        .evidence
        .iter()
        .find_map(|evidence| match evidence {
            LedgerEvidence::Pr { url } => Some(url.clone()),
            _ => None,
        })
        .or_else(|| entry.spec.prs.last().cloned())
}

/// `url`'s mark, with its state from the sessions' PRs.
fn pr_mark(url: &str, prs: &[PullRequest]) -> PrMark {
    let number = crate::prs::parse_number(url);
    let found = prs
        .iter()
        .find(|pr| pr.url == url || Some(pr.number) == number && url.contains(&pr.url));
    PrMark {
        url: url.to_owned(),
        number,
        state: found.map(pr_state),
    }
}

fn entry_card(entry: &HubEntry, sources: &Sources) -> Option<Card> {
    let e = &entry.entry;
    let stage = task_stage(e)?;
    let needs = needs_you(e);
    let column = if needs.is_some() {
        Column::NeedsYou
    } else {
        Column::of(stage)
    };
    let facts: Vec<SessionFacts> = e
        .spec
        .sessions
        .iter()
        .filter_map(|s| (sources.facts)(&s.host_id, &s.session_id))
        .collect();
    let prs: Vec<PullRequest> = facts.iter().flat_map(|f| f.prs.clone()).collect();
    // The checker at work, else one of its own sessions.
    let checker = e.checked_by.as_ref().and_then(|checker| {
        sources.machines.iter().find_map(|machine| {
            machine
                .sessions
                .iter()
                .find(|head| &head.session_id == checker && head.status == SessionStatus::Running)
                .map(|head| {
                    let host = head
                        .host_id
                        .clone()
                        .unwrap_or_else(|| machine.host_id.clone());
                    (host, checker.clone())
                })
        })
    });
    let live = if matches!(stage, TaskStage::Working | TaskStage::Checking) {
        let worker = e
            .spec
            .sessions
            .iter()
            .find(|s| running(sources.machines, &s.host_id, &s.session_id))
            .map(|s| (s.host_id.clone(), s.session_id.clone()));
        let (session, checker) = match (stage, checker, worker) {
            (TaskStage::Checking, Some(checker), _) => (Some(checker), true),
            (_, _, Some(worker)) => (Some(worker), false),
            _ => (None, false),
        };
        session.map(|(host, session)| {
            let activity = (sources.facts)(&host, &session)
                .map(|facts| facts.activity)
                .filter(|activity| !activity.trim().is_empty());
            Live {
                text: activity.unwrap_or_else(|| {
                    if checker {
                        "Checker at work".to_owned()
                    } else {
                        "Working".to_owned()
                    }
                }),
                checker,
            }
        })
    } else {
        None
    };
    let tracker = e.spec.refs.iter().find_map(|r| match &r.target {
        LedgerRefTarget::Task(task) => Some(task.tracker),
        LedgerRefTarget::Url(_) => None,
    });
    Some(Card {
        key: CardKey::Entry {
            hub: entry.hub.clone(),
            entry_id: e.entry_id.clone(),
        },
        title: e.spec.goal.clone(),
        column,
        stage: Some(stage),
        place: entry_place(e, sources),
        ask: needs.as_ref().map(ask),
        live,
        checks: check_count(e),
        pr: entry_pr(e).map(|url| pr_mark(&url, &prs)),
        tracker,
        intake: None,
        start: false,
        from_message: tracker.is_none() && !e.spec.from.is_empty(),
        changed: e.updated_at,
        failed: None,
        pending: None,
    })
}

/// "New from Basecamp", "New from Jira · WEB-12".
pub fn intake(tracker: Tracker, task_id: &str) -> String {
    match tracker {
        Tracker::Basecamp => "New from Basecamp".to_owned(),
        Tracker::Jira => format!("New from Jira · {task_id}"),
    }
}

fn item_card(item: &HubTask, sources: &Sources) -> Option<Card> {
    let t = &item.task;
    let column = match t.state {
        TaskState::New | TaskState::Failed => Column::ToDo,
        TaskState::Queued | TaskState::Running | TaskState::PrOpen => Column::Working,
        TaskState::ClosedInTracker => return None,
    };
    let area_name = t
        .area_id
        .as_ref()
        .and_then(|area| find_area(sources.areas, area))
        .map(|(_, area)| area.name.clone());
    let facts = match (&t.host_id, &t.session_id) {
        (Some(host), Some(session)) => (sources.facts)(host, session),
        _ => None,
    };
    let live = match (t.state, &t.host_id, &t.session_id) {
        (TaskState::Running, Some(host), Some(session)) => Some(Live {
            text: facts
                .as_ref()
                .map(|f| f.activity.clone())
                .filter(|a| !a.trim().is_empty())
                .unwrap_or_else(|| {
                    if running(sources.machines, host, session) {
                        "Working".to_owned()
                    } else {
                        "Running".to_owned()
                    }
                }),
            checker: false,
        }),
        (TaskState::Queued, _, _) => Some(Live {
            text: "Waiting to start".to_owned(),
            checker: false,
        }),
        _ => None,
    };
    let prs = facts.map(|f| f.prs).unwrap_or_default();
    Some(Card {
        key: CardKey::Item {
            hub: item.hub.clone(),
            tracker: t.task.tracker,
            task_id: t.task.task_id.clone(),
        },
        title: t.title.clone(),
        column,
        stage: None,
        place: Place {
            project: t.project_id.clone(),
            area: t.area_id.clone(),
            area_name,
        },
        ask: None,
        live,
        checks: CheckCount::default(),
        pr: t.pr_url.as_deref().map(|url| pr_mark(url, &prs)),
        tracker: Some(t.task.tracker),
        intake: (t.state == TaskState::New).then(|| intake(t.task.tracker, &t.task.task_id)),
        start: matches!(t.state, TaskState::New | TaskState::Failed),
        from_message: false,
        changed: Timestamp::UNIX_EPOCH,
        failed: (t.state == TaskState::Failed).then(|| {
            t.message
                .clone()
                .unwrap_or_else(|| "Its run failed".to_owned())
        }),
        pending: None,
    })
}

/// Whether a not-dropped task completes `task`: then the item shows only as that task.
fn taken_up(entries: &[HubEntry], item: &TrackerTask) -> bool {
    item.entry_id.as_ref().is_some_and(|id| {
        entries
            .iter()
            .any(|e| &e.entry.entry_id == id && task_stage(&e.entry).is_some())
    }) || entries.iter().any(|e| {
        task_stage(&e.entry).is_some()
            && e.entry.spec.refs.iter().any(|r| {
                r.role == herder_protocol::LedgerRefRole::Completes
                    && matches!(&r.target, LedgerRefTarget::Task(t)
                        if t.tracker == item.task.tracker && t.task_id == item.task.task_id)
            })
    })
}

/// The card of an ask whose session no task on the board holds: titled by the session, in its
/// project.
fn ask_card(ask: &HubAsk) -> Card {
    Card {
        key: CardKey::Ask(ask.id()),
        title: ask.title(),
        column: Column::NeedsYou,
        stage: None,
        place: Place {
            project: Some(ask.ask.project_id.clone()),
            area: None,
            area_name: None,
        },
        ask: None,
        live: None,
        checks: CheckCount::default(),
        pr: None,
        tracker: None,
        intake: None,
        start: false,
        from_message: false,
        changed: ask.ask.asked_at,
        failed: None,
        pending: Some(ask.clone()),
    }
}

/// Every card: one per pending ask first, oldest first, then the native tasks not dropped,
/// newest change first, then the tracker items no task took up, in their hubs' order. An ask
/// of a task on the board is that task's card, in Needs you, saying the ask over why else it
/// needs its person; a task asking more than once shows its oldest, and the rest have cards
/// of their own.
pub fn cards(sources: &Sources) -> Vec<Card> {
    let mut entries: Vec<Card> = sources
        .entries
        .iter()
        .filter_map(|e| entry_card(e, sources))
        .collect();
    entries.sort_by_key(|card| std::cmp::Reverse(card.changed));
    let mut asking: Vec<Card> = Vec::new();
    for ask in sources.asks {
        let task = ask.ask.entry_id.as_ref().and_then(|entry_id| {
            entries.iter().position(|card| {
                card.pending.is_none()
                    && card.key
                        == CardKey::Entry {
                            hub: ask.hub.clone(),
                            entry_id: entry_id.clone(),
                        }
            })
        });
        match task {
            Some(at) => {
                let mut card = entries.remove(at);
                card.column = Column::NeedsYou;
                card.ask = None;
                // It waits on the person, not at work.
                card.live = None;
                card.pending = Some(ask.clone());
                asking.push(card);
            }
            None => asking.push(ask_card(ask)),
        }
    }
    let items = sources
        .items
        .iter()
        .filter(|item| sources.unlinked || !unlinked_basecamp(&item.task))
        .filter(|item| !taken_up(sources.entries, &item.task))
        .filter_map(|item| item_card(item, sources));
    asking.into_iter().chain(entries).chain(items).collect()
}

/// How the person looks at the board.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    /// One project, or all.
    pub project: Option<ProjectId>,
    /// One area of that project, or all.
    pub area: Option<AreaId>,
    pub lanes: bool,
    pub query: String,
    /// Every done task, not only today's.
    pub all_done: bool,
}

/// What a lane is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaneOf {
    /// No lanes: one band of columns.
    All,
    Area(Option<AreaId>),
    Project(Option<ProjectId>),
}

/// A lane of the board: its title, how many cards, and the cards of each column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lane {
    pub of: LaneOf,
    pub title: String,
    pub count: usize,
    pub cells: [Vec<Card>; 5],
}

/// The board as drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Board {
    /// Each column's count, over every lane.
    pub counts: [usize; 5],
    pub lanes: Vec<Lane>,
    /// Done before today, folded under "Show N more".
    pub more_done: usize,
}

/// Whether `card` is on the board at all: done ones only from today, unless all are asked for.
fn shown(card: &Card, today: Timestamp, all_done: bool) -> bool {
    card.column != Column::Done || all_done || card.changed >= today
}

/// Whether `card` matches the typed search: its title, project, area or ask.
pub fn matches(card: &Card, query: &str, project_name: &str) -> bool {
    let query = query.trim().to_lowercase();
    let pending = card
        .pending
        .as_ref()
        .map(|p| crate::asks::line(&p.ask))
        .unwrap_or_default();
    query.is_empty()
        || [
            card.title.as_str(),
            project_name,
            card.place.area_name.as_deref().unwrap_or_default(),
            card.ask
                .as_ref()
                .map(|a| a.text.as_str())
                .unwrap_or_default(),
            pending.as_str(),
        ]
        .iter()
        .any(|text| text.to_lowercase().contains(&query))
}

/// The cards of `project` (all when none) and `area` (all when none), before search.
pub fn in_view<'a>(cards: &'a [Card], view: &View) -> impl Iterator<Item = &'a Card> {
    cards.iter().filter(move |card| {
        view.project
            .as_ref()
            .is_none_or(|p| card.place.project.as_ref() == Some(p))
            && view
                .area
                .as_ref()
                .is_none_or(|a| card.place.area.as_ref() == Some(a))
    })
}

/// A project's areas that are not archived, in order, from the first hub that lists any.
pub fn project_areas<'a>(areas: &'a [HubAreas], project: &ProjectId) -> Vec<&'a ProjectArea> {
    areas
        .iter()
        .filter(|list| &list.project == project)
        .find(|list| !list.areas.is_empty())
        .map(|list| list.areas.iter().filter(|a| !a.archived).collect())
        .unwrap_or_default()
}

/// The board for `view`: lanes by area with one project, by project with all, or none.
pub fn board(
    cards: &[Card],
    view: &View,
    areas: &[HubAreas],
    projects: &[(ProjectId, String)],
    today: Timestamp,
) -> Board {
    let name = |id: &Option<ProjectId>| project_name(id, projects);
    let found: Vec<&Card> = in_view(cards, view)
        .filter(|card| matches(card, &view.query, &name(&card.place.project)))
        .collect();
    let more_done = if view.all_done {
        0
    } else {
        found
            .iter()
            .filter(|c| c.column == Column::Done && c.changed < today)
            .count()
    };
    let found: Vec<&Card> = found
        .into_iter()
        .filter(|c| shown(c, today, view.all_done))
        .collect();
    let mut counts = [0; 5];
    for card in &found {
        counts[card.column.index()] += 1;
    }
    let mut lanes: Vec<Lane> = Vec::new();
    let mut lane = |of: LaneOf, title: String, cards: Vec<&Card>, keep_empty: bool| {
        if cards.is_empty() && !keep_empty {
            return;
        }
        let mut cells: [Vec<Card>; 5] = Default::default();
        for card in &cards {
            cells[card.column.index()].push((*card).clone());
        }
        lanes.push(Lane {
            of,
            title,
            count: cards.len(),
            cells,
        });
    };
    match (&view.project, view.lanes) {
        (_, false) => lane(LaneOf::All, String::new(), found, true),
        (Some(project), true) => {
            let order = project_areas(areas, project);
            for area in &order {
                if view.area.as_ref().is_some_and(|a| a != &area.area_id) {
                    continue;
                }
                let of: Vec<&Card> = found
                    .iter()
                    .copied()
                    .filter(|c| c.place.area.as_ref() == Some(&area.area_id))
                    .collect();
                lane(
                    LaneOf::Area(Some(area.area_id.clone())),
                    area.name.clone(),
                    of,
                    true,
                );
            }
            let none: Vec<&Card> = found
                .iter()
                .copied()
                .filter(|c| {
                    c.place
                        .area
                        .as_ref()
                        .is_none_or(|a| !order.iter().any(|o| &o.area_id == a))
                })
                .collect();
            lane(LaneOf::Area(None), "No area".to_owned(), none, false);
        }
        (None, true) => {
            let mut ids: Vec<Option<ProjectId>> = Vec::new();
            for card in &found {
                if !ids.contains(&card.place.project) {
                    ids.push(card.place.project.clone());
                }
            }
            // By name, "No project" last.
            ids.sort_by_key(|id| (id.is_none(), name(id).to_lowercase()));
            for id in ids {
                let of: Vec<&Card> = found
                    .iter()
                    .copied()
                    .filter(|c| c.place.project == id)
                    .collect();
                lane(LaneOf::Project(id.clone()), name(&id), of, false);
            }
        }
    }
    Board {
        counts,
        lanes,
        more_done,
    }
}

/// A project's name, "No project" for none.
pub fn project_name(id: &Option<ProjectId>, projects: &[(ProjectId, String)]) -> String {
    match id {
        None => "No project".to_owned(),
        Some(id) => projects
            .iter()
            .find(|(p, _)| p == id)
            .map_or_else(|| id.to_string(), |(_, name)| name.clone()),
    }
}

/// What a card says of where it belongs: project · area, without what its lane or the view
/// already says.
pub fn where_words(
    card: &Card,
    view: &View,
    lane: &LaneOf,
    projects: &[(ProjectId, String)],
) -> String {
    let mut parts = Vec::new();
    let project_said = view.project.is_some() || matches!(lane, LaneOf::Project(_));
    if !project_said {
        parts.push(project_name(&card.place.project, projects));
    }
    let area_said = view.area.is_some() || matches!(lane, LaneOf::Area(_));
    if !area_said && let Some(area) = &card.place.area_name {
        parts.push(area.clone());
    }
    parts.join(" · ")
}

/// The counts under the title: "3 working · 2 checking · 6 done today".
pub fn counts_words(counts: &[usize; 5]) -> Vec<(&'static str, String)> {
    vec![
        (
            "info",
            format!("{} working", counts[Column::Working.index()]),
        ),
        (
            "checking",
            format!("{} checking", counts[Column::Checking.index()]),
        ),
        (
            "success",
            format!("{} done today", counts[Column::Done.index()]),
        ),
    ]
}

/// "3 of 4 passed".
pub fn passed_words(checks: CheckCount) -> String {
    format!("{} of {} passed", checks.passed, checks.total)
}

/// Each area's chip count: its cards on the board, done ones only from today.
pub fn area_counts(
    cards: &[Card],
    project: &ProjectId,
    areas: &[&ProjectArea],
    today: Timestamp,
) -> (usize, Vec<usize>) {
    let of_project: Vec<&Card> = cards
        .iter()
        .filter(|c| c.place.project.as_ref() == Some(project) && shown(c, today, false))
        .collect();
    let each = areas
        .iter()
        .map(|area| {
            of_project
                .iter()
                .filter(|c| c.place.area.as_ref() == Some(&area.area_id))
                .count()
        })
        .collect();
    (of_project.len(), each)
}

/// The cards in the order the arrow keys walk them: column by column, lane by lane.
pub fn columns_in_order(board: &Board) -> [Vec<CardKey>; 5] {
    let mut columns: [Vec<CardKey>; 5] = Default::default();
    for lane in &board.lanes {
        for (at, cell) in lane.cells.iter().enumerate() {
            columns[at].extend(cell.iter().map(|c| c.key.clone()));
        }
    }
    columns
}

/// Where an arrow key goes from `at`: up and down within its column, left and right to the
/// nearest card of the next column that has any.
pub fn step(columns: &[Vec<CardKey>; 5], at: &CardKey, key: Arrow) -> Option<CardKey> {
    let (col, row) = columns
        .iter()
        .enumerate()
        .find_map(|(c, keys)| keys.iter().position(|k| k == at).map(|r| (c, r)))?;
    match key {
        Arrow::Up => row.checked_sub(1).map(|r| columns[col][r].clone()),
        Arrow::Down => columns[col].get(row + 1).cloned(),
        Arrow::Left | Arrow::Right => {
            let mut next = col;
            loop {
                next = match key {
                    Arrow::Left => next.checked_sub(1)?,
                    _ => next + 1,
                };
                let keys = columns.get(next)?;
                if !keys.is_empty() {
                    return Some(keys[row.min(keys.len() - 1)].clone());
                }
            }
        }
    }
}

/// An arrow key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrow {
    Up,
    Down,
    Left,
    Right,
}

/// The local start of today.
pub fn today() -> Timestamp {
    let now = Timestamp::now().to_zoned_datetime(jiff::tz::TimeZone::system());
    now.start_of_day()
        .map_or_else(|_| now.timestamp(), |start| start.timestamp())
}

#[cfg(test)]
pub mod fixtures {
    //! A made-up board: two projects, trip-planner with five areas and herder with none, and a
    //! native task in every stage and every Needs-you case.

    use herder_protocol::{
        AreaId, AreaLink, HostId, LedgerCriterion, LedgerCriterionState, LedgerEntry,
        LedgerEntryId, LedgerEntrySpec, LedgerEvidence, LedgerKind, LedgerRef, LedgerRefRole,
        LedgerRefTarget, LedgerSession, LedgerStatus, LedgerWait, ProjectArea, ProjectId, PromptId,
        QuestionId, SessionId, TaskRef, TaskSection, TaskState, Timestamp, Tracker,
    };

    use super::{HubAreas, HubEntry, HubTask};

    pub const HUB: &str = "home-hub";
    /// The made-up second project, beside `jobs::fixtures::PROJECT` (herder).
    pub const TRIP: &str = "github.com/acme/trip-planner";

    /// A time `minutes` after 09:00 today, local time.
    pub fn at(minutes: i64) -> Timestamp {
        today()
            .checked_add(jiff::SignedDuration::from_mins(9 * 60 + minutes))
            .expect("a time")
    }

    /// The start of today.
    pub fn today() -> Timestamp {
        super::today()
    }

    pub fn area(id: &str, name: &str, default: bool, links: Vec<AreaLink>) -> ProjectArea {
        ProjectArea {
            area_id: AreaId::new(id),
            name: name.to_owned(),
            default,
            archived: false,
            links,
        }
    }

    /// trip-planner's areas, in their order; Bugs is the default.
    pub fn trip_areas() -> Vec<ProjectArea> {
        vec![
            area(
                "a-support",
                "Support",
                false,
                vec![AreaLink::BasecampList {
                    list_id: "list-support".to_owned(),
                }],
            ),
            area(
                "a-design",
                "Design",
                false,
                vec![AreaLink::JiraLabel {
                    name: "ui".to_owned(),
                }],
            ),
            area("a-bugs", "Bugs", true, Vec::new()),
            area(
                "a-features",
                "Features",
                false,
                vec![AreaLink::JiraComponent {
                    name: "Features".to_owned(),
                }],
            ),
            area("a-growth", "Growth", false, Vec::new()),
        ]
    }

    pub fn areas() -> Vec<HubAreas> {
        vec![HubAreas {
            hub: HostId::new(HUB),
            project: ProjectId::new(TRIP),
            areas: trip_areas(),
        }]
    }

    pub fn session(id: &str) -> LedgerSession {
        LedgerSession {
            session_id: SessionId::new(id),
            host_id: HostId::new("devbox"),
        }
    }

    fn criterion(
        text: &str,
        state: LedgerCriterionState,
        evidence: Option<&str>,
    ) -> LedgerCriterion {
        LedgerCriterion {
            text: text.to_owned(),
            state,
            evidence: evidence.map(str::to_owned),
        }
    }

    /// A native task, made up, changed `minutes` into the fixtures' today.
    pub fn entry(id: &str, goal: &str, status: LedgerStatus, minutes: i64) -> LedgerEntry {
        LedgerEntry {
            entry_id: LedgerEntryId::new(id),
            spec: LedgerEntrySpec {
                goal: goal.to_owned(),
                sessions: Vec::new(),
                status,
                decisions: Vec::new(),
                prs: Vec::new(),
                open_questions: Vec::new(),
                from: vec![PromptId::new(format!("prompt-{id}"))],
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
            created_at: at(minutes - 30),
            updated_at: at(minutes),
            stalled: false,
            write_backs: Vec::new(),
            answered_at: None,
            seen_at: None,
            checked_by: None,
            check_failures: 0,
        }
    }

    fn in_area(mut entry: LedgerEntry, area: &str) -> LedgerEntry {
        entry.spec.area = Some(AreaId::new(area));
        entry
    }

    pub fn item_ref(tracker: Tracker, id: &str) -> TaskRef {
        TaskRef {
            tracker,
            task_id: id.to_owned(),
            url: match tracker {
                Tracker::Basecamp => format!("https://3.basecamp.com/1/buckets/7/todos/{id}"),
                Tracker::Jira => format!("https://acme.atlassian.net/browse/{id}"),
            },
        }
    }

    /// The person's native tasks.
    pub fn entries() -> Vec<LedgerEntry> {
        use LedgerCriterionState::{Failed, NeedsPerson, Passed, Pending};
        // trip-planner · Bugs, checking: 3 of 4 passed, the checker at work.
        let mut spaces = in_area(
            entry(
                "t-spaces",
                "Streamed replies lose spaces in Ask",
                LedgerStatus::Checking,
                50,
            ),
            "a-bugs",
        );
        spaces.spec.sessions = vec![session("s-worker")];
        spaces.checked_by = Some(SessionId::new("s-checker"));
        spaces.spec.criteria = vec![
            criterion(
                "Words keep their spaces in streamed replies",
                Passed,
                Some("Test streaming_keeps_spaces passed"),
            ),
            criterion(
                "Line breaks in a reply are kept",
                Passed,
                Some("Screenshot of a 3-paragraph reply"),
            ),
            criterion(
                "Internal search tags never show, even for a moment",
                Pending,
                None,
            ),
            criterion(
                "Replies that don't stream look the same as before",
                Passed,
                Some("Visual diff: no change on 12 pages"),
            ),
        ];
        spaces.spec.evidence = vec![LedgerEvidence::Pr {
            url: "https://github.com/acme/trip-planner/pull/3410".to_owned(),
        }];
        spaces.spec.refs = vec![LedgerRef {
            target: LedgerRefTarget::Task(item_ref(Tracker::Basecamp, "9001")),
            role: LedgerRefRole::Completes,
            title: Some("Ask's replies run words together".to_owned()),
        }];
        // trip-planner · Design: checks failed twice.
        let mut hotel = in_area(
            entry(
                "t-hotel",
                "Hotel card spacing on phones",
                LedgerStatus::Active,
                40,
            ),
            "a-design",
        );
        hotel.check_failures = 2;
        hotel.spec.criteria = vec![
            criterion(
                "Cards keep 16 pt padding",
                Failed,
                Some("padding 12 pt, spec 16 pt"),
            ),
            criterion("Cards line up in two columns", Passed, None),
            criterion("Titles wrap at two lines", Passed, None),
        ];
        // trip-planner · Growth: a question to the person.
        let mut quiz = in_area(
            entry(
                "t-quiz",
                "Upsell quiz experiment",
                LedgerStatus::Blocked,
                35,
            ),
            "a-growth",
        );
        quiz.spec.open_questions = vec!["direct offer first, or the timing quiz?".to_owned()];
        quiz.spec.blocked_on = Some(Box::new(LedgerWait::Question {
            session_id: SessionId::new("s-agent"),
            question_id: QuestionId::new("q-quiz"),
        }));
        quiz.spec.criteria = vec![
            criterion("The quiz shows on the trip page", Passed, None),
            criterion("Half of visitors see the offer first", Pending, None),
        ];
        // trip-planner · Features: a criterion only the person can judge.
        let mut alerts = in_area(
            entry(
                "t-alerts",
                "Price alerts for watched trips",
                LedgerStatus::Checking,
                30,
            ),
            "a-features",
        );
        alerts.checked_by = Some(SessionId::new("s-checker-2"));
        alerts.spec.evidence = vec![LedgerEvidence::Other {
            text: "Alerts sent in staging".to_owned(),
        }];
        alerts.spec.criteria = vec![
            criterion("An alert goes out when a price drops", Passed, None),
            criterion(
                "The alert's wording reads well",
                NeedsPerson,
                Some("Two wordings drafted"),
            ),
        ];
        // trip-planner · Bugs: working, its session running.
        let mut pins = in_area(
            entry(
                "t-pins",
                "Map pins vanish after zooming out",
                LedgerStatus::Active,
                20,
            ),
            "a-bugs",
        );
        pins.spec.sessions = vec![session("s-pins")];
        pins.spec.criteria = vec![
            criterion("Pins stay after zooming out", Pending, None),
            criterion("Clusters show a count", Pending, None),
        ];
        // trip-planner · Design: to do.
        let filters = in_area(
            entry(
                "t-filters",
                "Search filters on small screens",
                LedgerStatus::Open,
                15,
            ),
            "a-design",
        );
        // trip-planner · Support: done today, completing a Basecamp to-do.
        let mut refund = in_area(
            entry(
                "t-refund",
                "Refund estimate names points as points",
                LedgerStatus::Done,
                45,
            ),
            "a-support",
        );
        refund.spec.criteria = vec![
            criterion("Points read as points", Passed, None),
            criterion("Cash reads as cash", Passed, None),
        ];
        refund.spec.evidence = vec![LedgerEvidence::Pr {
            url: "https://github.com/acme/trip-planner/pull/3400".to_owned(),
        }];
        // herder, by its session: ready to merge.
        let mut opt_in = entry(
            "t-opt-in",
            "Tracker runs only on a project's opt-in",
            LedgerStatus::Checking,
            55,
        );
        opt_in.spec.sessions = vec![session("s-r5")];
        opt_in.checked_by = Some(SessionId::new("s-checker-3"));
        opt_in.spec.criteria = (1..=6)
            .map(|n| criterion(&format!("Rule {n} holds"), Passed, None))
            .collect();
        opt_in.spec.evidence = vec![LedgerEvidence::Pr {
            url: "https://github.com/herder-sh/herder/pull/1573".to_owned(),
        }];
        // herder: done yesterday, folded away.
        let notes = entry(
            "t-notes",
            "Notes to the agent arrive in order",
            LedgerStatus::Done,
            -600,
        );
        // No project: working, no session listed; and a stalled one.
        let mut rename = entry(
            "t-rename",
            "Rename the staging bucket",
            LedgerStatus::Active,
            10,
        );
        rename.stalled = true;
        let dropped = entry("t-dropped", "An idea dropped", LedgerStatus::Dropped, 5);
        vec![
            spaces, hotel, quiz, alerts, pins, filters, refund, opt_in, notes, rename, dropped,
        ]
    }

    pub fn hub_entries() -> Vec<HubEntry> {
        entries()
            .into_iter()
            .map(|entry| HubEntry {
                hub: HostId::new(HUB),
                entry,
            })
            .collect()
    }

    /// A tracker item, made up.
    pub fn item(
        tracker: Tracker,
        id: &str,
        title: &str,
        project: Option<&str>,
        area: Option<&str>,
        state: TaskState,
    ) -> herder_protocol::TrackerTask {
        herder_protocol::TrackerTask {
            task: item_ref(tracker, id),
            title: title.to_owned(),
            tracker_project: "7".to_owned(),
            tracker_project_name: "Trips".to_owned(),
            section: TaskSection::ForTheAgent,
            project_id: project.map(ProjectId::new),
            state,
            host_id: None,
            session_id: None,
            pr_url: None,
            message: None,
            entry_id: None,
            area_id: area.map(AreaId::new),
        }
    }

    /// The tracker items the hub lists: two new ones, one the spaces task completes, and a
    /// to-do assigned to the person from a Basecamp project that feeds no herder project.
    pub fn items() -> Vec<herder_protocol::TrackerTask> {
        vec![
            herder_protocol::TrackerTask {
                section: TaskSection::AssignedToMe,
                tracker_project_name: "Office".to_owned(),
                ..item(
                    Tracker::Basecamp,
                    "9101",
                    "Plan the offsite",
                    None,
                    None,
                    TaskState::New,
                )
            },
            item(
                Tracker::Basecamp,
                "9002",
                "Review AI assistant replies",
                Some(TRIP),
                Some("a-support"),
                TaskState::New,
            ),
            item(
                Tracker::Jira,
                "TRIP-88",
                "Saved trips sync across devices",
                Some(TRIP),
                Some("a-features"),
                TaskState::New,
            ),
            item(
                Tracker::Basecamp,
                "9001",
                "Ask's replies run words together",
                Some(TRIP),
                Some("a-bugs"),
                TaskState::New,
            ),
        ]
    }

    pub fn hub_items() -> Vec<HubTask> {
        items()
            .into_iter()
            .map(|task| HubTask {
                hub: HostId::new(HUB),
                task,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use herder_protocol::{ProjectId, SessionHead};

    use super::fixtures::{self, TRIP};
    use super::*;

    fn machines() -> Vec<Machine> {
        let running = |id: &str, project: Option<&str>| SessionHead {
            status: SessionStatus::Running,
            ..crate::lists::tests::head(id, project)
        };
        vec![crate::lists::tests::machine(
            "devbox",
            "devbox",
            vec![
                running("s-r5", Some(crate::jobs::fixtures::PROJECT)),
                running("s-pins", Some(TRIP)),
                running("s-checker", None),
            ],
        )]
    }

    fn projects() -> Vec<(ProjectId, String)> {
        vec![
            (
                ProjectId::new(crate::jobs::fixtures::PROJECT),
                "herder".to_owned(),
            ),
            (ProjectId::new(TRIP), "trip-planner".to_owned()),
        ]
    }

    fn all_cards() -> Vec<Card> {
        cards_asking(&[])
    }

    fn cards_asking(asks: &[HubAsk]) -> Vec<Card> {
        let entries = fixtures::hub_entries();
        let items = fixtures::hub_items();
        let areas = fixtures::areas();
        let machines = machines();
        let facts = |_: &HostId, session: &SessionId| {
            (session.as_str() == "s-pins").then(|| SessionFacts {
                activity: "Edit MapView.tsx".to_owned(),
                prs: Vec::new(),
            })
        };
        cards(&Sources {
            entries: &entries,
            items: &items,
            areas: &areas,
            machines: &machines,
            facts: &facts,
            asks,
            unlinked: false,
        })
    }

    #[test]
    fn assigned_basecamp_to_dos_of_unlinked_projects_show_only_when_asked() {
        let assigned = |tracker, id: &str, title: &str, project, state| HubTask {
            hub: HostId::new(fixtures::HUB),
            task: TrackerTask {
                section: TaskSection::AssignedToMe,
                ..fixtures::item(tracker, id, title, project, None, state)
            },
        };
        let mut items = fixtures::hub_items();
        items.extend([
            assigned(
                Tracker::Basecamp,
                "9101",
                "Linked",
                Some(TRIP),
                TaskState::New,
            ),
            assigned(Tracker::Basecamp, "9102", "Unlinked", None, TaskState::New),
            assigned(
                Tracker::Basecamp,
                "9103",
                "Unlinked, failed",
                None,
                TaskState::Failed,
            ),
            assigned(
                Tracker::Jira,
                "PAY-1",
                "Jira, unlinked",
                None,
                TaskState::New,
            ),
        ]);
        let (entries, areas, machines) = (Vec::new(), fixtures::areas(), machines());
        let facts = |_: &HostId, _: &SessionId| None;
        let board_of = |unlinked| {
            let cards = cards(&Sources {
                entries: &entries,
                items: &items,
                areas: &areas,
                machines: &machines,
                facts: &facts,
                asks: &[],
                unlinked,
            });
            board(
                &cards,
                &View::default(),
                &areas,
                &projects(),
                fixtures::today(),
            )
        };
        let hidden = board_of(false);
        let titled = |board: &Board| -> Vec<String> {
            board
                .lanes
                .iter()
                .flat_map(|lane| lane.cells.iter().flatten())
                .map(|card| card.title.clone())
                .collect()
        };
        assert!(titled(&hidden).contains(&"Linked".to_owned()));
        assert!(titled(&hidden).contains(&"Jira, unlinked".to_owned()));
        assert!(!titled(&hidden).contains(&"Unlinked".to_owned()));
        assert!(!titled(&hidden).contains(&"Unlinked, failed".to_owned()));
        // Needs you, To do, Working, Checking, Done today.
        assert_eq!(hidden.counts, [0, 5, 0, 0, 0]);
        let shown = board_of(true);
        assert!(titled(&shown).contains(&"Unlinked".to_owned()));
        assert_eq!(shown.counts, [0, 8, 0, 0, 0]);
    }

    #[test]
    fn each_pending_ask_is_a_needs_you_card_above_the_ledgers() {
        use crate::asks::fixtures::{approval, of_task, question, titled};
        let hub_ask = |ask| HubAsk {
            hub: HostId::new(fixtures::HUB),
            ask,
        };
        // The pins task is working; its session asks. Another session no task holds asks too.
        let pins = hub_ask(of_task(
            approval(
                "devbox",
                "s-pins",
                "a1",
                "Bash: npm test",
                TRIP,
                fixtures::at(1),
            ),
            "t-pins",
        ));
        let quiz = hub_ask(of_task(
            question(
                "devbox",
                "s-agent",
                "q-quiz",
                "Direct offer first?",
                &["Offer", "Quiz"],
                TRIP,
                fixtures::at(2),
            ),
            "t-quiz",
        ));
        let loose = hub_ask(titled(
            question(
                "devbox",
                "s-x",
                "q1",
                "Which branch?\nmore",
                &[],
                TRIP,
                fixtures::at(0),
            ),
            "Release notes",
        ));
        let cards = cards_asking(&[loose.clone(), pins.clone(), quiz.clone()]);
        let needs: Vec<&Card> = cards
            .iter()
            .filter(|c| c.column == Column::NeedsYou)
            .collect();
        // The asks first, oldest first, then the ledger's.
        assert_eq!(
            needs
                .iter()
                .take(4)
                .map(|c| c.title.as_str())
                .collect::<Vec<_>>(),
            [
                "Release notes",
                "Map pins vanish after zooming out",
                "Upsell quiz experiment",
                "Tracker runs only on a project's opt-in"
            ]
        );
        assert_eq!(needs[0].key, CardKey::Ask(loose.id()));
        assert_eq!(
            needs[0].place.project.as_ref().map(ProjectId::as_str),
            Some(TRIP)
        );
        // A task's card shows the ask, not its own needs-you line.
        assert_eq!(needs[1].pending.as_ref(), Some(&pins));
        assert_eq!(needs[2].pending.as_ref(), Some(&quiz));
        assert!(needs[2].ask.is_none());
        assert_eq!(
            cards
                .iter()
                .filter(|c| c.title == "Upsell quiz experiment")
                .count(),
            1
        );
        // A second ask of the same task gets its own card.
        let again = hub_ask(of_task(
            approval(
                "devbox",
                "s-pins",
                "a2",
                "Bash: git push",
                TRIP,
                fixtures::at(3),
            ),
            "t-pins",
        ));
        let cards = cards_asking(&[pins.clone(), again.clone()]);
        assert!(cards.iter().any(|c| c.key == CardKey::Ask(again.id())));
        // The search finds an ask by its line.
        assert!(matches(&cards[0], "npm test", "trip-planner"));
    }

    fn titles(cards: &[Card]) -> Vec<&str> {
        cards.iter().map(|c| c.title.as_str()).collect()
    }

    fn card<'a>(cards: &'a [Card], title: &str) -> &'a Card {
        cards
            .iter()
            .find(|c| c.title == title)
            .unwrap_or_else(|| panic!("{title}"))
    }

    #[test]
    fn each_task_sits_in_its_stage_or_under_needs_you() {
        let cards = all_cards();
        let column = |title| card(&cards, title).column;
        assert_eq!(
            column("Tracker runs only on a project's opt-in"),
            Column::NeedsYou
        );
        assert_eq!(column("Hotel card spacing on phones"), Column::NeedsYou);
        assert_eq!(column("Upsell quiz experiment"), Column::NeedsYou);
        assert_eq!(column("Price alerts for watched trips"), Column::NeedsYou);
        assert_eq!(column("Rename the staging bucket"), Column::NeedsYou);
        assert_eq!(
            column("Streamed replies lose spaces in Ask"),
            Column::Checking
        );
        assert_eq!(column("Map pins vanish after zooming out"), Column::Working);
        assert_eq!(column("Search filters on small screens"), Column::ToDo);
        assert_eq!(
            column("Refund estimate names points as points"),
            Column::Done
        );
        assert_eq!(column("Review AI assistant replies"), Column::ToDo);
        // Dropped tasks are hidden, and an item a task completes shows only as that task.
        assert!(!titles(&cards).contains(&"An idea dropped"));
        assert!(!titles(&cards).contains(&"Ask's replies run words together"));
    }

    #[test]
    fn a_needs_you_card_says_what_is_asked_with_its_button() {
        let cards = all_cards();
        let ask = |title| card(&cards, title).ask.clone().expect("an ask");
        let merge = ask("Tracker runs only on a project's opt-in");
        assert_eq!(merge.text, "Checks passed 6 of 6 · ready to merge");
        assert_eq!(merge.action, Action::Merge);
        assert!(!merge.failure);
        let failed = ask("Hotel card spacing on phones");
        assert_eq!(
            failed.text,
            "Checks failed twice · padding 12 pt, spec 16 pt"
        );
        assert_eq!(failed.action, Action::Review);
        assert!(failed.failure);
        let question = ask("Upsell quiz experiment");
        assert_eq!(
            question.text,
            "Asks: direct offer first, or the timing quiz?"
        );
        assert_eq!(question.action, Action::Answer);
        assert_eq!(
            ask("Price alerts for watched trips").text,
            "Needs your call: The alert's wording reads well"
        );
        assert_eq!(
            ask("Rename the staging bucket").text,
            "Stalled: the agent stopped coming back to it"
        );
    }

    #[test]
    fn a_task_takes_its_project_from_its_area_else_its_session() {
        let cards = all_cards();
        let place = |title| card(&cards, title).place.clone();
        let spaces = place("Streamed replies lose spaces in Ask");
        assert_eq!(spaces.project, Some(ProjectId::new(TRIP)));
        assert_eq!(spaces.area_name.as_deref(), Some("Bugs"));
        let opt_in = place("Tracker runs only on a project's opt-in");
        assert_eq!(
            opt_in.project,
            Some(ProjectId::new(crate::jobs::fixtures::PROJECT))
        );
        assert_eq!(opt_in.area, None);
        assert_eq!(place("Rename the staging bucket").project, None);
    }

    #[test]
    fn cards_show_live_work_checks_and_trackers() {
        let cards = all_cards();
        let pins = card(&cards, "Map pins vanish after zooming out");
        assert_eq!(
            pins.live,
            Some(Live {
                text: "Edit MapView.tsx".to_owned(),
                checker: false
            })
        );
        let spaces = card(&cards, "Streamed replies lose spaces in Ask");
        assert_eq!(spaces.live.as_ref().map(|l| l.checker), Some(true));
        assert_eq!(passed_words(spaces.checks), "3 of 4 passed");
        assert_eq!(spaces.tracker, Some(Tracker::Basecamp));
        assert_eq!(
            spaces.pr.as_ref().map(PrMark::label).as_deref(),
            Some("#3410")
        );
        let new = card(&cards, "Saved trips sync across devices");
        assert_eq!(new.intake.as_deref(), Some("New from Jira · TRIP-88"));
        assert!(new.start);
        assert_eq!(
            card(&cards, "Review AI assistant replies")
                .intake
                .as_deref(),
            Some("New from Basecamp")
        );
        assert!(card(&cards, "Search filters on small screens").from_message);
    }

    fn lane_titles(board: &Board) -> Vec<(&str, usize)> {
        board
            .lanes
            .iter()
            .map(|l| (l.title.as_str(), l.count))
            .collect()
    }

    #[test]
    fn one_project_has_a_lane_per_area_in_order() {
        let cards = all_cards();
        let view = View {
            project: Some(ProjectId::new(TRIP)),
            lanes: true,
            ..View::default()
        };
        let board = board(
            &cards,
            &view,
            &fixtures::areas(),
            &projects(),
            fixtures::today(),
        );
        assert_eq!(
            lane_titles(&board),
            vec![
                ("Support", 2),
                ("Design", 2),
                ("Bugs", 2),
                ("Features", 2),
                ("Growth", 1)
            ]
        );
        // Needs you, To do, Working, Checking, Done today.
        assert_eq!(board.counts, [3, 3, 1, 1, 1]);
        let bugs = &board.lanes[2];
        assert_eq!(
            titles(&bugs.cells[Column::Checking.index()]),
            ["Streamed replies lose spaces in Ask"]
        );
        // Inside an area's lane a card says neither its project nor its area.
        let spaces = &bugs.cells[Column::Checking.index()][0];
        assert_eq!(where_words(spaces, &view, &bugs.of, &projects()), "");
    }

    #[test]
    fn an_area_filters_the_board_to_its_cards() {
        let cards = all_cards();
        let view = View {
            project: Some(ProjectId::new(TRIP)),
            area: Some(AreaId::new("a-design")),
            lanes: true,
            ..View::default()
        };
        let board = board(
            &cards,
            &view,
            &fixtures::areas(),
            &projects(),
            fixtures::today(),
        );
        assert_eq!(lane_titles(&board), vec![("Design", 2)]);
        let flat = View {
            lanes: false,
            ..view
        };
        let board = super::board(
            &cards,
            &flat,
            &fixtures::areas(),
            &projects(),
            fixtures::today(),
        );
        let lane = &board.lanes[0];
        let all: Vec<&str> = lane.cells.iter().flat_map(|c| titles(c)).collect();
        assert_eq!(
            all,
            [
                "Hotel card spacing on phones",
                "Search filters on small screens"
            ]
        );
        let lists = fixtures::areas();
        let areas = project_areas(&lists, &ProjectId::new(TRIP));
        let (total, each) = area_counts(&cards, &ProjectId::new(TRIP), &areas, fixtures::today());
        assert_eq!(total, 9);
        assert_eq!(each, vec![2, 2, 2, 2, 1]);
    }

    #[test]
    fn all_projects_have_a_lane_per_project_with_no_project_last() {
        let cards = all_cards();
        let view = View {
            lanes: true,
            ..View::default()
        };
        let board = board(
            &cards,
            &view,
            &fixtures::areas(),
            &projects(),
            fixtures::today(),
        );
        assert_eq!(
            lane_titles(&board),
            vec![("herder", 1), ("trip-planner", 9), ("No project", 1)]
        );
        // Inside a project's lane, a card says only its area.
        let lane = &board.lanes[1];
        let spaces = &lane.cells[Column::Checking.index()][0];
        assert_eq!(where_words(spaces, &view, &lane.of, &projects()), "Bugs");
        // With no lanes, project · area.
        let flat = View::default();
        assert_eq!(
            where_words(spaces, &flat, &LaneOf::All, &projects()),
            "trip-planner · Bugs"
        );
    }

    #[test]
    fn done_shows_only_today_until_asked_for_all() {
        let cards = all_cards();
        let view = View::default();
        let board = board(
            &cards,
            &view,
            &fixtures::areas(),
            &projects(),
            fixtures::today(),
        );
        assert_eq!(
            titles(&board.lanes[0].cells[Column::Done.index()]),
            ["Refund estimate names points as points"]
        );
        assert_eq!(board.more_done, 1);
        let all = View {
            all_done: true,
            ..view
        };
        let board = super::board(
            &cards,
            &all,
            &fixtures::areas(),
            &projects(),
            fixtures::today(),
        );
        assert_eq!(board.lanes[0].cells[Column::Done.index()].len(), 2);
        assert_eq!(board.more_done, 0);
    }

    #[test]
    fn search_finds_titles_projects_areas_and_asks() {
        let cards = all_cards();
        let found = |query: &str| {
            let view = View {
                query: query.to_owned(),
                ..View::default()
            };
            let board = board(
                &cards,
                &view,
                &fixtures::areas(),
                &projects(),
                fixtures::today(),
            );
            board.counts.iter().sum::<usize>()
        };
        assert_eq!(found("pins"), 1);
        assert_eq!(found("GROWTH"), 1);
        assert_eq!(found("ready to merge"), 1);
        assert_eq!(found("herder"), 1);
    }

    #[test]
    fn arrows_walk_columns_and_rows() {
        let cards = all_cards();
        let board = board(
            &cards,
            &View::default(),
            &fixtures::areas(),
            &projects(),
            fixtures::today(),
        );
        let columns = columns_in_order(&board);
        let first = columns[0][0].clone();
        assert_eq!(step(&columns, &first, Arrow::Up), None);
        assert_eq!(
            step(&columns, &first, Arrow::Down),
            Some(columns[0][1].clone())
        );
        assert_eq!(
            step(&columns, &first, Arrow::Right),
            Some(columns[1][0].clone())
        );
        assert_eq!(step(&columns, &first, Arrow::Left), None);
    }

    #[test]
    fn a_prs_state_is_a_dot_and_a_word() {
        let pr = |state, ci| crate::lists::tests::pr(1, state, ci);
        assert_eq!(
            pr_state(&pr(PrState::Merged, CiStatus::Passing)),
            ("success", "merged")
        );
        assert_eq!(
            pr_state(&pr(PrState::Open, CiStatus::Pending)),
            ("info", "CI")
        );
        assert_eq!(
            pr_state(&pr(PrState::Open, CiStatus::Failing)),
            ("danger", "CI")
        );
        assert_eq!(
            pr_state(&pr(PrState::Open, CiStatus::None)),
            ("neutral", "open")
        );
    }
}
