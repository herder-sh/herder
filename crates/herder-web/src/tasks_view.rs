//! The Tasks board (`docs/specs/agent-todos.md`, Decided in P43.5, the approved v3 mockup):
//! the person's native tasks and the tracker items none of them stands for, in Needs you, To
//! do, Working, Checking and Done today, read from their hub. One project shows its areas as
//! chips and, by default, a lane per area; All projects can show a lane per project. A card
//! opens its task in a panel beside the board (a page of its own on a phone). Start starts a
//! tracker item, Answer and Send back reply to a task, and owners edit a project's areas. A
//! phone shows one stage at a time.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use herder_protocol::{
    AreaId, AreaLink, CommandBody, CommandResult, HostId, LedgerCriterionState, LedgerEntry,
    LedgerEvidence, LedgerRefRole, LedgerRefTarget, ProjectArea, ProjectAreaChange, ProjectId,
    Role, Timestamp, Tracker, TrackerTask,
};
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::JsCast;

use crate::app::Ctx;
use crate::asks::HubAsk;
use crate::asks_view::{AskAnswers, Asks};
use crate::card_motion;
use crate::fleet::{self, Place};
use crate::hub;
use crate::hub_page_view::ask;
use crate::icon::Icon;
use crate::session_view::Opened;
use crate::tasks::{self, Action, Card, CardKey, Column, Filter, Glyph, LaneBy, PrState, Step};

/// How often the board asks its hub again while it shows, and the sidebar's count otherwise.
const POLL: Duration = Duration::from_secs(15);

/// The project the board last showed, kept in this browser.
const KEPT_PROJECT: &str = "herder.tasksProject";

/// Whether a project's board shows lanes, kept per project (`all` for All projects).
const KEPT_LANES: &str = "herder.tasksLanes.";

/// Whether the board shows the Basecamp to-dos assigned to the person from Basecamp projects
/// that feed no herder project, kept in this browser; off unless "on".
const KEPT_UNLINKED: &str = "herder.tasksUnlinkedBasecamp";

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

fn kept(key: &str) -> Option<String> {
    storage().and_then(|storage| storage.get_item(key).ok().flatten())
}

fn keep(key: &str, value: Option<&str>) {
    if let Some(storage) = storage() {
        // Private browsing may refuse it: the choice holds for this page only.
        let _ = match value {
            Some(value) => storage.set_item(key, value),
            None => storage.remove_item(key),
        };
    }
}

/// The start of today in the browser's time zone.
fn today() -> Timestamp {
    let now = js_sys::Date::new_0();
    let midnight = js_sys::Date::new_with_year_month_day(
        now.get_full_year(),
        i32::try_from(now.get_month()).unwrap_or_default(),
        i32::try_from(now.get_date()).unwrap_or_default(),
    );
    // Milliseconds since 1970 fit an i64 for any date a browser has.
    Timestamp::from_millisecond(midnight.get_time() as i64).unwrap_or(Timestamp::UNIX_EPOCH)
}

/// The board's data, read from the person's hub: kept by the window, so that the sidebar
/// counts what needs them on every page.
#[derive(Clone)]
pub struct TasksData {
    ctx: Ctx,
    /// The hub the tasks are on: the first hub this browser is signed in to.
    pub hub: Memo<Option<HostId>>,
    /// Whether the person owns it, and may change its projects' areas.
    pub owner: Memo<bool>,
    /// Whether it is reached now.
    pub online: Memo<bool>,
    /// The person's ledger, once read.
    pub entries: RwSignal<Option<Vec<LedgerEntry>>>,
    /// The tracker items they see.
    pub items: RwSignal<Vec<TrackerTask>>,
    /// Show the to-dos from Basecamp projects that feed no herder project.
    pub unlinked: RwSignal<bool>,
    /// Each project's areas, in order.
    pub areas: RwSignal<BTreeMap<ProjectId, Vec<ProjectArea>>>,
    /// Why the last read failed.
    pub error: RwSignal<Option<String>>,
    /// The fleet's projects, by name.
    pub projects: Memo<Vec<(ProjectId, String)>>,
    /// Every card.
    pub cards: Memo<Vec<Card>>,
    /// How many cards need the person.
    pub needs_you: Memo<usize>,
    /// Whether a phone shows the Needs you list in place of the board; the page's Back closes
    /// it.
    pub needs_list: RwSignal<bool>,
}

impl TasksData {
    /// The board's data over the fleet's `places` and the hubs' pending `asks`, read now and
    /// every [`POLL`].
    pub fn new(ctx: &Ctx, places: Memo<Vec<Place>>, asks: Memo<Vec<HubAsk>>) -> Self {
        let machines = ctx.machines;
        let hub_machine = Memo::new(move |_| {
            machines.with(|machines| {
                machines
                    .iter()
                    .find(|machine| hub::is_hub(machine) && machine.role.is_some())
                    .map(|machine| {
                        (
                            machine.host_id.clone(),
                            machine.role,
                            machine.connection == herder_client_core::ConnectionState::Connected,
                        )
                    })
            })
        });
        let hub = Memo::new(move |_| hub_machine.get().map(|(host, _, _)| host));
        let owner = Memo::new(move |_| {
            hub_machine.with(|hub| {
                hub.as_ref()
                    .is_some_and(|(_, role, _)| *role == Some(Role::Owner))
            })
        });
        let online = Memo::new(move |_| hub_machine.with(|hub| hub.as_ref().is_some_and(|h| h.2)));
        let projects = Memo::new(move |_| {
            let mut projects: Vec<(ProjectId, String)> = Vec::new();
            machines.with(|machines| {
                for project in machines.iter().flat_map(|m| &m.projects) {
                    if !projects.iter().any(|(id, _)| *id == project.project_id) {
                        projects.push((project.project_id.clone(), project.name.clone()));
                    }
                }
            });
            projects.sort_by_key(|(_, name)| name.to_lowercase());
            projects
        });
        let entries = RwSignal::new(None::<Vec<LedgerEntry>>);
        let items = RwSignal::new(Vec::<TrackerTask>::new());
        let areas = RwSignal::new(BTreeMap::<ProjectId, Vec<ProjectArea>>::new());
        let unlinked = RwSignal::new(kept(KEPT_UNLINKED).as_deref() == Some("on"));
        let cards = Memo::new(move |_| {
            let sessions = places.with(|places| tasks::sessions(places));
            let names: BTreeMap<HostId, String> = places.with(|places| {
                places
                    .iter()
                    .map(|place| (place.host_id.clone(), place.name.clone()))
                    .collect()
            });
            entries.with(|entries| {
                items.with(|items| {
                    areas.with(|areas| {
                        projects.with(|projects| {
                            asks.with(|asks| {
                                tasks::cards(&tasks::Sources {
                                    entries: entries.as_deref().unwrap_or_default(),
                                    items,
                                    areas,
                                    projects,
                                    sessions: &sessions,
                                    machines: &names,
                                    today: today(),
                                    asks,
                                    unlinked: unlinked.get(),
                                })
                            })
                        })
                    })
                })
            })
        });
        let needs_you = Memo::new(move |_| {
            cards.with(|cards| {
                cards
                    .iter()
                    .filter(|c| c.column == Column::NeedsYou)
                    .count()
            })
        });
        let data = Self {
            ctx: ctx.clone(),
            hub,
            owner,
            online,
            entries,
            items,
            unlinked,
            areas,
            error: RwSignal::new(None),
            projects,
            cards,
            needs_you,
            needs_list: RwSignal::new(false),
        };
        // Read once the hub is known, and again whenever it comes back.
        let first = data.clone();
        Effect::new(move |_| {
            if online.get() {
                first.reload();
            }
        });
        let polled = data.clone();
        if let Ok(handle) = set_interval_with_handle(move || polled.reload(), POLL) {
            on_cleanup(move || handle.clear());
        }
        data
    }

    /// Asks the hub for the ledger, the tracker items and each project's areas. A failure
    /// keeps what was read and says why.
    pub fn reload(&self) {
        let Some(hub) = self.hub.get_untracked() else {
            return;
        };
        if !self.online.get_untracked() {
            return;
        }
        let client = self.ctx.client.clone();
        let (entries, items, areas, error) = (self.entries, self.items, self.areas, self.error);
        let mut wanted: BTreeSet<ProjectId> = self
            .projects
            .get_untracked()
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        items.with_untracked(|items| {
            wanted.extend(items.iter().filter_map(|item| item.project_id.clone()));
        });
        spawn_local(async move {
            match ask(&client, hub.clone(), CommandBody::ListLedger).await {
                Ok(CommandResult::Ledger { entries: read }) => {
                    entries.set(Some(read));
                    error.set(None);
                }
                Ok(_) => error.set(Some("the hub did not send the tasks".to_owned())),
                Err(why) => error.set(Some(why)),
            }
            // Tracker items: none while the trackers are off.
            if let Ok(CommandResult::Tasks { tasks }) =
                ask(&client, hub.clone(), CommandBody::ListTasks).await
            {
                items.set(tasks);
            }
            for project_id in wanted {
                let command = CommandBody::ListProjectAreas { project_id };
                if let Ok(CommandResult::ProjectAreas {
                    project_id,
                    areas: read,
                }) = ask(&client, hub.clone(), command).await
                {
                    areas.update(|areas| {
                        areas.insert(project_id, read);
                    });
                }
            }
        });
    }

    /// Sends `command` to the hub.
    async fn send(
        client: herder_client_core::Client,
        hub: Option<HostId>,
        command: CommandBody,
    ) -> Result<CommandResult, String> {
        let hub = hub.ok_or_else(|| "no hub".to_owned())?;
        ask(&client, hub, command).await
    }

    /// Keeps `entry` as the hub answered it.
    fn put_entry(&self, entry: LedgerEntry) {
        self.entries.update(|entries| {
            if let Some(entries) = entries {
                match entries
                    .iter_mut()
                    .find(|one| one.entry_id == entry.entry_id)
                {
                    Some(one) => *one = entry,
                    None => entries.insert(0, entry),
                }
            }
        });
    }

    /// Keeps `task` as the hub answered it.
    fn put_item(&self, task: TrackerTask) {
        self.items.update(|items| {
            match items.iter_mut().find(|one| {
                one.task.tracker == task.task.tracker && one.task.task_id == task.task.task_id
            }) {
                Some(one) => *one = task,
                None => items.push(task),
            }
        });
    }

    fn project_name(&self, id: &ProjectId) -> String {
        self.projects.with_untracked(|projects| {
            projects
                .iter()
                .find(|(project, _)| project == id)
                .map(|(_, name)| name.clone())
                .unwrap_or_else(|| {
                    let id = id.to_string();
                    id.rsplit('/').next().unwrap_or(&id).to_owned()
                })
        })
    }
}

/// A small line icon, as the mockup's (lucide's shapes).
fn icon(name: &'static str, class: &'static str) -> AnyView {
    let paths: &[&str] = match name {
        "message" => &["M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"],
        "x" => &["M18 6 6 18", "m6 6 12 12"],
        "check" => &["M20 6 9 17l-5-5"],
        "merge" => &[
            "M6 21V9a9 9 0 0 0 9 9",
            "M9 6a3 3 0 1 1-6 0 3 3 0 0 1 6 0",
            "M21 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0",
        ],
        "pr" => &[
            "M13 6h3a2 2 0 0 1 2 2v7",
            "M6 9v12",
            "M9 6a3 3 0 1 1-6 0 3 3 0 0 1 6 0",
            "M21 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0",
        ],
        "person" => &[
            "M17 8A5 5 0 1 1 7 8a5 5 0 0 1 10 0",
            "M20 21a8 8 0 0 0-16 0",
        ],
        "pause" => &["M6 5h4v14H6z", "M14 5h4v14h-4z"],
        "shield" => &[
            "M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z",
            "m9 12 2 2 4-4",
        ],
        "passed" => &["M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0", "m9 12 2 2 4-4"],
        "terminal" => &["m4 17 6-6-6-6", "M12 19h8"],
        "clock" => &["M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0", "M12 6v6l4 2"],
        "pending" => &["M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0"],
        "search" => &["M19 11a8 8 0 1 1-16 0 8 8 0 0 1 16 0", "m21 21-4.3-4.3"],
        "down" => &["m6 9 6 6 6-6"],
        "filter" => &["M3 6h18", "M7 12h10", "M10 18h4"],
        "right" => &["m9 18 6-6-6-6"],
        "plus" => &["M5 12h14", "M12 5v14"],
        "out" => &[
            "M15 3h6v6",
            "M10 14 21 3",
            "M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6",
        ],
        "layers" => &["m12 2 10 5-10 5L2 7z", "m2 17 10 5 10-5", "m2 12 10 5 10-5"],
        "sliders" => &[
            "M21 4h-7",
            "M10 4H3",
            "M21 12h-9",
            "M8 12H3",
            "M21 20h-5",
            "M12 20H3",
            "M14 2v4",
            "M8 10v4",
            "M16 18v4",
        ],
        _ => &[],
    };
    let paths = paths
        .iter()
        .map(|d| view! { <path d=*d></path> })
        .collect_view();
    view! {
        <svg
            class=format!("icon {class}")
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
        >
            {paths}
        </svg>
    }
    .into_any()
}

fn glyph_icon(glyph: Glyph) -> AnyView {
    match glyph {
        Glyph::Question => icon("message", ""),
        Glyph::Person => icon("person", ""),
        Glyph::Failed => icon("x", "failed"),
        Glyph::Merge => icon("merge", ""),
        Glyph::Stalled => icon("pause", ""),
    }
}

/// The small square mark of a card's tracker: B or J.
fn tracker_mark(tracker: Tracker) -> AnyView {
    let (letter, name) = match tracker {
        Tracker::Basecamp => ("B", "Basecamp"),
        Tracker::Jira => ("J", "Jira"),
    };
    view! { <span class="tracker-mark" title=name aria-label=name>{letter}</span> }.into_any()
}

fn dot(column: Column) -> AnyView {
    view! { <span class=format!("stage-dot {}", column.class()) aria-hidden="true"></span> }
        .into_any()
}

/// What a card asks the board to do.
#[derive(Clone, Debug, PartialEq, Eq)]
enum CardAct {
    /// Open its task.
    Open,
    /// Start its tracker item, in the herder project its tracker project feeds or this one.
    Start(Option<ProjectId>),
    /// Its Needs-you button.
    Ask,
}

/// What the areas sheet shows.
#[derive(Clone, Debug, PartialEq, Eq)]
enum AreasSheet {
    List { adding: bool },
    Area(AreaId),
}

/// Whether the window is a phone's, as the shell folds it.
fn narrow_now() -> bool {
    window()
        .match_media("(max-width: 720px)")
        .ok()
        .flatten()
        .is_some_and(|query| query.matches())
}

/// The Tasks board, with its task panel and the areas sheet.
// screen: tasks
#[component]
pub fn TasksPage(tasks: TasksData, open_session: Callback<Opened>) -> impl IntoView {
    let project = RwSignal::new(kept(KEPT_PROJECT).map(ProjectId::new));
    let area = RwSignal::new(None::<AreaId>);
    let search = RwSignal::new(String::new());
    let searching = RwSignal::new(false);
    let lanes_key = move || {
        format!(
            "{KEPT_LANES}{}",
            project
                .get()
                .map_or_else(|| "all".to_owned(), |id| id.to_string())
        )
    };
    let lanes = RwSignal::new(false);
    // Each project's own choice; one project shows lanes by area unless told otherwise.
    Effect::new(move |_| {
        let one = project.get().is_some();
        lanes.set(kept(&lanes_key()).map_or(one, |kept| kept == "on"));
        area.set(None);
        keep(
            KEPT_PROJECT,
            project.get().map(|id| id.to_string()).as_deref(),
        );
    });
    let selected = RwSignal::new(None::<CardKey>);
    // Hiding the unlinked Basecamp to-dos closes the page of one of them, so that showing them
    // again does not open it unasked.
    let (unlinked, every) = (tasks.unlinked, tasks.cards);
    Effect::new(move |_| {
        if !unlinked.get()
            && let Some(key) = selected.get_untracked()
            && !every.with_untracked(|cards| cards.iter().any(|card| card.key == key))
        {
            selected.set(None);
        }
    });
    let sheet = RwSignal::new(None::<AreasSheet>);
    let all_done = RwSignal::new(false);
    let notice = RwSignal::new(None::<String>);
    let narrow = RwSignal::new(narrow_now());
    let resized = window_event_listener(leptos::ev::resize, move |_| {
        if narrow.get_untracked() != narrow_now() {
            narrow.set(narrow_now());
        }
    });
    on_cleanup(move || resized.remove());
    let stage = RwSignal::new(Column::Working);
    let needs_list = tasks.needs_list;
    needs_list.set(false);
    tasks.reload();

    // A project no longer listed shows All projects.
    let projects = tasks.projects;
    let cards = tasks.cards;
    let switcher = Memo::new(move |_| {
        let mut all = projects.get();
        cards.with(|cards| {
            for card in cards {
                if let Some((id, name)) = &card.project
                    && !all.iter().any(|(one, _)| one == id)
                {
                    all.push((id.clone(), name.clone()));
                }
            }
        });
        all.sort_by_key(|(_, name)| name.to_lowercase());
        all
    });
    let areas_signal = tasks.areas;
    let project_areas = Memo::new(move |_| {
        project
            .get()
            .and_then(|id| areas_signal.with(|areas| areas.get(&id).cloned()))
            .unwrap_or_default()
    });
    // An area picked shows its own lane only.
    let lane_areas = Memo::new(move |_| {
        let picked = area.get();
        project_areas
            .get()
            .into_iter()
            .filter(|one| picked.as_ref().is_none_or(|id| one.area_id == *id))
            .collect::<Vec<_>>()
    });
    // The project's cards, before the area filter: what the chips count.
    let in_project = Memo::new(move |_| {
        cards.with(|cards| {
            tasks::shown(
                cards,
                &Filter {
                    project: project.get(),
                    area: None,
                    search: search.get(),
                },
            )
        })
    });
    let shown = Memo::new(move |_| {
        in_project.with(|cards| {
            tasks::shown(
                cards,
                &Filter {
                    project: None,
                    area: area.get(),
                    search: String::new(),
                },
            )
        })
    });

    let client = tasks.ctx.client.clone();
    let hub = tasks.hub;
    let asks = use_context::<Asks>();
    let act = {
        let tasks = tasks.clone();
        let client = client.clone();
        Callback::new(move |(card, what): (Card, CardAct)| {
            notice.set(None);
            let start = |card: &Card, project_id: Option<ProjectId>| {
                let CardKey::Item { tracker, task_id } = card.key.clone() else {
                    return;
                };
                let (tasks, client) = (tasks.clone(), client.clone());
                spawn_local(async move {
                    let command = CommandBody::StartTask {
                        tracker,
                        task_id,
                        project_id,
                    };
                    match TasksData::send(client, hub.get_untracked(), command).await {
                        Ok(CommandResult::Task { task }) => {
                            // A native task stands for it now: read it in.
                            let made = task.entry_id.is_some();
                            tasks.put_item(task);
                            if made {
                                tasks.reload();
                            }
                        }
                        Ok(_) => {
                            notice.set(Some("Couldn’t start it: the hub did not say".to_owned()))
                        }
                        Err(why) => notice.set(Some(format!("Couldn’t start it: {why}"))),
                    }
                });
            };
            match what {
                // A session's ask names no task: it opens the session.
                CardAct::Open if matches!(card.key, CardKey::Ask(_)) => {
                    if let (Some(asks), Some(ask)) = (asks, card.pending.as_ref()) {
                        asks.open(ask);
                    }
                }
                CardAct::Open => selected.set(Some(card.key.clone())),
                CardAct::Start(project_id) => start(&card, project_id),
                CardAct::Ask => match card.ask.as_ref().map(|ask| ask.action.clone()) {
                    Some(Action::Merge(Some(url))) => {
                        let _ = window().open_with_url_and_target(&url, "_blank");
                    }
                    Some(Action::Retry) if card.project.is_some() => start(&card, None),
                    _ => selected.set(Some(card.key.clone())),
                },
            }
        })
    };

    // Opening a task with an unread answer marks it seen.
    {
        let tasks = tasks.clone();
        let client = client.clone();
        Effect::new(move |_| {
            let Some(CardKey::Entry(id)) = selected.get() else {
                return;
            };
            let unread = tasks.entries.with_untracked(|entries| {
                entries
                    .iter()
                    .flatten()
                    .any(|entry| entry.entry_id == id && entry.unread())
            });
            if unread {
                let (tasks, client) = (tasks.clone(), client.clone());
                spawn_local(async move {
                    let command = CommandBody::MarkTaskSeen { entry_id: id };
                    if let Ok(CommandResult::LedgerEntry { entry }) =
                        TasksData::send(client, hub.get_untracked(), command).await
                    {
                        tasks.put_entry(entry);
                    }
                });
            }
        });
    }

    let board_ref = NodeRef::<leptos::html::Div>::new();
    let keydown = move |ev: leptos::ev::KeyboardEvent| {
        let typing = ev
            .target()
            .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
            .is_some_and(|el| matches!(el.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT"));
        match ev.key().as_str() {
            "Escape" if sheet.get_untracked().is_none() && selected.get_untracked().is_some() => {
                ev.prevent_default();
                selected.set(None);
            }
            "Escape" if needs_list.get_untracked() => needs_list.set(false),
            key @ ("ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight") if !typing => {
                if let Some(board) = board_ref.get_untracked()
                    && let Some(next) = neighbour(&board, key, selected.get_untracked())
                {
                    ev.prevent_default();
                    if let Some(el) = next.dyn_ref::<web_sys::HtmlElement>() {
                        let _ = el.focus();
                    }
                    if selected.get_untracked().is_some()
                        && let Some(attr) = next.get_attribute("data-card")
                    {
                        let found = cards.with_untracked(|cards| {
                            cards
                                .iter()
                                .find(|c| c.key.attr() == attr)
                                .map(|c| c.key.clone())
                        });
                        // A session's ask has no task page.
                        selected.set(found.filter(|key| !matches!(key, CardKey::Ask(_))));
                    }
                }
            }
            _ => {}
        }
    };

    let owner = tasks.owner;
    let online = tasks.online;
    let entries = tasks.entries;
    let error = tasks.error;
    let retry_data = tasks.clone();
    let status = move || {
        let loaded = entries.with(|e| e.is_some());
        if hub.with(|hub| hub.is_none()) {
            return Some(view! {
                <div class="tasks-empty" data-state="no-hub">
                    <h2>"Tasks live on a hub"</h2>
                    <p>"Add a hub to keep your agent’s tasks and your Basecamp and Jira items in one board."</p>
                </div>
            }
            .into_any());
        }
        if !online.get() {
            // With its tasks read, the board shows them and the toolbar's quiet note says
            // why they don't change (`OfflineNote`).
            return (!loaded).then(|| {
                view! {
                    <div class="tasks-empty" data-state="offline">
                        <h2>"The hub is offline"</h2>
                        <p>"Tasks show once it is back."</p>
                    </div>
                }
                .into_any()
            });
        }
        if let Some(why) = error.get() {
            // The demo has no hub to ask: an empty state, not a failure.
            if why == herder_client_core::Error::Demo.to_string() {
                return Some(view! {
                    <div class="tasks-empty" data-state="demo">
                        <h2>"Tasks aren’t in the demo"</h2>
                        <p>"Your agent’s tasks, and Basecamp and Jira items, show here on your own hub."</p>
                    </div>
                }
                .into_any());
            }
            let retry_data = retry_data.clone();
            return Some(view! {
                <div class="tasks-line error" role="alert" data-state="error">
                    <span>{format!("Couldn’t read the tasks: {why}")}</span>
                    <button class="quiet-button" on:click=move |_| retry_data.reload()>"Try again"</button>
                </div>
            }
            .into_any());
        }
        if !loaded {
            return Some(view! {
                <p class="tasks-line status" data-state="loading"><span class="spinner"></span>"Reading the tasks…"</p>
            }
            .into_any());
        }
        if cards.with(|cards| cards.is_empty()) {
            return Some(view! {
                <div class="tasks-empty" data-state="empty">
                    <h2>"No tasks yet"</h2>
                    <p>"Ask your agent for something, and it shows here. Basecamp and Jira items show here too, once a project takes them."</p>
                </div>
            }
            .into_any());
        }
        None
    };
    let notice_line = move || {
        notice.get().map(|why| {
            view! {
                <div class="tasks-line error" role="alert">
                    <span>{why}</span>
                    <button class="quiet-button" on:click=move |_| notice.set(None)>"Dismiss"</button>
                </div>
            }
        })
    };

    // The open task's card, which changes only when that task does, so the panel is not
    // drawn again for a change to another one.
    let open_card = Memo::new(move |_| {
        let key = selected
            .get()
            .filter(|key| !matches!(key, CardKey::Ask(_)))?;
        cards.with(|cards| cards.iter().find(|c| c.key == key).cloned())
    });
    // What the person is writing on the open task, kept while its panel is drawn again and
    // cleared when another task opens.
    let draft = Draft {
        reply: RwSignal::new(String::new()),
        send_back: RwSignal::new(false),
        sending: RwSignal::new(false),
        failed: RwSignal::new(None),
    };
    Effect::new(move |was: Option<Option<CardKey>>| {
        let now = selected.get();
        if was.is_some_and(|was| was != now) {
            draft.reply.set(String::new());
            draft.send_back.set(false);
            draft.failed.set(None);
        }
        now
    });
    let panel_tasks = tasks.clone();
    let panel = move || {
        let card = open_card.get()?;
        Some(view! {
            <TaskPanel
                tasks=panel_tasks.clone()
                card=card
                draft=draft
                phone=narrow.get()
                close=Callback::new(move |()| selected.set(None))
                act=act
                open_session=open_session
            />
        })
    };
    let sheet_tasks = tasks.clone();
    let areas_sheet = move || {
        let view_of = sheet.get()?;
        let project_id = project.get()?;
        let name = sheet_tasks.project_name(&project_id);
        Some(view! {
            <AreasSheetView
                tasks=sheet_tasks.clone()
                project_id=project_id
                project_name=name
                shows=view_of
                sheet=sheet
                counts=in_project
            />
        })
    };

    // How the person looks at the board: a change to it moves cards without animating them.
    let board_view = move || {
        format!(
            "{:?} {:?} {} {} {}",
            project.get(),
            area.get(),
            search.get(),
            lanes.get(),
            all_done.get()
        )
    };
    // Whether there is a board to draw, so a refresh draws the cards again, not the board.
    let loaded = Memo::new(move |_| {
        hub.with(|hub| hub.is_some()) && entries.with(|entries| entries.is_some())
    });
    let board = move || {
        if !loaded.get() {
            return ().into_any();
        }
        if narrow.get() {
            if let Some(_key) = selected.get() {
                // A phone shows the task as a page of its own.
                return ().into_any();
            }
            return view! {
                <PhoneBoard
                    shown=shown
                    in_project=in_project
                    project_areas=project_areas
                    area=area
                    stage=stage
                    needs_list=needs_list
                    all_done=all_done
                    act=act
                />
            }
            .into_any();
        }
        let by = if project.get().is_some() {
            LaneBy::Area
        } else {
            LaneBy::Project
        };
        view! {
            <DesktopBoard
                shown=shown
                lanes=lanes
                by=by
                project_areas=lane_areas
                selected=selected
                all_done=all_done
                act=act
                board_ref=board_ref
                view=Signal::derive(board_view)
            />
        }
        .into_any()
    };

    view! {
        <div class="tasks" class:phone=move || narrow.get() class:panel-open=move || selected.with(|s| s.is_some()) on:keydown=keydown>
            <Toolbar
                tasks=tasks.clone()
                switcher=switcher
                project=project
                lanes=lanes
                lanes_key=Signal::derive(lanes_key)
                search=search
                searching=searching
                narrow=narrow
            />
            <Show when=move || project.get().is_some() && !narrow.get() && selected.with(|s| s.is_none() || !narrow.get())>
                <AreaBar
                    in_project=in_project
                    project_areas=project_areas
                    area=area
                    sheet=sheet
                    owner=owner
                />
            </Show>
            {status}
            {notice_line}
            <div class="board-wrap" node_ref=board_ref>{board}</div>
            {panel}
            {areas_sheet}
        </div>
    }
}

/// The card the arrow `key` moves to from the focused card, or the selected one: up and down
/// its column, left and right to the nearest place in the next column with cards.
fn neighbour(
    board: &web_sys::HtmlDivElement,
    key: &str,
    selected: Option<CardKey>,
) -> Option<web_sys::Element> {
    let all = board.query_selector_all("[data-card]").ok()?;
    let mut cards: Vec<web_sys::Element> = Vec::new();
    for at in 0..all.length() {
        if let Some(node) = all.item(at)
            && let Ok(el) = node.dyn_into::<web_sys::Element>()
        {
            cards.push(el);
        }
    }
    if cards.is_empty() {
        return None;
    }
    let active = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.active_element());
    let current = active
        .and_then(|el| el.closest("[data-card]").ok().flatten())
        .or_else(|| {
            let attr = selected?.attr();
            cards
                .iter()
                .find(|el| el.get_attribute("data-card").as_deref() == Some(attr.as_str()))
                .cloned()
        });
    let Some(current) = current else {
        return cards.first().cloned();
    };
    let col_of = |el: &web_sys::Element| {
        el.get_attribute("data-col")
            .and_then(|col| Column::ALL.iter().position(|c| c.class() == col))
            .unwrap_or(0)
    };
    let col = col_of(&current);
    let in_col = |c: usize| -> Vec<web_sys::Element> {
        cards.iter().filter(|el| col_of(el) == c).cloned().collect()
    };
    let mine = in_col(col);
    let at = mine.iter().position(|el| *el == current).unwrap_or(0);
    match key {
        "ArrowUp" => at.checked_sub(1).and_then(|i| mine.get(i).cloned()),
        "ArrowDown" => mine.get(at + 1).cloned(),
        "ArrowLeft" => (0..col)
            .rev()
            .map(in_col)
            .find(|cards| !cards.is_empty())
            .and_then(|cards| cards.get(at.min(cards.len() - 1)).cloned()),
        _ => (col + 1..Column::ALL.len())
            .map(in_col)
            .find(|cards| !cards.is_empty())
            .and_then(|cards| cards.get(at.min(cards.len() - 1)).cloned()),
    }
}

/// The toolbar: Tasks and its counts, the project switcher, No lanes / Lanes, search and the
/// View menu.
#[component]
fn Toolbar(
    tasks: TasksData,
    switcher: Memo<Vec<(ProjectId, String)>>,
    project: RwSignal<Option<ProjectId>>,
    lanes: RwSignal<bool>,
    lanes_key: Signal<String>,
    search: RwSignal<String>,
    searching: RwSignal<bool>,
    narrow: RwSignal<bool>,
) -> impl IntoView {
    let cards = tasks.cards;
    let counts = move || {
        let mine = cards.with(|cards| {
            tasks::shown(
                cards,
                &Filter {
                    project: project.get(),
                    ..Filter::default()
                },
            )
        });
        tasks::counts(&mine)
            .into_iter()
            .map(|(column, words)| view! { <span class="count" data-col=column.class()>{words}</span> })
            .collect_view()
    };
    let options = move || {
        switcher
            .get()
            .into_iter()
            .map(|(id, name)| {
                let value = id.to_string();
                let chosen = {
                    let id = id.clone();
                    move || project.get().as_ref() == Some(&id)
                };
                view! { <option value=value selected=chosen>{name}</option> }
            })
            .collect_view()
    };
    let choose = move |ev: leptos::ev::Event| {
        let value = event_target_value(&ev);
        project.set((!value.is_empty()).then(|| ProjectId::new(value)));
    };
    let set_lanes = move |on: bool| {
        lanes.set(on);
        keep(
            &lanes_key.get_untracked(),
            Some(if on { "on" } else { "off" }),
        );
    };
    let lanes_word = move || {
        if project.get().is_some() {
            "Lanes by area"
        } else {
            "Lanes by project"
        }
    };
    let search_ref = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| {
        if searching.get()
            && let Some(input) = search_ref.get()
        {
            let _ = input.focus();
        }
    });
    view! {
        <div class="tasks-toolbar">
            <div class="tasks-title">
                <div class="tasks-counts">{counts}<OfflineNote tasks=tasks.clone()/></div>
            </div>
            <div class="tasks-tools">
                <label class="project-switch">
                    <span class="visually-hidden">"Project"</span>
                    <select data-action="project" on:change=choose>
                        <option value="" selected=move || project.get().is_none()>"All projects"</option>
                        {options}
                    </select>
                </label>
                <Show when=move || !narrow.get()>
                    <div class="segmented small" role="radiogroup" aria-label="Lanes">
                        <button role="radio" data-action="no-lanes" aria-checked=move || (!lanes.get()).to_string() on:click=move |_| set_lanes(false)>"No lanes"</button>
                        <button role="radio" data-action="lanes" aria-checked=move || lanes.get().to_string() on:click=move |_| set_lanes(true)>{lanes_word}</button>
                    </div>
                </Show>
                <Show
                    when=move || searching.get() || !search.with(|s| s.is_empty())
                    fallback=move || view! {
                        <button class="icon-button" data-action="search" aria-label="Search" on:click=move |_| searching.set(true)>
                            {icon("search", "")}
                        </button>
                    }
                >
                    <input
                        class="tasks-search"
                        type="search"
                        placeholder="Search tasks"
                        node_ref=search_ref
                        prop:value=move || search.get()
                        on:input=move |ev| search.set(event_target_value(&ev))
                        on:keydown=move |ev| {
                            if ev.key() == "Escape" {
                                search.set(String::new());
                                searching.set(false);
                            }
                        }
                        on:blur=move |_| {
                            if search.with_untracked(|s| s.is_empty()) {
                                searching.set(false);
                            }
                        }
                    />
                </Show>
                <ViewMenu unlinked=tasks.unlinked/>
            </div>
        </div>
    }
}

/// The board's View menu: "Show to-dos from unlinked Basecamp projects", off at first and kept
/// in this browser (Decided in P43.9).
#[component]
fn ViewMenu(unlinked: RwSignal<bool>) -> impl IntoView {
    let open = RwSignal::new(false);
    let toggle = move |_| {
        open.set(false);
        let on = !unlinked.get_untracked();
        unlinked.set(on);
        keep(KEPT_UNLINKED, on.then_some("on"));
    };
    view! {
        <div class="menu-anchor tasks-view-menu">
            <button
                class="icon-button"
                data-action="board-view"
                title="View"
                aria-label="View"
                aria-expanded=move || open.get().to_string()
                on:click=move |_| open.update(|open| *open = !*open)
            >
                {icon("filter", "")}
            </button>
            <Show when=move || open.get()>
                <div class="menu" role="menu">
                    <button
                        role="menuitemcheckbox"
                        data-action="unlinked-basecamp"
                        aria-checked=move || unlinked.get().to_string()
                        on:click=toggle
                    >
                        "Show to-dos from unlinked Basecamp projects"
                    </button>
                </div>
            </Show>
        </div>
    }
}

/// After the counts, while the hub is offline and its tasks were read: "· studio offline", in
/// the counts' grey. Its explanation is the tooltip, and shows beside it on a tap.
#[component]
fn OfflineNote(tasks: TasksData) -> impl IntoView {
    const WHY: &str = "These are its tasks as it last listed them.";
    let machines = tasks.ctx.machines;
    let (hub, online, entries) = (tasks.hub, tasks.online, tasks.entries);
    let explaining = RwSignal::new(false);
    let name = move || {
        if online.get() || entries.with(|e| e.is_none()) {
            return None;
        }
        let id = hub.get()?;
        Some(machines.with(|machines| {
            machines
                .iter()
                .find(|machine| machine.host_id == id)
                .map_or_else(|| "Hub".to_owned(), |machine| machine.name.clone())
        }))
    };
    move || {
        name().map(|name| {
            view! {
                <span class="offline-note" data-state="offline">
                    <span aria-hidden="true">"·"</span>
                    <button
                        type="button"
                        data-action="offline-note"
                        title=WHY
                        aria-expanded=move || explaining.get().to_string()
                        aria-controls="tasks-offline-why"
                        on:click=move |_| explaining.update(|open| *open = !*open)
                    >
                        {format!("{name} offline")}
                    </button>
                    <Show when=move || explaining.get()>
                        <span class="offline-why" id="tasks-offline-why" aria-live="polite">{WHY}</span>
                    </Show>
                </span>
            }
        })
    }
}

/// One project's areas as chips with their counts, "+ Area" and "Manage areas".
#[component]
fn AreaBar(
    in_project: Memo<Vec<Card>>,
    project_areas: Memo<Vec<ProjectArea>>,
    area: RwSignal<Option<AreaId>>,
    sheet: RwSignal<Option<AreasSheet>>,
    owner: Memo<bool>,
) -> impl IntoView {
    view! {
        <div class="area-bar" role="toolbar" aria-label="Areas">
            {icon("layers", "tertiary")}
            <AreaChips in_project=in_project project_areas=project_areas area=area all="All areas" />
            <Show when=move || owner.get()>
                <button class="link-button" data-action="add-area" on:click=move |_| sheet.set(Some(AreasSheet::List { adding: true }))>
                    {icon("plus", "")}"Area"
                </button>
            </Show>
            <button class="link-button manage" data-action="manage-areas" on:click=move |_| sheet.set(Some(AreasSheet::List { adding: false }))>
                {icon("sliders", "")}"Manage areas"
            </button>
        </div>
    }
}

/// The chips: All, then each area not archived, each with its count; one filters the board.
#[component]
fn AreaChips(
    in_project: Memo<Vec<Card>>,
    project_areas: Memo<Vec<ProjectArea>>,
    area: RwSignal<Option<AreaId>>,
    all: &'static str,
) -> impl IntoView {
    let chips = move || {
        let cards: Vec<Card> = in_project
            .get()
            .into_iter()
            .filter(|card| tasks::on_board(card, false))
            .collect();
        let total = cards.len();
        let counts = tasks::area_counts(&cards, &project_areas.get());
        let every = view! {
            <button class="area-chip" data-area="" aria-pressed=move || area.get().is_none().to_string() on:click=move |_| area.set(None)>
                {all}<span class="chip-count">{total}</span>
            </button>
        };
        let each = counts
            .into_iter()
            .map(|(one, n)| {
                let id = one.area_id.clone();
                let pressed = {
                    let id = id.clone();
                    move || (area.get().as_ref() == Some(&id)).to_string()
                };
                view! {
                    <button class="area-chip" data-area=id.to_string() aria-pressed=pressed on:click=move |_| area.set(Some(id.clone()))>
                        {one.name.clone()}<span class="chip-count">{n}</span>
                    </button>
                }
            })
            .collect_view();
        view! { {every}{each} }
    };
    view! { <div class="area-chips">{chips}</div> }
}

/// A column's heading: its dot, its title and its count; Needs you's count is the red badge.
fn column_head(column: Column, count: usize) -> AnyView {
    let count = if column == Column::NeedsYou {
        view! { <span class="needs-badge">{count}</span> }.into_any()
    } else {
        view! { <span class="column-count">{count}</span> }.into_any()
    };
    view! {
        <div class="column-head" data-col=column.class()>
            <h2>{column.title()}</h2>
            {count}
        </div>
    }
    .into_any()
}

/// Done shows today's tasks; "Show N more · All done" shows the N done before today too,
/// and "Only today" hides them again. None when there are none to show.
fn done_link(cards: &[Card], all_done: RwSignal<bool>) -> Option<AnyView> {
    let all = all_done.get_untracked();
    let earlier = cards
        .iter()
        .filter(|card| card.column == Column::Done && !card.today)
        .count();
    (all || earlier > 0).then(|| {
        let words = if all {
            "Only today".to_owned()
        } else {
            format!("Show {earlier} more · All done")
        };
        view! {
            <div class="done-more">
                <button class="link-button" data-action="all-done" on:click=move |_| all_done.update(|a| *a = !*a)>
                    {words}
                </button>
            </div>
        }
        .into_any()
    })
}

/// The board on a wide window: the five columns, with or without lanes.
#[component]
fn DesktopBoard(
    shown: Memo<Vec<Card>>,
    lanes: RwSignal<bool>,
    by: LaneBy,
    project_areas: Memo<Vec<ProjectArea>>,
    selected: RwSignal<Option<CardKey>>,
    all_done: RwSignal<bool>,
    act: Callback<(Card, CardAct)>,
    board_ref: NodeRef<leptos::html::Div>,
    view: Signal<String>,
) -> impl IntoView {
    let collapsed = RwSignal::new(BTreeSet::<String>::new());
    let drawn_view = StoredValue::new(None::<String>);
    let card_view = move |card: Card, lane: Option<LaneBy>| {
        let key = card.key.clone();
        let chosen = Signal::derive(move || selected.get().as_ref() == Some(&key));
        view! { <TaskCard card=card lane=lane selected=chosen act=act /> }.into_any()
    };
    move || {
        // Where each card is now, read before it is drawn again, to move the cards that moved;
        // none when the person changed how they look at the board.
        // Tracked, so the view drawn is always the one shown.
        let view_now = view.get();
        let same_view = drawn_view.get_value().as_ref() == Some(&view_now);
        drawn_view.set_value(Some(view_now));
        let before = board_ref
            .get_untracked()
            .filter(|_| same_view)
            .map(|board| card_motion::spots(&board))
            .unwrap_or_default();
        card_motion::after_redraw(board_ref, before);
        let cards = shown.get();
        let all = all_done.get();
        let on: Vec<Card> = cards
            .iter()
            .filter(|card| tasks::on_board(card, all))
            .cloned()
            .collect();
        if lanes.get() {
            let lanes = tasks::lanes(&on, &by, &project_areas.get());
            let columns = tasks::columns(&on);
            let heads = Column::ALL
                .iter()
                .map(|column| column_head(*column, columns[column.index()].len()))
                .collect_view();
            let rows = lanes
                .into_iter()
                .map(|lane| {
                    let title = lane.title.clone();
                    let folded = {
                        let title = title.clone();
                        move || collapsed.with(|c| c.contains(&title))
                    };
                    let toggle = {
                        let title = title.clone();
                        move |_| {
                            collapsed.update(|c| {
                                if !c.remove(&title) {
                                    c.insert(title.clone());
                                }
                            })
                        }
                    };
                    let cells = lane
                        .columns()
                        .into_iter()
                        .zip(Column::ALL)
                        .map(|(cards, column)| {
                            let cards = cards
                                .into_iter()
                                .map(|card| card_view(card, Some(by.clone())))
                                .collect_view();
                            view! { <div class="lane-cell" data-col=column.class()>{cards}</div> }
                        })
                        .collect_view();
                    let (folded_mark, folded_cells) = (folded.clone(), folded.clone());
                    let lane_attr = title.clone();
                    view! {
                        <div class="lane" data-lane=lane_attr>
                            <button class="lane-head" aria-expanded=move || (!folded()).to_string() on:click=toggle>
                                <span class:folded=folded_mark>{icon("down", "tertiary")}</span>
                                <span class="lane-title">{title}</span>
                                <span class="column-count">{lane.cards.len()}</span>
                            </button>
                            <div class="lane-cells" class:hidden=folded_cells>{cells}</div>
                        </div>
                    }
                })
                .collect_view();
            let foot = done_link(&cards, all_done).map(|link| {
                view! {
                    <div class="lane-heads lane-foot">
                        <div></div><div></div><div></div><div></div>{link}
                    </div>
                }
            });
            return view! {
                <div class="board lanes">
                    <div class="lane-heads">{heads}</div>
                    {rows}
                    {foot}
                </div>
            }
            .into_any();
        }
        let columns = tasks::columns(&on);
        let sections = columns
            .into_iter()
            .zip(Column::ALL)
            .map(|(cards_in, column)| {
                let count = cards_in.len();
                let list = cards_in
                    .into_iter()
                    .map(|card| card_view(card, None))
                    .collect_view();
                let more = (column == Column::Done)
                    .then(|| done_link(&cards, all_done))
                    .flatten();
                view! {
                    <section class="column" data-col=column.class() aria-label=column.title()>
                        {column_head(column, count)}
                        <div class="cards">{list}{more}</div>
                    </section>
                }
            })
            .collect_view();
        view! { <div class="board">{sections}</div> }.into_any()
    }
}

/// A card: its title, the ask of a Needs-you card, project · area, what runs, and a foot with
/// its checks, PR and tracker. `lane` drops what the lane already says.
// screen: task-card
#[component]
fn TaskCard(
    card: Card,
    lane: Option<LaneBy>,
    selected: Signal<bool>,
    act: Callback<(Card, CardAct)>,
) -> impl IntoView {
    let place = match lane {
        Some(LaneBy::Area) => None,
        Some(LaneBy::Project) => card.area.as_ref().map(|(_, name)| name.clone()),
        None => Some(card.place()),
    };
    // The hub's ask, answered on the card, in place of what the ledger says it needs.
    let pending = card.pending.clone();
    let ask = match &pending {
        Some(pending) => Some(
            view! {
                <div class="card-ask" data-pending="">
                    {if pending.approval() { icon("shield", "") } else { icon("message", "") }}
                    <span>{pending.line()}</span>
                </div>
            }
            .into_any(),
        ),
        None => card.ask.clone().map(|ask| {
            view! {
                <div class="card-ask" class:failed=ask.glyph == Glyph::Failed>
                    {glyph_icon(ask.glyph)}
                    <span>{ask.text}</span>
                </div>
            }
            .into_any()
        }),
    };
    let answers = pending.zip(use_context::<Asks>()).map(|(pending, asks)| {
        view! {
            <div class="card-answers">
                <AskAnswers asks=asks ask=pending class="quiet-button small" />
            </div>
        }
    });
    // A Needs-you card's ask says what it waits for.
    let live = card
        .live
        .clone()
        .filter(|_| card.column != Column::NeedsYou)
        .map(|live| {
            let mark = if live.checker {
                icon("shield", "checker")
            } else if live.running {
                icon("terminal", "running")
            } else {
                icon("clock", "tertiary")
            };
            view! { <div class="card-live">{mark}<span class="truncate">{live.text}</span></div> }
        });
    let intake = card.intake.clone().map(|intake| {
        view! {
            <div class="card-intake">
                {card.tracker.map(tracker_mark)}
                <span>{intake}</span>
            </div>
        }
    });
    let checks = (card.checks.total > 0).then(|| {
        let all = card.checks.passed == card.checks.total;
        view! {
            <span class="card-checks" title="Checks passed">
                {if all { icon("passed", "passed") } else { icon("shield", "") }}
                {format!("{}/{}", card.checks.passed, card.checks.total)}
            </span>
        }
    });
    let pr = card.pr.clone().map(|pr| {
        let column = match pr.state {
            PrState::Open => Column::Working,
            PrState::Ready | PrState::Merged => Column::Done,
        };
        view! {
            <span class="card-pr">{icon("pr", "")}{pr.label}{dot(column)}{pr.state.word()}</span>
        }
    });
    let from = card
        .from_message
        .then(|| view! { <span class="card-from">{icon("message", "")}"From your message"</span> });
    let mark = (card.intake.is_none())
        .then_some(card.tracker)
        .flatten()
        .map(tracker_mark);
    let start = card
        .start
        .then(|| view! { <StartButton card=card.clone() act=act small=true /> });
    let ask_card = card.clone();
    let ask_button = card
        .ask
        .as_ref()
        .filter(|_| card.pending.is_none())
        .map(|ask| {
            let label = ask.action.label();
            view! {
                <button
                    class="quiet-button small"
                    data-action="ask"
                    on:click=move |ev| {
                        ev.stop_propagation();
                        act.run((ask_card.clone(), CardAct::Ask));
                    }
                >
                    {label}
                </button>
            }
        });
    let has_foot = checks.is_some()
        || pr.is_some()
        || from.is_some()
        || mark.is_some()
        || start.is_some()
        || ask_button.is_some();
    let foot = has_foot.then(|| {
        view! {
            <div class="card-foot">
                {checks}{pr}{from}
                <span class="card-end">{mark}{start}{ask_button}</span>
            </div>
        }
    });
    let open_card = card.clone();
    let key_card = card.clone();
    view! {
        <div
            class="task-card"
            class:selected=move || selected.get()
            role="button"
            tabindex="0"
            data-card=card.key.attr()
            data-col=card.column.class()
            on:click=move |_| act.run((open_card.clone(), CardAct::Open))
            on:keydown=move |ev| {
                // Enter and the space bar on a button of the card are that button's.
                let own = ev.target().is_some_and(|target| {
                    ev.current_target().is_some_and(|card| card == target)
                });
                if own && (ev.key() == "Enter" || ev.key() == " ") {
                    ev.prevent_default();
                    act.run((key_card.clone(), CardAct::Open));
                }
            }
        >
            <div class="card-title">{card.title.clone()}</div>
            {ask}
            {place.map(|place| view! { <div class="card-place">{place}</div> })}
            {answers}
            {live}
            {intake}
            {foot}
        </div>
    }
}

/// Start on a tracker item not started. One whose tracker project feeds no herder project
/// asks first which project to run it in: on its card, Start opens its page, which asks.
// screen: task-start
#[component]
fn StartButton(
    card: Card,
    act: Callback<(Card, CardAct)>,
    small: bool,
    #[prop(optional)] projects: Option<Memo<Vec<(ProjectId, String)>>>,
) -> impl IntoView {
    let class = if small {
        "quiet-button small"
    } else {
        "primary-button"
    };
    let linked = card.project.is_some();
    let chosen = RwSignal::new(None::<ProjectId>);
    let picker = (!linked).then_some(projects).flatten().map(|projects| {
        let options = move || {
            projects
                .get()
                .into_iter()
                .map(|(id, name)| view! { <option value=id.to_string()>{name}</option> })
                .collect_view()
        };
        view! {
            <label class="project-switch">
                <span class="visually-hidden">"Run it in"</span>
                <select
                    data-action="start-project"
                    on:change=move |ev| {
                        let value = event_target_value(&ev);
                        chosen.set((!value.is_empty()).then(|| ProjectId::new(value)));
                    }
                >
                    <option value="">"Run it in…"</option>
                    {options}
                </select>
            </label>
        }
    });
    let asks = picker.is_some();
    view! {
        <span class="start">
            {picker}
            <button
                class=class
                data-action="start"
                disabled=move || asks && chosen.with(|c| c.is_none())
                on:click=move |ev| {
                    ev.stop_propagation();
                    let what = if linked || asks {
                        CardAct::Start(chosen.get_untracked())
                    } else {
                        CardAct::Open
                    };
                    act.run((card.clone(), what));
                }
            >
                "Start"
            </button>
        </span>
    }
}

/// The board on a phone: the area chips, a Needs you row, and one stage at a time.
#[component]
fn PhoneBoard(
    shown: Memo<Vec<Card>>,
    in_project: Memo<Vec<Card>>,
    project_areas: Memo<Vec<ProjectArea>>,
    area: RwSignal<Option<AreaId>>,
    stage: RwSignal<Column>,
    needs_list: RwSignal<bool>,
    all_done: RwSignal<bool>,
    act: Callback<(Card, CardAct)>,
) -> impl IntoView {
    let no_selection = Signal::stored(false);
    let card_view = move |card: Card| {
        view! { <TaskCard card=card lane=None selected=no_selection act=act /> }.into_any()
    };
    move || {
        let cards = shown.get();
        let all = all_done.get();
        let columns = tasks::columns(
            &cards
                .iter()
                .filter(|c| tasks::on_board(c, all))
                .cloned()
                .collect::<Vec<_>>(),
        );
        if needs_list.get() {
            let list = columns[0].iter().cloned().map(card_view).collect_view();
            return view! {
                <div class="phone-needs">
                    <h2>"Needs you"</h2>
                    <div class="cards">{list}</div>
                </div>
            }
            .into_any();
        }
        let needs = columns[0].len();
        let chips = (!project_areas.with(|a| a.is_empty())).then(|| {
            view! { <AreaChips in_project=in_project project_areas=project_areas area=area all="All" /> }
        });
        let segments = Column::STAGES
            .iter()
            .map(|column| {
                let column = *column;
                let n = columns[column.index()].len();
                view! {
                    <button
                        role="radio"
                        data-stage=column.class()
                        aria-checked=move || (stage.get() == column).to_string()
                        on:click=move |_| stage.set(column)
                    >
                        {column.short()}" "<span class="segment-count">{n}</span>
                    </button>
                }
            })
            .collect_view();
        let at = stage.get();
        let list = columns[at.index()]
            .iter()
            .cloned()
            .map(card_view)
            .collect_view();
        let more = (at == Column::Done)
            .then(|| done_link(&cards, all_done))
            .flatten();
        let empty = columns[at.index()]
            .is_empty()
            .then(|| view! { <p class="tasks-line">{format!("Nothing in {}.", at.short())}</p> });
        view! {
            <div class="phone-board">
                {chips}
                <button class="needs-row" data-action="needs-you" on:click=move |_| needs_list.set(true)>
                    <span>"Needs you"</span>
                    <span class="needs-badge">{needs}</span>
                    {icon("right", "tertiary")}
                </button>
                <div class="segmented stages" role="radiogroup" aria-label="Stage">{segments}</div>
                <div class="cards">{list}{empty}{more}</div>
            </div>
        }
        .into_any()
    }
}

/// What the person is writing on an open task: an answer, or why it goes back.
#[derive(Clone, Copy)]
struct Draft {
    reply: RwSignal<String>,
    send_back: RwSignal<bool>,
    sending: RwSignal<bool>,
    failed: RwSignal<Option<String>>,
}

/// A task opened: beside the board on a wide window, a page of its own on a phone.
// screen: task-page
#[component]
fn TaskPanel(
    tasks: TasksData,
    card: Card,
    draft: Draft,
    phone: bool,
    close: Callback<()>,
    act: Callback<(Card, CardAct)>,
    open_session: Callback<Opened>,
) -> impl IntoView {
    let entry = match &card.key {
        CardKey::Entry(id) => tasks.entries.with_untracked(|entries| {
            entries
                .iter()
                .flatten()
                .find(|e| e.entry_id == *id)
                .cloned()
        }),
        CardKey::Item { .. } | CardKey::Ask(_) => None,
    };
    let item = match &card.key {
        CardKey::Item { tracker, task_id } => tasks.items.with_untracked(|items| {
            items
                .iter()
                .find(|i| i.task.tracker == *tracker && i.task.task_id == *task_id)
                .cloned()
        }),
        CardKey::Entry(_) | CardKey::Ask(_) => None,
    };
    let panel_ref = NodeRef::<leptos::html::Aside>::new();
    Effect::new(move |_| {
        if let Some(panel) = panel_ref.get() {
            let _ = panel.focus();
        }
    });
    let Draft {
        reply,
        send_back,
        sending,
        failed,
    } = draft;
    let checking = card.stage == Column::Checking && entry.is_some();
    let answering = matches!(card.ask.as_ref().map(|a| &a.action), Some(Action::Answer));
    let entry_id = entry.as_ref().map(|e| e.entry_id.clone());
    let send = {
        let tasks = tasks.clone();
        move |back: bool| {
            let Some(entry_id) = entry_id.clone() else {
                return;
            };
            let text = reply.get_untracked().trim().to_owned();
            if text.is_empty() {
                failed.set(Some(if back {
                    "Say why it goes back.".to_owned()
                } else {
                    "Write an answer first.".to_owned()
                }));
                return;
            }
            sending.set(true);
            failed.set(None);
            let tasks = tasks.clone();
            let client = tasks.ctx.client.clone();
            let hub = tasks.hub.get_untracked();
            spawn_local(async move {
                let command = CommandBody::ReplyToTask {
                    entry_id,
                    text,
                    send_back: back,
                };
                match TasksData::send(client, hub, command).await {
                    Ok(CommandResult::LedgerEntry { entry }) => {
                        tasks.put_entry(entry);
                        reply.set(String::new());
                        send_back.set(false);
                    }
                    Ok(_) => failed.set(Some("The hub did not say.".to_owned())),
                    Err(why) => failed.set(Some(why)),
                }
                sending.set(false);
            });
        }
    };
    let send_again = send.clone();

    // Project, area picker, where it came from and its tracker.
    let project_name = card
        .project
        .as_ref()
        .map_or_else(|| "No project".to_owned(), |(_, name)| name.clone());
    let picker = area_picker(&tasks, &card, entry.clone());
    let came_from = entry
        .as_ref()
        .is_some_and(|e| !e.spec.from.is_empty())
        .then(|| view! { <span class="meta-part">{icon("message", "")}"From your message"</span> });
    let source = card.tracker.map(|tracker| {
        view! { <span class="meta-part">{tracker_mark(tracker)}{tasks::source_name(tracker)}</span> }
    });
    let steps = tasks::stepper(card.stage)
        .into_iter()
        .enumerate()
        .map(|(i, (column, step))| {
            let mark = match step {
                Step::Past => icon("check", ""),
                Step::Now => dot(column),
                Step::Ahead => dot(Column::ToDo),
            };
            let class = match step {
                Step::Past => "step past",
                Step::Now => "step now",
                Step::Ahead => "step ahead",
            };
            view! {
                {(i > 0).then(|| view! { <span class=if step == Step::Ahead { "step-line" } else { "step-line past" }></span> })}
                <span class=class aria-current=(step == Step::Now).then_some("step")>{mark}{column.short()}</span>
            }
        })
        .collect_view();
    let ask_line = card.ask.clone().map(|ask| {
        view! {
            <div class="panel-ask" class:failed=ask.glyph == Glyph::Failed>
                {glyph_icon(ask.glyph)}<span>{ask.text}</span>
            </div>
        }
    });
    let spec = entry.as_ref().filter(|e| !e.spec.criteria.is_empty()).map(|entry| {
        let checks = herder_client_core::check_count(entry);
        let rows = entry
            .spec
            .criteria
            .iter()
            .map(|criterion| {
                let (mark, state) = match criterion.state {
                    LedgerCriterionState::Passed => (icon("check", "passed"), "passed"),
                    LedgerCriterionState::Failed => (icon("x", "failed"), "failed"),
                    LedgerCriterionState::NeedsPerson => (icon("person", ""), "needs-person"),
                    _ if card.stage == Column::Checking => (icon("shield", "checker"), "pending"),
                    _ => (icon("pending", "tertiary"), "pending"),
                };
                view! {
                    <li class="criterion" data-state=state>
                        {mark}
                        <div>
                            <div>{criterion.text.clone()}</div>
                            {criterion.evidence.clone().map(|evidence| view! { <div class="secondary-text small">{evidence}</div> })}
                        </div>
                    </li>
                }
            })
            .collect_view();
        view! {
            <section class="panel-section">
                <h3>"Spec"<span class="section-count">{format!("{} of {} passed", checks.passed, checks.total)}</span></h3>
                <ul class="group">{rows}</ul>
                <p class="footnote">"Checked by a separate agent against the evidence, never by the agent that did the work."</p>
            </section>
        }
    });
    let answer = entry.as_ref().and_then(|e| e.spec.answer.clone()).map(|answer| {
        let links = answer
            .links
            .iter()
            .map(|link| view! { <a href=link.clone() target="_blank" rel="noopener noreferrer">{link.clone()}</a> })
            .collect_view();
        view! {
            <section class="panel-section">
                <h3>"Answer"</h3>
                <div class="group padded"><p class="answer-text">{answer.text.clone()}</p>{links}</div>
            </section>
        }
    });
    let linked = linked_rows(&tasks, &card, entry.as_ref(), item.as_ref(), open_session);
    let timeline = entry.as_ref().map(|entry| {
        let today = today();
        let rows = tasks::timeline(entry)
            .into_iter()
            .map(|(at, what)| {
                let zoned = at.to_zoned_datetime(jiff::tz::TimeZone::system());
                let when = if at >= today {
                    zoned.strftime("%H:%M").to_string()
                } else {
                    zoned.strftime("%b %-d, %H:%M").to_string()
                };
                view! {
                    <li class="timeline-row">
                        <span class="timeline-when">{when}</span>
                        <span>{what}</span>
                    </li>
                }
            })
            .collect_view();
        view! {
            <section class="panel-section" data-section="timeline">
                <h3>"Timeline"</h3>
                <ul class="group">{rows}</ul>
            </section>
        }
    });
    let projects = tasks.projects;
    let start = card.start.then(|| {
        view! { <StartButton card=card.clone() act=act small=false projects=projects /> }
    });
    let reply_box = move |back: bool| {
        let send = send_again.clone();
        view! {
            <div class="reply-box" data-reply=if back { "send-back" } else { "answer" }>
                <textarea
                    rows="3"
                    placeholder=if back { "Why it goes back" } else { "Your answer" }
                    prop:value=move || reply.get()
                    on:input=move |ev| reply.set(event_target_value(&ev))
                ></textarea>
                {move || failed.get().map(|why| view! { <p class="error small">{why}</p> })}
                <div class="reply-actions">
                    {back.then(|| view! { <button class="quiet-button" on:click=move |_| send_back.set(false)>"Cancel"</button> })}
                    <button
                        class="quiet-button"
                        data-action=if back { "send-back-confirm" } else { "send-answer" }
                        disabled=move || sending.get()
                        on:click=move |_| send(back)
                    >
                        {if back { "Send back" } else { "Send answer" }}
                    </button>
                </div>
            </div>
        }
    };
    let reply_again = reply_box.clone();
    let title = card.title.clone();
    let label = title.clone();
    view! {
        <aside
            class="task-panel"
            class:page=phone
            role="dialog"
            aria-label=label
            tabindex="-1"
            node_ref=panel_ref
            data-panel=card.key.attr()
        >
            <div class="panel-top">
                <button class="link-button" data-action="close-task" on:click=move |_| close.run(())>
                    {if phone { "‹ Tasks" } else { "Close · Esc" }}
                </button>
            </div>
            <div class="panel-head">
                <div class="panel-title">
                    <h2>{title}</h2>
                    <div class="panel-meta">
                        <span class="meta-part">{project_name}</span>
                        {picker.map(|picker| view! { <span class="tertiary">"·"</span>{picker} })}
                        {came_from.map(|c| view! { <span class="tertiary">"·"</span>{c} })}
                        {source.map(|s| view! { <span class="tertiary">"·"</span>{s} })}
                    </div>
                </div>
                {checking.then(|| view! {
                    <button class="quiet-button" data-action="send-back" on:click=move |_| send_back.set(true)>"Send back"</button>
                })}
                {start}
            </div>
            <div class="stepper">{steps}</div>
            {ask_line}
            {answering.then(|| reply_box(false))}
            <Show when=move || send_back.get()>{reply_again(true)}</Show>
            {spec}
            {answer}
            {linked}
            {timeline}
        </aside>
    }
}

/// The task's area, as a picker for a native task of a project with areas: moving it moves
/// its card to that lane.
fn area_picker(tasks: &TasksData, card: &Card, entry: Option<LedgerEntry>) -> Option<AnyView> {
    let (project_id, _) = card.project.clone()?;
    let areas: Vec<ProjectArea> = tasks.areas.with_untracked(|areas| {
        areas
            .get(&project_id)
            .map(|areas| areas.iter().filter(|a| !a.archived).cloned().collect())
            .unwrap_or_default()
    });
    if areas.is_empty() {
        return card
            .area
            .as_ref()
            .map(|(_, name)| view! { <span class="meta-part">{name.clone()}</span> }.into_any());
    }
    let Some(entry) = entry else {
        return card
            .area
            .as_ref()
            .map(|(_, name)| view! { <span class="meta-part">{name.clone()}</span> }.into_any());
    };
    let current = entry.spec.area.clone();
    let failed = RwSignal::new(None::<String>);
    let tasks = tasks.clone();
    let choose = move |ev: leptos::ev::Event| {
        let value = event_target_value(&ev);
        let area = (!value.is_empty()).then(|| AreaId::new(value));
        let (tasks, entry_id) = (tasks.clone(), entry.entry_id.clone());
        let client = tasks.ctx.client.clone();
        let hub = tasks.hub.get_untracked();
        spawn_local(async move {
            // The task is read afresh and put back unchanged but for its area, so a change
            // the agent made since the board last loaded is kept.
            let spec =
                match TasksData::send(client.clone(), hub.clone(), CommandBody::ListLedger).await {
                    Ok(CommandResult::Ledger { entries }) => entries
                        .into_iter()
                        .find(|one| one.entry_id == entry_id)
                        .map(|one| one.spec),
                    Ok(_) => None,
                    Err(why) => {
                        failed.set(Some(format!("not moved: {why}")));
                        return;
                    }
                };
            let Some(mut spec) = spec else {
                failed.set(Some(
                    "not moved: the task is no longer in your agent's list".to_owned(),
                ));
                return;
            };
            spec.area = area;
            spec.tasks = true;
            spec.checks = true;
            let command = CommandBody::PutLedgerEntry {
                entry_id: Some(entry_id),
                entry: spec,
            };
            match TasksData::send(client, hub, command).await {
                Ok(CommandResult::LedgerEntry { entry }) => tasks.put_entry(entry),
                Ok(_) => failed.set(Some("not moved".to_owned())),
                Err(why) => failed.set(Some(format!("not moved: {why}"))),
            }
        });
    };
    let options = areas
        .into_iter()
        .map(|area| {
            let chosen = current.as_ref() == Some(&area.area_id);
            view! { <option value=area.area_id.to_string() selected=chosen>{area.name}</option> }
        })
        .collect_view();
    Some(
        view! {
            <label class="area-pick">
                <span class="visually-hidden">"Area"</span>
                <select data-action="task-area" on:change=choose>
                    <option value="" selected=current.is_none()>"No area"</option>
                    {options}
                </select>
            </label>
            {move || failed.get().map(|why| view! { <span class="error small">{why}</span> })}
        }
        .into_any(),
    )
}

/// What the task is linked to: its tracker items and pages, its pull requests, its sessions
/// and its checker.
fn linked_rows(
    tasks: &TasksData,
    card: &Card,
    entry: Option<&LedgerEntry>,
    item: Option<&TrackerTask>,
    open_session: Callback<Opened>,
) -> Option<AnyView> {
    let mut rows: Vec<AnyView> = Vec::new();
    let link_row = |mark: AnyView, title: String, detail: String, url: String| {
        view! {
            <li>
                <a class="linked-row" href=url target="_blank" rel="noopener noreferrer">
                    {mark}<span class="linked-title">{title}</span>
                    <span class="secondary-text small truncate">{detail}</span>
                    {icon("out", "tertiary end")}
                </a>
            </li>
        }
        .into_any()
    };
    if let Some(item) = item {
        rows.push(link_row(
            tracker_mark(item.task.tracker),
            tracker_item_name(item.task.tracker, &item.task.task_id),
            item.tracker_project_name.clone(),
            item.task.url.clone(),
        ));
    }
    if let Some(entry) = entry {
        for one in &entry.spec.refs {
            match &one.target {
                LedgerRefTarget::Task(task) => rows.push(link_row(
                    tracker_mark(task.tracker),
                    one.title
                        .clone()
                        .unwrap_or_else(|| tracker_item_name(task.tracker, &task.task_id)),
                    match one.role {
                        LedgerRefRole::Completes => "Completes when checks pass".to_owned(),
                        LedgerRefRole::Related => "Related".to_owned(),
                    },
                    task.url.clone(),
                )),
                LedgerRefTarget::Url(url) => rows.push(link_row(
                    icon("out", ""),
                    one.title.clone().unwrap_or_else(|| url.clone()),
                    "Related".to_owned(),
                    url.clone(),
                )),
            }
        }
        let mut prs: Vec<String> = entry
            .spec
            .evidence
            .iter()
            .filter_map(|e| match e {
                LedgerEvidence::Pr { url } => Some(url.clone()),
                _ => None,
            })
            .collect();
        for url in &entry.spec.prs {
            if !prs.contains(url) {
                prs.push(url.clone());
            }
        }
        for url in prs {
            let state = card
                .pr
                .as_ref()
                .filter(|pr| pr.url == url)
                .map_or("open", |pr| pr.state.word());
            rows.push(link_row(
                icon("pr", ""),
                format!("PR {}", tasks::pr_label(&url)),
                state.to_owned(),
                url,
            ));
        }
        let places_sessions = tasks.sessions_now();
        let session_row = |session_id: herder_protocol::SessionId, host: HostId, checker: bool| {
            let found = places_sessions.get(&session_id).cloned();
            let title = match (&found, checker) {
                (_, true) => "Checker session".to_owned(),
                (Some(seen), false) => format!("Session on {}", seen.machine),
                (None, false) => "Session".to_owned(),
            };
            let detail = found.as_ref().map_or_else(
                || "not listed".to_owned(),
                |seen| fleet::status_text(seen.status).to_lowercase(),
            );
            let via = found.map_or(host, |seen| seen.via);
            let opened = Opened { via, session_id };
            view! {
                <li>
                    <button class="linked-row" data-action="open-session" on:click=move |_| open_session.run(opened.clone())>
                        {if checker { icon("shield", "checker") } else { icon("terminal", "") }}
                        <span class="linked-title">{title}</span>
                        <span class="secondary-text small">{detail}</span>
                        {icon("right", "tertiary end")}
                    </button>
                </li>
            }
            .into_any()
        };
        for session in &entry.spec.sessions {
            rows.push(session_row(
                session.session_id.clone(),
                session.host_id.clone(),
                false,
            ));
        }
        if let Some(checker) = &entry.checked_by {
            let host = entry
                .spec
                .sessions
                .first()
                .map(|s| s.host_id.clone())
                .or_else(|| tasks.hub.get_untracked());
            if let Some(host) = host {
                rows.push(session_row(checker.clone(), host, true));
            }
        }
    }
    if rows.is_empty() {
        return None;
    }
    let count = rows.len();
    Some(
        view! {
            <section class="panel-section">
                <h3>"Linked"<span class="section-count">{count}</span></h3>
                <ul class="group">{rows}</ul>
            </section>
        }
        .into_any(),
    )
}

fn tracker_item_name(tracker: Tracker, task_id: &str) -> String {
    match tracker {
        Tracker::Basecamp => "Basecamp to-do".to_owned(),
        Tracker::Jira => format!("Jira issue {task_id}"),
    }
}

impl TasksData {
    /// The fleet's sessions as they are now.
    fn sessions_now(&self) -> BTreeMap<herder_protocol::SessionId, tasks::SessionSeen> {
        self.ctx
            .machines
            .with_untracked(|machines| tasks::sessions(&fleet::places(machines)))
    }
}

/// The areas sheet: a project's areas, and an area's page.
#[component]
fn AreasSheetView(
    tasks: TasksData,
    project_id: ProjectId,
    project_name: String,
    shows: AreasSheet,
    sheet: RwSignal<Option<AreasSheet>>,
    counts: Memo<Vec<Card>>,
) -> impl IntoView {
    let owner = tasks.owner;
    let areas_signal = tasks.areas;
    let failed = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let change = {
        let tasks = tasks.clone();
        let project_id = project_id.clone();
        Callback::new(move |change: ProjectAreaChange| {
            let client = tasks.ctx.client.clone();
            let hub = tasks.hub.get_untracked();
            let project_id = project_id.clone();
            busy.set(true);
            failed.set(None);
            spawn_local(async move {
                let command = CommandBody::ChangeProjectArea { project_id, change };
                match TasksData::send(client, hub, command).await {
                    Ok(CommandResult::ProjectAreas { project_id, areas }) => {
                        areas_signal.update(|all| {
                            all.insert(project_id, areas);
                        });
                    }
                    Ok(_) => failed.set(Some("The hub did not say.".to_owned())),
                    Err(why) => failed.set(Some(why)),
                }
                busy.set(false);
            });
        })
    };
    let areas = {
        let project_id = project_id.clone();
        Memo::new(move |_| {
            areas_signal.with(|all| all.get(&project_id).cloned().unwrap_or_default())
        })
    };
    let close = move || sheet.set(None);
    let title = match &shows {
        AreasSheet::List { .. } => "Areas".to_owned(),
        AreasSheet::Area(id) => areas
            .get_untracked()
            .iter()
            .find(|a| a.area_id == *id)
            .map_or_else(|| "Area".to_owned(), |a| a.name.clone()),
    };
    let body = match shows.clone() {
        AreasSheet::List { adding } => view! {
            <AreasList project_name=project_name areas=areas counts=counts owner=owner adding=adding change=change sheet=sheet />
        }
        .into_any(),
        AreasSheet::Area(id) => view! {
            <AreaPage areas=areas area_id=id owner=owner change=change sheet=sheet />
        }
        .into_any(),
    };
    let back = matches!(shows, AreasSheet::Area(_));
    let label = title.clone();
    view! {
        <div class="sheet-backdrop" on:click=move |_| close()>
            <div
                class="sheet areas-sheet"
                data-sheet="areas"
                role="dialog"
                aria-modal="true"
                aria-label=label
                on:click=|ev| ev.stop_propagation()
                on:keydown=move |ev| {
                    if ev.key() == "Escape" {
                        ev.prevent_default();
                        ev.stop_propagation();
                        close();
                    }
                }
            >
                <header class="areas-head">
                    {back.then(|| view! {
                        <button class="link-button" data-action="areas-back" on:click=move |_| sheet.set(Some(AreasSheet::List { adding: false }))>
                            "‹ Areas"
                        </button>
                    })}
                    <h2>{title}</h2>
                    <button class="primary-button small" data-action="areas-done" on:click=move |_| close()>"Done"</button>
                </header>
                <div class="areas-body">
                    {body}
                    {move || failed.get().map(|why| view! { <p class="error small" role="alert">{why}</p> })}
                    {move || busy.get().then(|| view! { <p class="status small"><span class="spinner"></span>"Saving…"</p> })}
                </div>
            </div>
        </div>
    }
}

/// A project's areas: each with its count, reorder for owners, and Add area.
// screen: project-areas
#[component]
fn AreasList(
    project_name: String,
    areas: Memo<Vec<ProjectArea>>,
    counts: Memo<Vec<Card>>,
    owner: Memo<bool>,
    adding: bool,
    change: Callback<ProjectAreaChange>,
    sheet: RwSignal<Option<AreasSheet>>,
) -> impl IntoView {
    let adding = RwSignal::new(adding);
    let name = RwSignal::new(String::new());
    let add = move || {
        let typed = name.get_untracked().trim().to_owned();
        if typed.is_empty() {
            return;
        }
        change.run(ProjectAreaChange::Add { name: typed });
        name.set(String::new());
        adding.set(false);
    };
    let add_again = add;
    let input_ref = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| {
        if adding.get()
            && let Some(input) = input_ref.get()
        {
            let _ = input.focus();
        }
    });
    let rows = move || {
        let all = areas.get();
        let live: Vec<&ProjectArea> = all.iter().filter(|a| !a.archived).collect();
        let last = live.len().saturating_sub(1);
        let cards = counts.get();
        let mut rows: Vec<AnyView> = live
            .iter()
            .enumerate()
            .map(|(at, area)| {
                let n = cards
                    .iter()
                    .filter(|c| c.area.as_ref().is_some_and(|(id, _)| *id == area.area_id))
                    .count();
                let id = area.area_id.clone();
                let (up, down, open) = (id.clone(), id.clone(), id.clone());
                // Positions count archived areas too: move past the neighbour's place.
                let position = |of: &AreaId| {
                    all.iter()
                        .position(|a| a.area_id == *of)
                        .and_then(|p| u32::try_from(p).ok())
                        .unwrap_or(0)
                };
                let before = (at > 0).then(|| position(&live[at - 1].area_id));
                let after = (at < last).then(|| position(&live[at + 1].area_id));
                view! {
                    <li class="area-row" data-area=id.to_string()>
                        <Show when=move || owner.get()>
                            <span class="reorder">
                                <button class="icon-button" aria-label="Move up" disabled=before.is_none()
                                    on:click={
                                        let up = up.clone();
                                        move |_| if let Some(position) = before {
                                            change.run(ProjectAreaChange::Move { area_id: up.clone(), position });
                                        }
                                    }
                                ><Icon name="arrow-up" /></button>
                                <button class="icon-button" aria-label="Move down" disabled=after.is_none()
                                    on:click={
                                        let down = down.clone();
                                        move |_| if let Some(position) = after {
                                            change.run(ProjectAreaChange::Move { area_id: down.clone(), position });
                                        }
                                    }
                                ><Icon name="arrow-down" /></button>
                            </span>
                        </Show>
                        <button class="area-open" data-action="open-area" on:click=move |_| sheet.set(Some(AreasSheet::Area(open.clone())))>
                            <span class="area-name">{area.name.clone()}</span>
                            {area.default.then(|| view! { <span class="tertiary small">"default"</span> })}
                            <span class="column-count end">{n}</span>
                            {icon("right", "tertiary")}
                        </button>
                    </li>
                }
                .into_any()
            })
            .collect();
        for area in all.iter().filter(|a| a.archived) {
            let id = area.area_id.clone();
            let attr = id.to_string();
            rows.push(
                view! {
                    <li class="area-row archived" data-area=attr>
                        <button class="area-open" on:click=move |_| sheet.set(Some(AreasSheet::Area(id.clone())))>
                            <span class="area-name">{area.name.clone()}</span>
                            <span class="tertiary small end">"Archived"</span>
                            {icon("right", "tertiary")}
                        </button>
                    </li>
                }
                .into_any(),
            );
        }
        rows
    };
    view! {
        <p class="secondary-text">"Areas are the parts of a project, like Support or Bugs. Each gets its own lane on the board."</p>
        <h3 class="group-title">{project_name}</h3>
        <ul class="group areas-list">
            {rows}
            <Show when=move || owner.get()>
                <li class="area-row">
                    <Show
                        when=move || adding.get()
                        fallback=move || view! {
                            <button class="link-button add" data-action="add-area-row" on:click=move |_| adding.set(true)>
                                {icon("plus", "")}"Add area"
                            </button>
                        }
                    >
                        <form class="area-add" on:submit=move |ev| { ev.prevent_default(); add_again(); }>
                            <input
                                type="text"
                                placeholder="Area name"
                                maxlength="40"
                                node_ref=input_ref
                                prop:value=move || name.get()
                                on:input=move |ev| name.set(event_target_value(&ev))
                            />
                            <button class="quiet-button" type="submit" data-action="add-area-confirm">"Add"</button>
                        </form>
                    </Show>
                </li>
            </Show>
        </ul>
        <p class="footnote">
            {move || if owner.get() { "Lanes follow this order." } else { "Only the hub’s owners change areas." }}
        </p>
    }
}

/// An area's page: its name, Default area, the tracker places whose items go into it, and
/// Archive area.
// screen: area-page
#[component]
fn AreaPage(
    areas: Memo<Vec<ProjectArea>>,
    area_id: AreaId,
    owner: Memo<bool>,
    change: Callback<ProjectAreaChange>,
    sheet: RwSignal<Option<AreasSheet>>,
) -> impl IntoView {
    let id = area_id.clone();
    let area = Memo::new(move |_| areas.with(|all| all.iter().find(|a| a.area_id == id).cloned()));
    let default_name = Memo::new(move |_| {
        areas.with(|all| all.iter().find(|a| a.default).map(|a| a.name.clone()))
    });
    let name = RwSignal::new(area.get_untracked().map(|a| a.name).unwrap_or_default());
    let adding = RwSignal::new(false);
    let kind = RwSignal::new("basecamp_list".to_owned());
    let value = RwSignal::new(String::new());
    let rename = {
        let id = area_id.clone();
        move || {
            let typed = name.get_untracked().trim().to_owned();
            if typed.is_empty()
                || area.with_untracked(|a| a.as_ref().is_some_and(|a| a.name == typed))
            {
                return;
            }
            change.run(ProjectAreaChange::Rename {
                area_id: id.clone(),
                name: typed,
            });
        }
    };
    let rename_on_enter = rename.clone();
    let set_links = {
        let id = area_id.clone();
        move |links: Vec<AreaLink>| {
            change.run(ProjectAreaChange::SetLinks {
                area_id: id.clone(),
                links,
            })
        }
    };
    let set_links_add = set_links.clone();
    let add_link = Callback::new(move |()| {
        let typed = value.get_untracked().trim().to_owned();
        if typed.is_empty() {
            return;
        }
        let link = match kind.get_untracked().as_str() {
            "jira_component" => AreaLink::JiraComponent { name: typed },
            "jira_label" => AreaLink::JiraLabel { name: typed },
            _ => AreaLink::BasecampList { list_id: typed },
        };
        let mut links =
            area.with_untracked(|a| a.as_ref().map(|a| a.links.clone()).unwrap_or_default());
        if !links.contains(&link) {
            links.push(link);
        }
        set_links_add(links);
        value.set(String::new());
        adding.set(false);
    });
    let default_id = area_id.clone();
    let archive_id = area_id.clone();
    let restore_id = area_id.clone();
    move || {
        let Some(current) = area.get() else {
            return view! { <p class="secondary-text">"This area is gone."</p> }.into_any();
        };
        let area_name = current.name.clone();
        let links = current
            .links
            .iter()
            .cloned()
            .map(|link| {
                let (what, which) = tasks::link_words(&link);
                let set_links = set_links.clone();
                let all = current.links.clone();
                view! {
                    <li class="area-row">
                        <span class="area-name">{what}</span>
                        <span class="secondary-text end">{which}</span>
                        <Show when=move || owner.get()>
                            <button class="icon-button" aria-label="Remove" on:click={
                                let set_links = set_links.clone();
                                let all = all.clone();
                                let link = link.clone();
                                move |_| set_links(all.iter().filter(|l| **l != link).cloned().collect())
                            }><Icon name="x" /></button>
                        </Show>
                    </li>
                }
            })
            .collect_view();
        let is_default = current.default;
        let archived = current.archived;
        let default_id = default_id.clone();
        let archive_id = archive_id.clone();
        let restore_id = restore_id.clone();
        let rename = rename.clone();
        let rename_on_enter = rename_on_enter.clone();
        view! {
            <ul class="group">
                <li class="area-row">
                    <span class="field-label">"Name"</span>
                    {if owner.get() && !archived {
                        view! {
                            <input
                                class="inline-field"
                                type="text"
                                maxlength="40"
                                data-action="area-name"
                                prop:value=move || name.get()
                                on:input=move |ev| name.set(event_target_value(&ev))
                                on:blur=move |_| rename()
                                on:keydown=move |ev| if ev.key() == "Enter" { rename_on_enter(); }
                            />
                        }
                        .into_any()
                    } else {
                        view! { <span>{area_name.clone()}</span> }.into_any()
                    }}
                </li>
                <li class="area-row">
                    <label class="switch-row">
                        <span>"Default area"</span>
                        <input
                            type="checkbox"
                            role="switch"
                            data-action="default-area"
                            checked=is_default
                            disabled=!owner.get() || is_default || archived
                            on:change=move |_| change.run(ProjectAreaChange::SetDefault { area_id: default_id.clone() })
                        />
                    </label>
                </li>
            </ul>
            <p class="footnote">
                {match default_name.get() {
                    Some(default) => format!("New items that match no area go into the default area, {default}."),
                    None => "New items that match no area go into the default area.".to_owned(),
                }}
            </p>
            <p class="links-title">{format!("New items from these go into {area_name}:")}</p>
            <ul class="group">
                {links}
                <Show when=move || owner.get()>
                    <li class="area-row">
                        <Show
                            when=move || adding.get()
                            fallback=move || view! {
                                <button class="link-button add" data-action="add-link" on:click=move |_| adding.set(true)>
                                    {icon("plus", "")}"Add a list, component or label"
                                </button>
                            }
                        >
                            <form class="area-add" on:submit=move |ev| { ev.prevent_default(); add_link.run(()); }>
                                <select on:change=move |ev| kind.set(event_target_value(&ev))>
                                    <option value="basecamp_list">"Basecamp to-do list id"</option>
                                    <option value="jira_component">"Jira component"</option>
                                    <option value="jira_label">"Jira label"</option>
                                </select>
                                <input
                                    type="text"
                                    prop:value=move || value.get()
                                    on:input=move |ev| value.set(event_target_value(&ev))
                                />
                                <button class="quiet-button" type="submit" data-action="add-link-confirm">"Add"</button>
                            </form>
                        </Show>
                    </li>
                </Show>
            </ul>
            <Show when=move || owner.get()>
                {
                    let archive_id = archive_id.clone();
                    let restore_id = restore_id.clone();
                    view! {
                        <ul class="group danger-group">
                            <li class="area-row">
                                {if archived {
                                    view! {
                                        <button class="link-button" data-action="restore-area" on:click=move |_| change.run(ProjectAreaChange::Restore { area_id: restore_id.clone() })>
                                            "Restore area"
                                        </button>
                                    }
                                    .into_any()
                                } else {
                                    view! {
                                        <button class="danger-link" data-action="archive-area" on:click=move |_| {
                                            change.run(ProjectAreaChange::Archive { area_id: archive_id.clone() });
                                            sheet.set(Some(AreasSheet::List { adding: false }));
                                        }>
                                            "Archive area"
                                        </button>
                                    }
                                    .into_any()
                                }}
                            </li>
                        </ul>
                        <p class="footnote">"Its tasks move to the default area."</p>
                    }
                }
            </Show>
        }
        .into_any()
    }
}
