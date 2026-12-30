//! Tasks, as a board (`docs/specs/agent-todos.md`, Decided in P43.5; the approved v3 mockup):
//! the person's native tasks, which their agent keeps in its ledger, and the Basecamp to-dos
//! and Jira issues no task took up, in the columns **Needs you**, **To do**, **Working**,
//! **Checking** and **Done today**. A project switcher (All projects at first), No lanes /
//! Lanes, search and the View menu sit in the toolbar; with one project, an area bar of its areas filters the
//! board, and Lanes gives each area a lane; with all, each project gets one. A card opens its
//! page in a panel over the board ([`crate::task_page`]); Manage areas opens the project's
//! areas ([`crate::areas`]). [`crate::task_board`] works out what shows; this draws it.
//!
//! A native task is the agent's: the person answers it, sends it back from checking, or moves
//! it to another area, and Starts a tracker item. Nothing pushes tasks to the apps: the page
//! asks each hub with `list_ledger`, `list_tasks` and `list_project_areas` when it shows, on
//! Reload, every 30 seconds while it or a project's list shows, and after each change.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{glib, pango};
use herder_client_core::{ConnectionState, Machine};
use herder_protocol::{
    AreaId, CommandBody, CommandResult, HostId, LedgerEntry, ProjectArea, ProjectId, Role,
    SessionId, SessionStatus, TaskSection, TaskState, Tracker, TrackerTask,
};

use crate::asks::{Answers, AskId, Standing};
use crate::design::{self, Kind, Tone};
use crate::session_view::Sender;
pub use crate::task_board::HubTask;
use crate::task_board::{
    self, Action, Arrow, Board, COLUMNS, Card, CardKey, Column, HubAreas, HubEntry, LaneOf,
    SessionFacts, View,
};
use crate::trackers::OpenUrl;

/// How often the hubs are asked again while Tasks or a project's list shows.
pub const POLL: Duration = Duration::from_secs(30);

/// How many of the agent's tracker items of `project` are open: new, queued or running.
pub fn open_agent_tasks(tasks: &[HubTask], project: &ProjectId) -> usize {
    tasks
        .iter()
        .filter(|t| {
            t.task.section == TaskSection::ForTheAgent
                && t.task.project_id.as_ref() == Some(project)
                && matches!(
                    t.task.state,
                    TaskState::New | TaskState::Queued | TaskState::Running
                )
        })
        .count()
}

/// A project's count, as its button's tooltip says it: "3 agent tasks".
pub fn count_words(count: usize) -> String {
    if count == 1 {
        "1 agent task".to_owned()
    } else {
        format!("{count} agent tasks")
    }
}

/// A project's count of its open agent tasks, in its list's header: it opens Tasks filtered
/// to the project. An icon and the number, as the header has no room for the words, which are
/// its tooltip. Hidden until the project has some.
// screen: project-task-count
pub fn count_button() -> gtk::Button {
    let button = gtk::Button::builder()
        .child(
            &adw::ButtonContent::builder()
                .icon_name("checkbox-checked-symbolic")
                .build(),
        )
        .valign(gtk::Align::Center)
        .visible(false)
        .build();
    button.add_css_class("flat");
    button
}

/// Says `count` on `button`, a `count_button`.
pub fn show_count(button: &gtk::Button, count: usize) {
    if let Some(content) = button.child().and_downcast::<adw::ButtonContent>() {
        content.set_label(&count.to_string());
    }
    let words = count_words(count);
    button.set_tooltip_text(Some(&format!("Show the project’s {words}")));
    button.update_property(&[gtk::accessible::Property::Label(&words)]);
}

/// Why a command failed, in plain words: the hub's reason as a sentence after what failed.
pub fn failed(what: &str, why: &str) -> String {
    let why = why.trim();
    let mut chars = why.chars();
    let mut sentence: String = chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default();
    if !sentence.ends_with(['.', '!', '?']) {
        sentence.push('.');
    }
    format!("{what}. {sentence}")
}

/// Why a Start failed.
pub fn start_error(title: &str, why: &str) -> String {
    failed(&format!("Couldn’t start “{title}”"), why)
}

/// The hubs Tasks asks: those this device is on, connected.
pub fn hubs(machines: &[Machine]) -> Vec<&Machine> {
    machines
        .iter()
        .filter(|m| {
            crate::hub::is_hub(m) && m.role.is_some() && m.connection == ConnectionState::Connected
        })
        .collect()
}

/// Whether this device is on a hub at all, connected or not.
fn on_a_hub(machines: &[Machine]) -> bool {
    machines
        .iter()
        .any(|m| crate::hub::is_hub(m) && m.role.is_some())
}

/// Every herder project the machines list, once each, by name.
pub fn projects(machines: &[Machine]) -> Vec<(ProjectId, String)> {
    let mut projects: Vec<(ProjectId, String)> = Vec::new();
    for project in machines.iter().flat_map(|m| &m.projects) {
        if !projects.iter().any(|(id, _)| id == &project.project_id) {
            projects.push((project.project_id.clone(), project.name.clone()));
        }
    }
    projects.sort_by_key(|(_, name)| name.to_lowercase());
    projects
}

/// A tracker's small mark: its initial in a hairline square.
pub fn tracker_mark(tracker: Tracker) -> gtk::Label {
    let mark = gtk::Label::new(Some(match tracker {
        Tracker::Basecamp => "B",
        Tracker::Jira => "J",
    }));
    mark.add_css_class("tasks-tracker");
    mark.set_valign(gtk::Align::Center);
    mark.set_tooltip_text(Some(crate::trackers::name(tracker)));
    mark
}

/// Opens a session on a machine.
pub type OpenSession = Rc<dyn Fn(&HostId, &SessionId)>;

/// What the window knows of a session: its activity and PRs.
pub type Facts = Rc<dyn Fn(&HostId, &SessionId) -> Option<SessionFacts>>;

/// What was drawn last, to draw again only when it changed.
#[derive(Clone, Debug, PartialEq)]
struct Drawn {
    board: Board,
    view: View,
    open: Option<CardKey>,
    page: Option<Card>,
    /// The page's task as its hub listed it, which shows more than its card.
    page_source: Option<(Option<LedgerEntry>, Option<TrackerTask>)>,
    starting: Vec<CardKey>,
    refusal: Option<String>,
    errors: Vec<String>,
    mode: Mode,
    projects: Vec<(ProjectId, String)>,
    chips: Vec<(Option<AreaId>, String, usize)>,
    owner: bool,
    /// Where the answer to each ask on the board stands.
    standing: Vec<(AskId, Standing)>,
    /// The to-dos from unlinked Basecamp projects show.
    unlinked: bool,
}

/// What the page shows in place of the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    NoHub,
    Offline,
    Loading,
    Empty,
    Board,
}

#[derive(Default)]
struct State {
    machines: Vec<Machine>,
    sender: Option<Sender>,
    open_url: Option<OpenUrl>,
    open_session: Option<OpenSession>,
    facts: Option<Facts>,
    /// Told when the tasks change, for the projects' counts.
    changed: Option<Rc<dyn Fn()>>,
    /// What each hub last answered, in the machines' order.
    ledger: Vec<(HostId, Result<Vec<LedgerEntry>, String>)>,
    items: Vec<(HostId, Result<Vec<TrackerTask>, String>)>,
    areas: Vec<HubAreas>,
    view: View,
    /// Lanes on or off, per project (`None`: All projects), as last chosen.
    lanes: HashMap<Option<ProjectId>, bool>,
    /// Show the to-dos from Basecamp projects that feed no herder project.
    unlinked: bool,
    /// Where that choice is kept; `None` keeps it only while the app runs.
    kept: Option<PathBuf>,
    /// The card whose page shows.
    open: Option<CardKey>,
    starting: Vec<CardKey>,
    /// Why the last action was refused, in plain words.
    refusal: Option<String>,
    cards: Vec<Card>,
    drawn: Option<Drawn>,
    /// Set while the toolbar's widgets are set from the state, not by the person.
    syncing: bool,
    /// Sends the answers to the asks on the board.
    answers: Answers,
    /// Each card on the board, kept from one drawing to the next so a card that moves is the
    /// same widget in its new place.
    slots: HashMap<CardKey, Slot>,
    /// Where each card was drawn last, and the view it was drawn in.
    places: HashMap<CardKey, Place>,
    placed_in: Option<View>,
}

/// A card on the board: its box, in a revealer that slides it open where it arrives.
#[derive(Clone)]
struct Slot {
    revealer: gtk::Revealer,
    body: gtk::Box,
}

/// Where a card was drawn: its lane, its column, its place in that cell and its height.
#[derive(Clone)]
struct Place {
    lane: LaneOf,
    column: usize,
    at: usize,
    height: i32,
}

/// How long a card takes to open in its new place and to close the gap in its old one.
const MOVE_MS: u32 = 350;

/// The Tasks board. Cheap to clone.
// screen: tasks
#[derive(Clone)]
pub struct TasksPage {
    root: adw::ToolbarView,
    counts: gtk::Box,
    projects: gtk::DropDown,
    no_lanes: gtk::ToggleButton,
    lanes: gtk::ToggleButton,
    unlinked: gtk::CheckButton,
    search: gtk::SearchEntry,
    area_bar: gtk::Box,
    above: gtk::Box,
    board: gtk::Box,
    content: gtk::Stack,
    panel: gtk::Box,
    state: Rc<RefCell<State>>,
}

impl Default for TasksPage {
    fn default() -> Self {
        Self::new()
    }
}

impl TasksPage {
    pub fn new() -> Self {
        let title = gtk::Label::builder().label("Tasks").xalign(0.0).build();
        title.add_css_class("page-title");
        let counts = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let titles = gtk::Box::new(gtk::Orientation::Vertical, 0);
        titles.set_valign(gtk::Align::Center);
        titles.append(&title);
        titles.append(&counts);
        let projects = gtk::DropDown::from_strings(&["All projects"]);
        projects.set_tooltip_text(Some("Project"));
        projects.update_property(&[gtk::accessible::Property::Label("Project")]);
        let no_lanes = gtk::ToggleButton::with_label("No lanes");
        let lanes = gtk::ToggleButton::with_label("Lanes");
        lanes.set_group(Some(&no_lanes));
        no_lanes.set_active(true);
        let segmented = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        segmented.add_css_class("linked");
        segmented.add_css_class("tasks-lanes");
        segmented.set_valign(gtk::Align::Center);
        segmented.append(&no_lanes);
        segmented.append(&lanes);
        let search = gtk::SearchEntry::builder()
            .placeholder_text("Search")
            .width_chars(16)
            .valign(gtk::Align::Center)
            .build();
        let reload = design::icon_button("view-refresh-symbolic", "Reload");
        // The View menu: what else the board shows (Decided in P43.9).
        let unlinked = gtk::CheckButton::with_label("Show to-dos from unlinked Basecamp projects");
        let view_menu = gtk::Box::new(gtk::Orientation::Vertical, 0);
        view_menu.set_margin_top(6);
        view_menu.set_margin_bottom(6);
        view_menu.set_margin_start(6);
        view_menu.set_margin_end(6);
        view_menu.append(&unlinked);
        let view = gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .tooltip_text("View")
            .valign(gtk::Align::Center)
            .popover(&gtk::Popover::builder().child(&view_menu).build())
            .build();
        view.add_css_class("flat");
        view.update_property(&[gtk::accessible::Property::Label("View")]);
        let header = adw::HeaderBar::builder()
            .show_title(false)
            .show_start_title_buttons(false)
            .build();
        header.pack_start(&titles);
        header.pack_end(&view);
        header.pack_end(&reload);
        header.pack_end(&search);
        header.pack_end(&segmented);
        header.pack_end(&projects);
        let area_bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        area_bar.add_css_class("tasks-area-bar");
        area_bar.set_visible(false);
        let above = gtk::Box::new(gtk::Orientation::Vertical, 6);
        above.set_margin_start(16);
        above.set_margin_end(16);
        let board = gtk::Box::new(gtk::Orientation::Vertical, 0);
        board.add_css_class("tasks-board");
        let column = gtk::Box::new(gtk::Orientation::Vertical, 6);
        column.append(&above);
        column.append(&board);
        let scroller = gtk::ScrolledWindow::builder()
            .vexpand(true)
            .hexpand(true)
            .child(&column)
            .build();
        let content = gtk::Stack::new();
        content.add_named(&scroller, Some("board"));
        let status = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.add_named(&status, Some("status"));
        let panel = gtk::Box::new(gtk::Orientation::Vertical, 0);
        panel.add_css_class("tasks-panel");
        panel.set_halign(gtk::Align::End);
        panel.set_width_request(560);
        panel.set_visible(false);
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&content));
        overlay.add_overlay(&panel);
        let root = adw::ToolbarView::new();
        root.add_top_bar(&header);
        root.add_top_bar(&area_bar);
        root.set_content(Some(&overlay));
        let page = Self {
            root,
            counts,
            projects,
            no_lanes,
            lanes,
            unlinked,
            search,
            area_bar,
            above,
            board,
            content,
            panel,
            state: Rc::default(),
        };
        page.search.set_key_capture_widget(Some(&page.root));
        let reloaded = page.clone();
        reload.connect_clicked(move |_| reloaded.refresh());
        let picked = page.clone();
        page.projects.connect_selected_notify(move |dropdown| {
            if picked.state.borrow().syncing {
                return;
            }
            let at = dropdown.selected() as usize;
            let project = at
                .checked_sub(1)
                .and_then(|at| {
                    projects_of(&picked.state.borrow().machines)
                        .get(at)
                        .cloned()
                })
                .map(|(id, _)| id);
            picked.filter(project);
        });
        let laned = page.clone();
        page.lanes.connect_toggled(move |button| {
            if laned.state.borrow().syncing {
                return;
            }
            laned.set_lanes(button.is_active());
        });
        // The app keeps the choice beside its other settings; a test keeps it in memory.
        if !cfg!(test) {
            page.keep_in(glib::user_config_dir().join("herder-gtk").join("tasks.ini"));
        }
        let shown = page.clone();
        page.unlinked.connect_toggled(move |check| {
            if shown.state.borrow().syncing {
                return;
            }
            shown.set_unlinked(check.is_active());
        });
        let searched = page.clone();
        page.search.connect_search_changed(move |entry| {
            searched.state.borrow_mut().view.query = entry.text().to_string();
            searched.redraw();
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let keyed = page.clone();
        keys.connect_key_pressed(move |_, key, _, modifiers| keyed.key(key, modifiers));
        page.root.add_controller(keys);
        page.redraw();
        page
    }

    pub fn widget(&self) -> &adw::ToolbarView {
        &self.root
    }

    pub fn set_sender(&self, sender: Sender) {
        self.state.borrow_mut().sender = Some(sender);
    }

    pub fn set_open_session(&self, open: OpenSession) {
        self.state.borrow_mut().open_session = Some(open);
    }

    pub fn set_facts(&self, facts: Facts) {
        self.state.borrow_mut().facts = Some(facts);
    }

    /// What answers the asks on the board; the board redraws as their answers go.
    pub fn set_answers(&self, answers: Answers) {
        let page = self.clone();
        answers.connect_changed(Rc::new(move || page.redraw()));
        self.state.borrow_mut().answers = answers;
    }

    #[cfg(test)]
    pub fn set_open_url(&self, open: OpenUrl) {
        self.state.borrow_mut().open_url = Some(open);
    }

    pub fn set_changed(&self, changed: Rc<dyn Fn()>) {
        self.state.borrow_mut().changed = Some(changed);
    }

    /// Takes the machines; whether the hubs to ask changed.
    pub fn show(&self, machines: &[Machine]) -> bool {
        let before: Vec<HostId> = hubs(&self.state.borrow().machines)
            .iter()
            .map(|m| m.host_id.clone())
            .collect();
        self.state.borrow_mut().machines = machines.to_vec();
        let now: Vec<HostId> = hubs(machines).iter().map(|m| m.host_id.clone()).collect();
        if before != now {
            let mut state = self.state.borrow_mut();
            state.ledger.retain(|(hub, _)| now.contains(hub));
            state.items.retain(|(hub, _)| now.contains(hub));
            state.areas.retain(|list| now.contains(&list.hub));
        }
        self.redraw();
        before != now
    }

    /// The sessions changed: their activity shows on the cards.
    pub fn sessions_changed(&self) {
        if self.root.is_mapped() {
            self.redraw();
        }
    }

    /// Shows the project `only`, or every project.
    pub fn filter(&self, only: Option<ProjectId>) {
        {
            let mut state = self.state.borrow_mut();
            let lanes = state.lanes.get(&only).copied().unwrap_or(only.is_some());
            state.view.project = only;
            state.view.area = None;
            state.view.lanes = lanes;
        }
        self.redraw();
        self.ask_areas();
    }

    fn set_lanes(&self, lanes: bool) {
        {
            let mut state = self.state.borrow_mut();
            let project = state.view.project.clone();
            state.lanes.insert(project, lanes);
            state.view.lanes = lanes;
        }
        self.redraw();
    }

    /// Keeps "Show to-dos from unlinked Basecamp projects" in `file`, and reads it from there.
    pub fn keep_in(&self, file: PathBuf) {
        let keys = glib::KeyFile::new();
        // None is kept yet, on the first launch.
        let on = keys.load_from_file(&file, glib::KeyFileFlags::NONE).is_ok()
            && keys.boolean("tasks", "unlinked-basecamp").unwrap_or(false);
        {
            let mut state = self.state.borrow_mut();
            state.unlinked = on;
            state.kept = Some(file);
        }
        self.redraw();
    }

    /// Shows the to-dos from Basecamp projects that feed no herder project, or hides them, and
    /// keeps the choice on this device.
    pub fn set_unlinked(&self, on: bool) {
        let file = {
            let mut state = self.state.borrow_mut();
            state.unlinked = on;
            state.kept.clone()
        };
        if let Some(file) = file {
            let keys = glib::KeyFile::new();
            // Keep whatever else the file holds; none on the first save.
            let _ = keys.load_from_file(&file, glib::KeyFileFlags::KEEP_COMMENTS);
            keys.set_boolean("tasks", "unlinked-basecamp", on);
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            // A failure only forgets it at the next launch.
            let _ = keys.save_to_file(&file);
        }
        self.redraw();
    }

    /// Shows only `area` of the shown project, or all its areas.
    pub fn pick_area(&self, area: Option<AreaId>) {
        self.state.borrow_mut().view.area = area;
        self.redraw();
    }

    /// Every tracker item the hubs last listed.
    pub fn tasks(&self) -> Vec<HubTask> {
        listed(&self.state.borrow().items)
            .into_iter()
            .map(|(hub, task)| HubTask { hub, task })
            .collect()
    }

    /// Asks each hub for its native tasks, its tracker items and the projects' areas.
    pub fn refresh(&self) {
        let (sender, hubs): (Option<Sender>, Vec<HostId>) = {
            let state = self.state.borrow();
            (
                state.sender.clone(),
                hubs(&state.machines)
                    .iter()
                    .map(|m| m.host_id.clone())
                    .collect(),
            )
        };
        let Some(sender) = sender else {
            return;
        };
        for hub in hubs {
            let ledger = sender(hub.clone(), CommandBody::ListLedger);
            let page = self.clone();
            let from = hub.clone();
            glib::spawn_future_local(async move {
                let read = match ledger.await {
                    Ok(CommandResult::Ledger { entries }) => Ok(entries),
                    Ok(_) => Err("the hub did not list its tasks".to_owned()),
                    // A hub too old for native tasks has none.
                    Err(why) if why == crate::app::NEWER_HERDER => Ok(Vec::new()),
                    Err(why) => Err(why),
                };
                page.took(from, |state| &mut state.ledger, read);
            });
            let reply = sender(hub.clone(), CommandBody::ListTasks);
            let page = self.clone();
            glib::spawn_future_local(async move {
                let read = match reply.await {
                    Ok(CommandResult::Tasks { tasks }) => Ok(tasks),
                    Ok(_) => Err("the hub did not list its tasks".to_owned()),
                    // A hub too old for tasks has none.
                    Err(why) if why == crate::app::NEWER_HERDER => Ok(Vec::new()),
                    Err(why) => Err(why),
                };
                page.took(hub, |state| &mut state.items, read);
            });
        }
        self.ask_areas();
    }

    /// Asks each hub for every project's areas.
    fn ask_areas(&self) {
        let (sender, hubs, projects) = {
            let state = self.state.borrow();
            (
                state.sender.clone(),
                hubs(&state.machines)
                    .iter()
                    .map(|m| m.host_id.clone())
                    .collect::<Vec<_>>(),
                projects(&state.machines),
            )
        };
        let Some(sender) = sender else {
            return;
        };
        for hub in hubs {
            for (project, _) in &projects {
                let reply = sender(
                    hub.clone(),
                    CommandBody::ListProjectAreas {
                        project_id: project.clone(),
                    },
                );
                let (page, hub) = (self.clone(), hub.clone());
                glib::spawn_future_local(async move {
                    // A hub too old for areas, or one that failed, keeps what it listed.
                    if let Ok(CommandResult::ProjectAreas { project_id, areas }) = reply.await {
                        page.took_areas(hub, project_id, areas);
                    }
                });
            }
        }
    }

    fn took_areas(&self, hub: HostId, project: ProjectId, areas: Vec<ProjectArea>) {
        {
            let mut state = self.state.borrow_mut();
            let list = HubAreas {
                hub: hub.clone(),
                project: project.clone(),
                areas,
            };
            match state
                .areas
                .iter_mut()
                .find(|l| l.hub == hub && l.project == project)
            {
                Some(old) if *old == list => return,
                Some(old) => *old = list,
                None => state.areas.push(list),
            }
        }
        self.redraw();
    }

    /// Takes what `hub` answered into the list `list` picks; a failure to ask again keeps what
    /// it listed before.
    fn took<T: PartialEq>(
        &self,
        hub: HostId,
        list: impl Fn(&mut State) -> &mut Vec<(HostId, Result<T, String>)>,
        read: Result<T, String>,
    ) {
        let changed = {
            let mut state = self.state.borrow_mut();
            let order: Vec<HostId> = hubs(&state.machines)
                .iter()
                .map(|m| m.host_id.clone())
                .collect();
            if !order.contains(&hub) {
                return;
            }
            let list = list(&mut state);
            match list.iter_mut().find(|(h, _)| *h == hub) {
                Some((_, Ok(_))) if read.is_err() => false,
                Some((_, old)) if *old == read => false,
                Some((_, old)) => {
                    *old = read;
                    true
                }
                None => {
                    list.push((hub, read));
                    list.sort_by_key(|(h, _)| order.iter().position(|o| o == h));
                    true
                }
            }
        };
        if changed {
            self.redraw();
            let changed = self.state.borrow().changed.clone();
            if let Some(changed) = changed {
                changed();
            }
        }
    }

    fn open_url(&self, url: &str) {
        let open = self.state.borrow().open_url.clone();
        match open {
            Some(open) => open(url),
            None => {
                let window = self.root.root().and_downcast::<gtk::Window>();
                gtk::UriLauncher::new(url).launch(
                    window.as_ref(),
                    gtk::gio::Cancellable::NONE,
                    |_| {},
                );
            }
        }
    }

    fn open_session(&self, host: &HostId, session: &SessionId) {
        let open = self.state.borrow().open_session.clone();
        if let Some(open) = open {
            open(host, session);
        }
    }

    /// Opens `key`'s page over the board; an ask with no task opens its session.
    pub fn open(&self, key: Option<CardKey>) {
        if let Some(CardKey::Ask(_)) = &key {
            let ask = key.as_ref().and_then(|key| self.card(key)?.pending);
            if let Some(ask) = ask {
                let answers = self.state.borrow().answers.clone();
                answers.open(&ask);
            }
            return;
        }
        self.state.borrow_mut().open = key;
        self.redraw();
    }

    /// The card whose page shows.
    pub fn opened(&self) -> Option<CardKey> {
        self.state.borrow().open.clone()
    }

    /// Takes `entries` as `hub`'s list of native tasks, as if it had just answered.
    #[cfg(test)]
    pub fn took_ledger_for_test(&self, hub: HostId, entries: Vec<LedgerEntry>) {
        self.took(hub, |state| &mut state.ledger, Ok(entries));
    }

    /// Presses `key` on the page, as the keyboard does.
    #[cfg(test)]
    pub fn press_for_test(&self, key: gtk::gdk::Key) {
        self.key(key, gtk::gdk::ModifierType::empty());
    }

    fn key(&self, key: gtk::gdk::Key, modifiers: gtk::gdk::ModifierType) -> glib::Propagation {
        use gtk::gdk::Key;
        if modifiers.contains(gtk::gdk::ModifierType::CONTROL_MASK) && key == Key::f {
            self.search.grab_focus();
            return glib::Propagation::Stop;
        }
        let Some(open) = self.opened() else {
            return glib::Propagation::Proceed;
        };
        // Arrows in a text field or a pop-up move in it, not between cards.
        let typing = self
            .root
            .root()
            .and_then(|root| root.focus())
            .is_some_and(|focus| {
                focus.is::<gtk::Text>() || focus.ancestor(gtk::DropDown::static_type()).is_some()
            });
        let arrow = match key {
            Key::Escape => {
                self.open(None);
                return glib::Propagation::Stop;
            }
            Key::Up if !typing => Arrow::Up,
            Key::Down if !typing => Arrow::Down,
            Key::Left if !typing => Arrow::Left,
            Key::Right if !typing => Arrow::Right,
            _ => return glib::Propagation::Proceed,
        };
        self.step(&open, arrow);
        glib::Propagation::Stop
    }

    /// Moves the open page to the next card that way.
    pub fn step(&self, from: &CardKey, arrow: Arrow) {
        let next = {
            let state = self.state.borrow();
            state.drawn.as_ref().and_then(|drawn| {
                task_board::step(&task_board::columns_in_order(&drawn.board), from, arrow)
            })
        };
        if let Some(next) = next {
            self.open(Some(next));
        }
    }

    /// Sends `command` to `hub`; a refusal shows over the board, saying what failed.
    fn send(
        &self,
        hub: HostId,
        command: CommandBody,
        what: String,
        done: impl FnOnce(&Self, CommandResult) + 'static,
    ) {
        let Some(sender) = self.state.borrow().sender.clone() else {
            return;
        };
        let reply = sender(hub, command);
        let page = self.clone();
        glib::spawn_future_local(async move {
            match reply.await {
                Ok(result) => {
                    page.state.borrow_mut().refusal = None;
                    done(&page, result);
                }
                Err(why) => page.state.borrow_mut().refusal = Some(failed(&what, &why)),
            }
            page.redraw();
            page.refresh();
        });
    }

    /// Starts the tracker item `key`, in `project` when it feeds none.
    fn start(&self, key: &CardKey, project: Option<ProjectId>) {
        let CardKey::Item {
            hub,
            tracker,
            task_id,
        } = key
        else {
            return;
        };
        let title = self.card(key).map(|c| c.title).unwrap_or_default();
        self.state.borrow_mut().starting.push(key.clone());
        self.redraw();
        let key = key.clone();
        let Some(sender) = self.state.borrow().sender.clone() else {
            return;
        };
        let reply = sender(
            hub.clone(),
            CommandBody::StartTask {
                tracker: *tracker,
                task_id: task_id.clone(),
                project_id: project,
            },
        );
        let page = self.clone();
        glib::spawn_future_local(async move {
            let answer = reply.await;
            {
                let mut state = page.state.borrow_mut();
                state.starting.retain(|k| *k != key);
                state.refusal = answer.as_ref().err().map(|why| start_error(&title, why));
            }
            page.redraw();
            page.refresh();
        });
    }

    /// Asks for a reply to the task `key`, and sends it: an answer, or why it goes back.
    fn reply(&self, key: &CardKey, send_back: bool) {
        let CardKey::Entry { hub, entry_id } = key else {
            return;
        };
        let card = self.card(key);
        let (heading, body, label) = if send_back {
            (
                "Send back",
                "Tell the agent what is wrong. The task goes back to Working, and its checks run again once it is done.",
                "Send back",
            )
        } else {
            (
                "Answer",
                card.as_ref()
                    .and_then(|c| c.ask.as_ref())
                    .map_or("", |a| a.text.as_str()),
                "Send",
            )
        };
        let dialog = adw::AlertDialog::new(Some(heading), Some(body));
        dialog.add_response("cancel", "Cancel");
        dialog.add_response("send", label);
        dialog.set_response_appearance("send", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("send"));
        dialog.set_close_response("cancel");
        dialog.set_response_enabled("send", false);
        let text = gtk::TextView::builder()
            .wrap_mode(gtk::WrapMode::WordChar)
            .accepts_tab(false)
            .height_request(80)
            .top_margin(8)
            .bottom_margin(8)
            .left_margin(8)
            .right_margin(8)
            .build();
        text.add_css_class("card");
        text.update_property(&[gtk::accessible::Property::Label(if send_back {
            "Why it goes back"
        } else {
            "Your answer"
        })]);
        let enabling = dialog.clone();
        text.buffer().connect_changed(move |buffer| {
            let typed = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
            enabling.set_response_enabled("send", !typed.trim().is_empty());
        });
        dialog.set_extra_child(Some(&text));
        let (page, hub, entry_id) = (self.clone(), hub.clone(), entry_id.clone());
        let title = card.map(|c| c.title).unwrap_or_default();
        dialog.connect_response(None, move |_, response| {
            if response != "send" {
                return;
            }
            let buffer = text.buffer();
            let typed = buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), false)
                .trim()
                .to_owned();
            if typed.is_empty() {
                return;
            }
            let what = if send_back {
                format!("Couldn’t send “{title}” back")
            } else {
                format!("Couldn’t answer “{title}”")
            };
            page.send(
                hub.clone(),
                CommandBody::ReplyToTask {
                    entry_id: entry_id.clone(),
                    text: typed,
                    send_back,
                },
                what,
                |_, _| {},
            );
        });
        dialog.present(Some(&self.root));
    }

    /// Moves the native task `key` to `area`: its spec as the hub has it now, with that area.
    fn set_area(&self, key: &CardKey, area: AreaId) {
        let CardKey::Entry { hub, entry_id } = key else {
            return;
        };
        let Some(sender) = self.state.borrow().sender.clone() else {
            return;
        };
        let title = self.card(key).map(|c| c.title).unwrap_or_default();
        // Read afresh, so a change the agent just made is not put back.
        let listed = sender(hub.clone(), CommandBody::ListLedger);
        let (page, hub, entry_id) = (self.clone(), hub.clone(), entry_id.clone());
        glib::spawn_future_local(async move {
            let what = format!("Couldn’t move “{title}”");
            let entry = match listed.await {
                Ok(CommandResult::Ledger { entries }) => {
                    entries.into_iter().find(|e| e.entry_id == entry_id)
                }
                Ok(_) => None,
                Err(why) => {
                    page.state.borrow_mut().refusal = Some(failed(&what, &why));
                    page.redraw();
                    return;
                }
            };
            let Some(entry) = entry else {
                page.state.borrow_mut().refusal =
                    Some(failed(&what, "the task is no longer in your agent's list"));
                page.redraw();
                return;
            };
            let mut spec = entry.spec;
            spec.area = Some(area);
            spec.tasks = true;
            spec.checks = true;
            page.send(
                hub,
                CommandBody::PutLedgerEntry {
                    entry_id: Some(entry_id),
                    entry: spec,
                },
                what,
                |_, _| {},
            );
        });
    }

    /// Opens the shown project's areas; with `add`, at its Add area page.
    pub fn manage_areas(&self, add: bool) -> Option<crate::areas::AreasSheet> {
        let (hub, project, name, owner, areas, counts, sender) = {
            let state = self.state.borrow();
            let project = state.view.project.clone()?;
            let (hub, owner) = areas_hub(&state.machines, &state.areas, &project)?;
            let areas = state
                .areas
                .iter()
                .find(|l| l.hub == hub && l.project == project)
                .map(|l| l.areas.clone())
                .unwrap_or_default();
            let live: Vec<&ProjectArea> = areas.iter().filter(|a| !a.archived).collect();
            let (_, each) =
                task_board::area_counts(&state.cards, &project, &live, task_board::today());
            let counts: HashMap<AreaId, usize> =
                live.iter().map(|a| a.area_id.clone()).zip(each).collect();
            let name = task_board::project_name(&Some(project.clone()), &projects(&state.machines));
            (
                hub,
                project,
                name,
                owner,
                areas,
                counts,
                state.sender.clone()?,
            )
        };
        let page = self.clone();
        let from = hub.clone();
        let sheet = crate::areas::AreasSheet::new(
            hub,
            project,
            name,
            owner,
            areas,
            counts,
            sender,
            Rc::new(move |project, areas| {
                page.took_areas(from.clone(), project.clone(), areas);
                page.refresh();
            }),
        );
        sheet.present(&self.root);
        if add && owner {
            sheet.add_area();
        }
        Some(sheet)
    }

    /// The card `key`, as last worked out.
    fn card(&self, key: &CardKey) -> Option<Card> {
        self.state
            .borrow()
            .cards
            .iter()
            .find(|c| &c.key == key)
            .cloned()
    }

    fn redraw(&self) {
        let (drawn, entries, items) = {
            let mut state = self.state.borrow_mut();
            let machines = state.machines.clone();
            let projects = projects(&machines);
            let entries: Vec<HubEntry> = listed(&state.ledger)
                .into_iter()
                .map(|(hub, entry)| HubEntry { hub, entry })
                .collect();
            let items: Vec<HubTask> = listed(&state.items)
                .into_iter()
                .map(|(hub, task)| HubTask { hub, task })
                .collect();
            let facts = state.facts.clone();
            let no_facts = |_: &HostId, _: &SessionId| None;
            let facts: &dyn Fn(&HostId, &SessionId) -> Option<SessionFacts> = match &facts {
                Some(facts) => facts.as_ref(),
                None => &no_facts,
            };
            let today = task_board::today();
            let asks = crate::asks::all(&machines);
            let cards = task_board::cards(&task_board::Sources {
                entries: &entries,
                items: &items,
                areas: &state.areas,
                machines: &machines,
                facts,
                asks: &asks,
                unlinked: state.unlinked,
            });
            let standing: Vec<(AskId, Standing)> = asks
                .iter()
                .map(|ask| (ask.id(), state.answers.standing(&ask.id())))
                .collect();
            // A project gone from the machines shows all of them again.
            if let Some(project) = &state.view.project
                && !projects.iter().any(|(id, _)| id == project)
            {
                state.view.project = None;
                state.view.area = None;
            }
            let board = task_board::board(&cards, &state.view, &state.areas, &projects, today);
            let errors: Vec<String> = state
                .ledger
                .iter()
                .filter_map(|(hub, read)| read.as_ref().err().map(|why| (hub, why)))
                .chain(
                    state
                        .items
                        .iter()
                        .filter_map(|(hub, read)| read.as_ref().err().map(|why| (hub, why))),
                )
                .map(|(hub, why)| {
                    let name = machines
                        .iter()
                        .find(|m| &m.host_id == hub)
                        .map_or_else(|| hub.to_string(), |m| m.name.clone());
                    failed(&format!("Couldn’t list the tasks on {name}"), why)
                })
                .collect();
            let mode = if !on_a_hub(&machines) {
                Mode::NoHub
            } else if hubs(&machines).is_empty() {
                Mode::Offline
            } else if state.ledger.is_empty() && state.items.is_empty() && asks.is_empty() {
                Mode::Loading
            } else if cards.is_empty() {
                Mode::Empty
            } else {
                Mode::Board
            };
            let (chips, owner) = match &state.view.project {
                Some(project) => {
                    let areas = task_board::project_areas(&state.areas, project);
                    let (all, each) = task_board::area_counts(&cards, project, &areas, today);
                    let mut chips = vec![(None, "All areas".to_owned(), all)];
                    chips.extend(
                        areas
                            .iter()
                            .zip(each)
                            .map(|(a, n)| (Some(a.area_id.clone()), a.name.clone(), n)),
                    );
                    let owner =
                        areas_hub(&machines, &state.areas, project).is_some_and(|(_, owner)| owner);
                    (chips, owner)
                }
                None => (Vec::new(), false),
            };
            // A page whose card went away closes.
            if let Some(open) = &state.open
                && !cards.iter().any(|c| &c.key == open)
            {
                state.open = None;
            }
            let page = state
                .open
                .as_ref()
                .and_then(|open| cards.iter().find(|c| &c.key == open).cloned());
            let page_source = state.open.as_ref().map(|open| match open {
                CardKey::Entry { hub, entry_id } => (
                    entries
                        .iter()
                        .find(|e| &e.hub == hub && &e.entry.entry_id == entry_id)
                        .map(|e| e.entry.clone()),
                    None,
                ),
                CardKey::Ask(_) => (None, None),
                CardKey::Item {
                    hub,
                    tracker,
                    task_id,
                } => (
                    None,
                    items
                        .iter()
                        .find(|t| {
                            &t.hub == hub
                                && t.task.task.tracker == *tracker
                                && &t.task.task.task_id == task_id
                        })
                        .map(|t| t.task.clone()),
                ),
            });
            state.cards = cards;
            let drawn = Drawn {
                board,
                view: state.view.clone(),
                open: state.open.clone(),
                page,
                page_source,
                starting: state.starting.clone(),
                refusal: state.refusal.clone(),
                errors,
                mode,
                projects,
                chips,
                owner,
                standing,
                unlinked: state.unlinked,
            };
            if state.drawn.as_ref() == Some(&drawn) {
                return;
            }
            state.drawn = Some(drawn.clone());
            (drawn, entries, items)
        };
        self.draw_toolbar(&drawn);
        self.draw_board(&drawn);
        self.draw_panel(&drawn, &entries, &items);
    }

    fn draw_toolbar(&self, drawn: &Drawn) {
        self.state.borrow_mut().syncing = true;
        while let Some(child) = self.counts.first_child() {
            self.counts.remove(&child);
        }
        if drawn.mode == Mode::Board {
            for (dot, words) in task_board::counts_words(&drawn.board.counts) {
                self.counts.append(&design::status(&words, Tone::Neutral));
                if let Some(mark) = self.counts.last_child().and_then(|c| c.first_child()) {
                    mark.remove_css_class("neutral");
                    mark.add_css_class(dot);
                }
            }
        }
        let mut names = vec!["All projects".to_owned()];
        names.extend(drawn.projects.iter().map(|(_, name)| name.clone()));
        let model = gtk::StringList::new(&names.iter().map(String::as_str).collect::<Vec<_>>());
        let at = drawn
            .view
            .project
            .as_ref()
            .and_then(|p| drawn.projects.iter().position(|(id, _)| id == p))
            .map_or(0, |at| at + 1);
        let same = self.projects.model().is_some_and(|old| {
            old.n_items() as usize == names.len()
                && (0..old.n_items()).all(|i| {
                    old.item(i)
                        .and_downcast::<gtk::StringObject>()
                        .is_some_and(|s| s.string() == names[i as usize])
                })
        });
        if !same {
            self.projects.set_model(Some(&model));
        }
        self.projects.set_selected(u32::try_from(at).unwrap_or(0));
        self.lanes.set_active(drawn.view.lanes);
        self.no_lanes.set_active(!drawn.view.lanes);
        self.unlinked.set_active(drawn.unlinked);
        self.state.borrow_mut().syncing = false;

        while let Some(child) = self.area_bar.first_child() {
            self.area_bar.remove(&child);
        }
        self.area_bar
            .set_visible(drawn.view.project.is_some() && drawn.mode != Mode::NoHub);
        if drawn.view.project.is_none() {
            return;
        }
        let icon = gtk::Image::from_icon_name("view-list-symbolic");
        icon.add_css_class("dim-label");
        icon.set_tooltip_text(Some("Areas"));
        self.area_bar.append(&icon);
        let mut first: Option<gtk::ToggleButton> = None;
        for (id, name, count) in &drawn.chips {
            let chip = gtk::ToggleButton::new();
            chip.add_css_class("tasks-chip");
            let inner = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            inner.append(&gtk::Label::new(Some(name)));
            let n = gtk::Label::new(Some(&count.to_string()));
            n.add_css_class("dim-label");
            n.add_css_class("numeric");
            inner.append(&n);
            chip.set_child(Some(&inner));
            chip.update_property(&[gtk::accessible::Property::Label(name)]);
            match &first {
                Some(first) => chip.set_group(Some(first)),
                None => first = Some(chip.clone()),
            }
            chip.set_active(drawn.view.area == *id);
            let (page, id) = (self.clone(), id.clone());
            chip.connect_toggled(move |chip| {
                if chip.is_active() {
                    page.pick_area(id.clone());
                }
            });
            self.area_bar.append(&chip);
        }
        if drawn.owner {
            let add = link_button("list-add-symbolic", "Area");
            add.set_tooltip_text(Some("Add an area"));
            let page = self.clone();
            add.connect_clicked(move |_| {
                page.manage_areas(true);
            });
            self.area_bar.append(&add);
        }
        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        self.area_bar.append(&spacer);
        let manage = link_button("emblem-system-symbolic", "Manage areas");
        let page = self.clone();
        manage.connect_clicked(move |_| {
            page.manage_areas(false);
        });
        self.area_bar.append(&manage);
    }

    fn draw_board(&self, drawn: &Drawn) {
        // A reply being typed keeps the focus as the board is drawn anew.
        let focused = crate::asks::focused_reply(&self.board);
        // Each card's height as it is on screen, before the board is cleared and it moves.
        {
            let mut state = self.state.borrow_mut();
            let state = &mut *state;
            for (key, place) in &mut state.places {
                if let Some(slot) = state.slots.get(key) {
                    place.height = slot.revealer.height();
                }
            }
        }
        let status_holder = self
            .content
            .child_by_name("status")
            .and_downcast::<gtk::Box>();
        for holder in [Some(&self.above), Some(&self.board), status_holder.as_ref()]
            .into_iter()
            .flatten()
        {
            while let Some(child) = holder.first_child() {
                holder.remove(&child);
            }
        }
        let status = |icon: &str, title: &str, text: &str| {
            let holder = self
                .content
                .child_by_name("status")
                .and_downcast::<gtk::Box>();
            if let Some(holder) = holder {
                while let Some(child) = holder.first_child() {
                    holder.remove(&child);
                }
                holder.append(
                    &adw::StatusPage::builder()
                        .icon_name(icon)
                        .title(title)
                        .description(text)
                        .vexpand(true)
                        .build(),
                );
            }
            self.content.set_visible_child_name("status");
        };
        match drawn.mode {
            Mode::NoHub => {
                return status(
                    "checkbox-checked-symbolic",
                    "Tasks need a hub",
                    "Your agent’s tasks, and Basecamp to-dos and Jira issues, come through a hub.",
                );
            }
            Mode::Offline => {
                return status(
                    "network-offline-symbolic",
                    "Offline",
                    "Tasks show again once a hub is connected.",
                );
            }
            Mode::Loading => {
                let holder = self
                    .content
                    .child_by_name("status")
                    .and_downcast::<gtk::Box>();
                if let Some(holder) = holder {
                    while let Some(child) = holder.first_child() {
                        holder.remove(&child);
                    }
                    let spinner = gtk::Spinner::builder()
                        .spinning(true)
                        .width_request(32)
                        .height_request(32)
                        .vexpand(true)
                        .halign(gtk::Align::Center)
                        .valign(gtk::Align::Center)
                        .build();
                    spinner.update_property(&[gtk::accessible::Property::Label("Loading tasks")]);
                    holder.append(&spinner);
                }
                self.content.set_visible_child_name("status");
                return;
            }
            Mode::Empty if drawn.errors.is_empty() && drawn.refusal.is_none() => {
                return status(
                    "checkbox-checked-symbolic",
                    "No tasks yet",
                    "Ask your agent for something: each request becomes a task here.",
                );
            }
            Mode::Empty | Mode::Board => {}
        }
        self.content.set_visible_child_name("board");
        if let Some(refusal) = &drawn.refusal {
            let dismiss = design::button("Dismiss", Kind::Secondary);
            let page = self.clone();
            dismiss.connect_clicked(move |_| {
                page.state.borrow_mut().refusal = None;
                page.redraw();
            });
            self.above
                .append(&design::callout(Tone::Danger, refusal, "", &[dismiss]));
        }
        for error in &drawn.errors {
            let again = design::button("Try again", Kind::Secondary);
            let page = self.clone();
            again.connect_clicked(move |_| page.refresh());
            self.above
                .append(&design::callout(Tone::Danger, error, "", &[again]));
        }
        let grid = gtk::Grid::builder()
            .column_spacing(12)
            .row_spacing(8)
            .column_homogeneous(true)
            .margin_start(16)
            .margin_end(16)
            .margin_top(8)
            .margin_bottom(16)
            .build();
        for (at, column) in COLUMNS.iter().enumerate() {
            grid.attach(
                &column_head(*column, drawn.board.counts[at]),
                at as i32,
                0,
                1,
                1,
            );
        }
        let mut row = 1;
        let found: usize = drawn.board.counts.iter().sum();
        // A card that went to another column or lane, with the view unchanged, slides open in
        // its new place while the gap it left closes. Cards keep their widgets, so the rest
        // stay as they are.
        let (was, animate) = {
            let mut state = self.state.borrow_mut();
            let was = std::mem::take(&mut state.places);
            let same_view = state.placed_in.as_ref() == Some(&drawn.view);
            state.placed_in = Some(drawn.view.clone());
            let animate =
                same_view && gtk::Settings::default().is_some_and(|s| s.is_gtk_enable_animations());
            (was, animate)
        };
        let mut placed: HashMap<CardKey, Place> = HashMap::new();
        let mut arriving: Vec<gtk::Revealer> = Vec::new();
        let mut cells: Vec<(LaneOf, usize, gtk::Box)> = Vec::new();
        for lane in &drawn.board.lanes {
            if lane.of != LaneOf::All {
                grid.attach(&lane_head(&lane.title, lane.count), 0, row, 5, 1);
                row += 1;
            }
            for (at, cell) in lane.cells.iter().enumerate() {
                let stack = gtk::Box::new(gtk::Orientation::Vertical, 0);
                stack.set_valign(gtk::Align::Start);
                for (index, card) in cell.iter().enumerate() {
                    let slot = self.card_widget(card, drawn, &lane.of);
                    let moved = animate
                        && was
                            .get(&card.key)
                            .is_some_and(|old| old.lane != lane.of || old.column != at);
                    if moved {
                        // Out of a window, a revealer closes at once.
                        slot.revealer.set_reveal_child(false);
                        arriving.push(slot.revealer.clone());
                    }
                    stack.append(&slot.revealer);
                    placed.insert(
                        card.key.clone(),
                        Place {
                            lane: lane.of.clone(),
                            column: at,
                            at: index,
                            height: 0,
                        },
                    );
                }
                grid.attach(&stack, at as i32, row, 1, 1);
                cells.push((lane.of.clone(), at, stack));
            }
            row += 1;
        }
        // Where each moved card was, a gap of its height that closes.
        let mut closing: Vec<gtk::Revealer> = Vec::new();
        if animate {
            let mut gone: Vec<&Place> = was
                .iter()
                .filter(|(key, old)| {
                    placed
                        .get(*key)
                        .is_some_and(|now| now.lane != old.lane || now.column != old.column)
                })
                .map(|(_, old)| old)
                .collect();
            gone.sort_by_key(|old| old.at);
            for old in gone {
                let Some((_, _, stack)) = cells
                    .iter()
                    .find(|(lane, column, _)| *lane == old.lane && *column == old.column)
                else {
                    continue;
                };
                let space = gtk::Box::new(gtk::Orientation::Vertical, 0);
                space.set_height_request(old.height);
                let gap = gtk::Revealer::builder()
                    .transition_type(gtk::RevealerTransitionType::SlideDown)
                    .transition_duration(MOVE_MS)
                    .reveal_child(true)
                    .child(&space)
                    .build();
                let mut before = None;
                let mut child = stack.first_child();
                for _ in 0..old.at {
                    let Some(next) = child else { break };
                    child = next.next_sibling();
                    before = Some(next);
                }
                stack.insert_child_after(&gap, before.as_ref());
                gap.connect_child_revealed_notify(|gap| {
                    if !gap.is_child_revealed()
                        && let Some(stack) = gap.parent().and_downcast::<gtk::Box>()
                    {
                        stack.remove(gap);
                    }
                });
                closing.push(gap);
            }
        }
        if found == 0 {
            let none = gtk::Label::builder()
                .label("No tasks match")
                .margin_top(24)
                .build();
            none.add_css_class("dim-label");
            grid.attach(&none, 0, row, 5, 1);
            row += 1;
        }
        let done = Column::Done.index() as i32;
        if drawn.board.more_done > 0 || drawn.view.all_done {
            let words = if drawn.view.all_done {
                "Only today".to_owned()
            } else {
                format!("Show {} more · All done", drawn.board.more_done)
            };
            let more = gtk::Button::with_label(&words);
            if let Some(label) = more.child() {
                label.add_css_class("accent");
            }
            more.add_css_class("flat");
            more.add_css_class("tasks-link");
            more.set_halign(gtk::Align::Start);
            let page = self.clone();
            more.connect_clicked(move |_| {
                let all = !page.state.borrow().view.all_done;
                page.state.borrow_mut().view.all_done = all;
                page.redraw();
            });
            grid.attach(&more, done, row, 1, 1);
        }
        self.board.append(&grid);
        crate::asks::refocus(&self.board, focused);
        // On screen now, so these animate.
        for revealer in arriving {
            revealer.set_reveal_child(true);
        }
        for gap in closing {
            gap.set_reveal_child(false);
        }
        let mut state = self.state.borrow_mut();
        state.slots.retain(|key, _| placed.contains_key(key));
        state.places = placed;
    }

    /// A card: its title, the ask, where it belongs, its live work, how it came in, and a
    /// footer with its checks, PR, tracker and button.
    // screen: task-card
    fn card_widget(&self, card: &Card, drawn: &Drawn, lane: &LaneOf) -> Slot {
        let kept = self.state.borrow().slots.get(&card.key).cloned();
        let slot = kept.unwrap_or_else(|| {
            let slot = self.new_slot(&card.key);
            self.state
                .borrow_mut()
                .slots
                .insert(card.key.clone(), slot.clone());
            slot
        });
        if let Some(stack) = slot.revealer.parent().and_downcast::<gtk::Box>() {
            stack.remove(&slot.revealer);
        }
        let body = &slot.body;
        while let Some(child) = body.first_child() {
            body.remove(&child);
        }
        body.update_property(&[gtk::accessible::Property::Label(&card.title)]);
        if drawn.open.as_ref() == Some(&card.key) {
            body.add_css_class("selected");
        } else {
            body.remove_css_class("selected");
        }
        body.append(&text(&card.title, &["tasks-card-title"]));
        if let Some(pending) = &card.pending {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            let glyph = gtk::Image::from_icon_name(crate::asks::icon(&pending.ask));
            glyph.add_css_class("dim-label");
            glyph.set_valign(gtk::Align::Start);
            glyph.add_css_class("tasks-glyph");
            line.append(&glyph);
            line.append(&text(
                &crate::asks::line(&pending.ask),
                &["tasks-meta-strong"],
            ));
            body.append(&line);
        }
        if let Some(ask) = &card.ask {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            let glyph = gtk::Image::from_icon_name(ask.icon);
            glyph.add_css_class(if ask.failure { "danger" } else { "dim-label" });
            glyph.set_valign(gtk::Align::Start);
            glyph.add_css_class("tasks-glyph");
            line.append(&glyph);
            line.append(&text(&ask.text, &["tasks-meta-strong"]));
            body.append(&line);
        }
        let place = task_board::where_words(card, &drawn.view, lane, &drawn.projects);
        if !place.is_empty() {
            body.append(&text(&place, &["tasks-meta"]));
        }
        if let Some(live) = &card.live {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            let icon = gtk::Image::from_icon_name(if live.checker {
                "security-high-symbolic"
            } else {
                "utilities-terminal-symbolic"
            });
            icon.add_css_class(if live.checker { "checking" } else { "info" });
            icon.add_css_class("tasks-glyph");
            line.append(&icon);
            let words = text(&live.text, &["tasks-live"]);
            words.set_wrap(false);
            words.set_ellipsize(pango::EllipsizeMode::End);
            line.append(&words);
            body.append(&line);
        }
        if let (Some(intake), Some(tracker)) = (&card.intake, card.tracker) {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            line.append(&tracker_mark(tracker));
            line.append(&text(intake, &["tasks-meta"]));
            body.append(&line);
        }
        if let Some(why) = &card.failed {
            body.append(&text(&format!("Run failed · {why}"), &["tasks-meta"]));
        }
        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        footer.add_css_class("tasks-card-footer");
        if card.checks.total > 0 {
            let checks = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            let all = card.checks.passed == card.checks.total;
            let icon = gtk::Image::from_icon_name(if all {
                "object-select-symbolic"
            } else {
                "security-high-symbolic"
            });
            icon.add_css_class(if all { "success" } else { "dim-label" });
            icon.add_css_class("tasks-glyph");
            checks.append(&icon);
            checks.append(&text(
                &format!("{}/{}", card.checks.passed, card.checks.total),
                &["tasks-meta", "numeric"],
            ));
            checks.set_tooltip_text(Some(&task_board::passed_words(card.checks)));
            footer.append(&checks);
        }
        if let Some(pr) = &card.pr {
            let mark = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            let icon = gtk::Image::from_icon_name("herder-pull-request-symbolic");
            icon.add_css_class("dim-label");
            icon.add_css_class("tasks-glyph");
            mark.append(&icon);
            mark.append(&text(&pr.label(), &["tasks-meta"]));
            if let Some((dot, word)) = pr.state {
                let state = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                state.add_css_class("ds-dot");
                state.add_css_class(dot);
                state.set_valign(gtk::Align::Center);
                mark.append(&state);
                mark.append(&text(word, &["tasks-meta"]));
            }
            footer.append(&mark);
        }
        if card.from_message && card.pr.is_none() && card.checks.total == 0 {
            footer.append(&text("From your message", &["tasks-meta", "dim-label"]));
        }
        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        footer.append(&spacer);
        if let (Some(tracker), None) = (card.tracker, &card.intake) {
            footer.append(&tracker_mark(tracker));
        }
        if card.start {
            footer.append(&self.start_button(card, drawn));
        }
        if let Some(pending) = &card.pending {
            body.append(&crate::asks::answer_widget(
                pending,
                &self.state.borrow().answers,
            ));
        }
        if let Some(ask) = &card.ask {
            let act = small_button(ask.action.label());
            let (page, key, action) = (self.clone(), card.key.clone(), ask.action);
            act.connect_clicked(move |_| page.act(&key, action));
            footer.append(&act);
        }
        // Only the spacer: nothing to say.
        if footer.first_child().as_ref() != Some(spacer.upcast_ref())
            || footer.last_child().as_ref() != Some(spacer.upcast_ref())
        {
            body.append(&footer);
        }
        slot
    }

    /// A card's widgets, which open its page on a click, Enter or Space.
    fn new_slot(&self, key: &CardKey) -> Slot {
        let body = gtk::Box::new(gtk::Orientation::Vertical, 4);
        body.add_css_class("tasks-card");
        body.set_focusable(true);
        // The gap below it is the card's, so it closes with the card.
        body.set_margin_bottom(8);
        let revealer = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideDown)
            .transition_duration(MOVE_MS)
            .reveal_child(true)
            .child(&body)
            .build();
        let click = gtk::GestureClick::new();
        let (page, opens) = (self.clone(), key.clone());
        // A click on one of its buttons is the button's: the button claims it.
        click.connect_released(move |_, _, _, _| page.open(Some(opens.clone())));
        body.add_controller(click);
        let keys = gtk::EventControllerKey::new();
        let (page, key) = (self.clone(), key.clone());
        keys.connect_key_pressed(move |_, pressed, _, _| {
            if matches!(
                pressed,
                gtk::gdk::Key::Return | gtk::gdk::Key::KP_Enter | gtk::gdk::Key::space
            ) {
                page.open(Some(key.clone()));
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        body.add_controller(keys);
        Slot { revealer, body }
    }

    /// A Needs-you card's button.
    pub fn act(&self, key: &CardKey, action: Action) {
        match action {
            Action::Answer => self.reply(key, false),
            Action::Review => self.open(Some(key.clone())),
            Action::Merge => {
                self.open(Some(key.clone()));
                if let Some(pr) = self.card(key).and_then(|c| c.pr) {
                    self.open_url(&pr.url);
                }
            }
        }
    }

    /// **Start**: a button for a tracker item whose project takes its tasks; for one that
    /// feeds none, a menu of the herder projects to run it in.
    // screen: task-start
    fn start_button(&self, card: &Card, drawn: &Drawn) -> gtk::Widget {
        let going = drawn.starting.contains(&card.key);
        if card.place.project.is_some() {
            let start = small_button("Start");
            start.set_sensitive(!going);
            let (page, key) = (self.clone(), card.key.clone());
            start.connect_clicked(move |_| page.start(&key, None));
            return start.upcast();
        }
        let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let heading = gtk::Label::builder()
            .label("Run it in")
            .xalign(0.0)
            .margin_start(8)
            .margin_top(4)
            .margin_bottom(4)
            .build();
        heading.add_css_class("dim-label");
        list.append(&heading);
        let popover = gtk::Popover::new();
        for (id, name) in &drawn.projects {
            let entry = design::button(name, Kind::Ghost);
            entry.set_halign(gtk::Align::Fill);
            let (page, key, id, popover) =
                (self.clone(), card.key.clone(), id.clone(), popover.clone());
            entry.connect_clicked(move |_| {
                popover.popdown();
                page.start(&key, Some(id.clone()));
            });
            list.append(&entry);
        }
        if drawn.projects.is_empty() {
            list.append(
                &gtk::Label::builder()
                    .label("No herder projects yet")
                    .margin_start(8)
                    .margin_end(8)
                    .build(),
            );
        }
        popover.set_child(Some(&list));
        let menu = gtk::MenuButton::builder()
            .label("Start")
            .popover(&popover)
            .valign(gtk::Align::Center)
            .tooltip_text("Pick the herder project to run it in")
            .sensitive(!going)
            .build();
        menu.add_css_class("tasks-small");
        menu.upcast()
    }

    fn draw_panel(&self, drawn: &Drawn, entries: &[HubEntry], items: &[HubTask]) {
        while let Some(child) = self.panel.first_child() {
            self.panel.remove(&child);
        }
        let Some(card) = &drawn.page else {
            self.panel.set_visible(false);
            return;
        };
        let entry = match &card.key {
            CardKey::Entry { hub, entry_id } => entries
                .iter()
                .find(|e| &e.hub == hub && &e.entry.entry_id == entry_id)
                .map(|e| &e.entry),
            CardKey::Item { .. } | CardKey::Ask(_) => None,
        };
        let item = match &card.key {
            CardKey::Item {
                hub,
                tracker,
                task_id,
            } => items
                .iter()
                .find(|t| {
                    &t.hub == hub
                        && t.task.task.tracker == *tracker
                        && &t.task.task.task_id == task_id
                })
                .map(|t| &t.task),
            CardKey::Entry { .. } | CardKey::Ask(_) => None,
        };
        let (areas_lists, machines) = {
            let state = self.state.borrow();
            (state.areas.clone(), state.machines.clone())
        };
        let areas = card
            .place
            .project
            .as_ref()
            .map(|p| task_board::project_areas(&areas_lists, p))
            .unwrap_or_default();
        let session = |id: &SessionId| -> Option<(HostId, String, String)> {
            machines.iter().find_map(|machine| {
                machine
                    .sessions
                    .iter()
                    .find(|h| &h.session_id == id)
                    .map(|head| {
                        let host = head
                            .host_id
                            .clone()
                            .unwrap_or_else(|| machine.host_id.clone());
                        let name = head
                            .title
                            .clone()
                            .or_else(|| head.task.clone())
                            .unwrap_or_else(|| "Session".to_owned());
                        let state = match head.status {
                            SessionStatus::Running => "running",
                            SessionStatus::NeedsYou => "needs you",
                            SessionStatus::Archived => "archived",
                            SessionStatus::Error => "stopped on an error",
                            _ => "idle",
                        };
                        let on = machines
                            .iter()
                            .find(|m| m.host_id == host)
                            .map_or_else(String::new, |m| format!(" on {}", m.name));
                        (host, format!("{name}{on}"), state.to_owned())
                    })
            })
        };
        let data = crate::task_page::PageData {
            card,
            entry,
            item,
            project_name: task_board::project_name(&card.place.project, &drawn.projects),
            areas,
            session: &session,
            starting: drawn.starting.contains(&card.key),
        };
        let key = card.key.clone();
        let page = self.clone();
        let actions = crate::task_page::PageActions {
            close: {
                let page = page.clone();
                Rc::new(move || page.open(None))
            },
            open_url: {
                let page = page.clone();
                Rc::new(move |url| page.open_url(url))
            },
            open_session: {
                let page = page.clone();
                Rc::new(move |host, session| page.open_session(host, session))
            },
            send_back: {
                let (page, key) = (page.clone(), key.clone());
                Rc::new(move || page.reply(&key, true))
            },
            answer: {
                let (page, key) = (page.clone(), key.clone());
                Rc::new(move || page.reply(&key, false))
            },
            set_area: {
                let (page, key) = (page.clone(), key.clone());
                Rc::new(move |area| page.set_area(&key, area))
            },
            start: {
                let (page, key) = (page.clone(), key.clone());
                Rc::new(move || page.start(&key, None))
            },
        };
        self.panel.append(&crate::task_page::task_page(
            &data,
            &actions,
            task_board::today(),
        ));
        self.panel.set_visible(true);
    }
}

/// What every hub listed, in order, of those that answered.
fn listed<T: Clone>(lists: &[(HostId, Result<Vec<T>, String>)]) -> Vec<(HostId, T)> {
    lists
        .iter()
        .filter_map(|(hub, read)| read.as_ref().ok().map(|list| (hub, list)))
        .flat_map(|(hub, list)| list.iter().map(|item| (hub.clone(), item.clone())))
        .collect()
}

fn projects_of(machines: &[Machine]) -> Vec<(ProjectId, String)> {
    projects(machines)
}

/// The hub that keeps `project`'s areas, and whether this device owns it: the first that
/// lists any, else the first this device owns, else the first.
fn areas_hub(
    machines: &[Machine],
    areas: &[HubAreas],
    project: &ProjectId,
) -> Option<(HostId, bool)> {
    let hubs = hubs(machines);
    let owner = |hub: &HostId| {
        hubs.iter()
            .any(|m| &m.host_id == hub && m.role == Some(Role::Owner))
    };
    areas
        .iter()
        .find(|l| {
            &l.project == project && !l.areas.is_empty() && hubs.iter().any(|m| m.host_id == l.hub)
        })
        .map(|l| l.hub.clone())
        .or_else(|| {
            hubs.iter()
                .find(|m| m.role == Some(Role::Owner))
                .or(hubs.first())
                .map(|m| m.host_id.clone())
        })
        .map(|hub| {
            let owner = owner(&hub);
            (hub, owner)
        })
}

fn text(words: &str, classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(words)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .build();
    for class in classes {
        label.add_css_class(class);
    }
    label
}

fn small_button(label: &str) -> gtk::Button {
    let button = gtk::Button::with_label(label);
    button.add_css_class("tasks-small");
    button.set_valign(gtk::Align::Center);
    button
}

/// A quiet action in the accent: an icon and a word.
fn link_button(icon: &str, words: &str) -> gtk::Button {
    let button = gtk::Button::new();
    let inner = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let image = gtk::Image::from_icon_name(icon);
    image.add_css_class("accent");
    inner.append(&image);
    let label = gtk::Label::new(Some(words));
    label.add_css_class("accent");
    inner.append(&label);
    button.set_child(Some(&inner));
    button.add_css_class("flat");
    button.add_css_class("tasks-link");
    button.update_property(&[gtk::accessible::Property::Label(words)]);
    button
}

/// A column's head: its dot, title and count; Needs you has a red badge instead.
fn column_head(column: Column, count: usize) -> gtk::Box {
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    head.add_css_class("tasks-column-head");
    if column != Column::NeedsYou {
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.add_css_class("ds-dot");
        dot.add_css_class(match column {
            Column::ToDo => "neutral",
            Column::Working => "info",
            Column::Checking => "checking",
            _ => "success",
        });
        dot.set_valign(gtk::Align::Center);
        head.append(&dot);
    }
    head.append(&text(column.title(), &["heading"]));
    let n = gtk::Label::new(Some(&count.to_string()));
    n.set_valign(gtk::Align::Center);
    if column == Column::NeedsYou {
        n.add_css_class("tasks-badge");
        n.set_visible(count > 0);
    } else {
        n.add_css_class("dim-label");
        n.add_css_class("caption");
        n.add_css_class("numeric");
    }
    head.append(&n);
    head
}

/// A lane's head: a hairline, its name and count.
fn lane_head(title: &str, count: usize) -> gtk::Box {
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    head.add_css_class("tasks-lane-head");
    head.append(&text(title, &["heading"]));
    let n = gtk::Label::new(Some(&count.to_string()));
    n.add_css_class("dim-label");
    n.add_css_class("caption");
    n.add_css_class("numeric");
    head.append(&n);
    head
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_start_says_why_in_a_sentence() {
        assert_eq!(
            start_error("Fix it", "Jira task WEB-1 is already running"),
            "Couldn’t start “Fix it”. Jira task WEB-1 is already running."
        );
        assert_eq!(
            start_error("Fix it", "connect your own Jira account to start its tasks"),
            "Couldn’t start “Fix it”. Connect your own Jira account to start its tasks."
        );
    }

    #[test]
    fn a_projects_count_is_its_open_agent_tasks() {
        use herder_protocol::{TaskState, Tracker};
        let project = crate::task_board::fixtures::TRIP;
        let item = |id: &str, state| HubTask {
            hub: HostId::new("h"),
            task: crate::task_board::fixtures::item(
                Tracker::Basecamp,
                id,
                "t",
                Some(project),
                None,
                state,
            ),
        };
        let tasks = vec![
            item("1", TaskState::New),
            item("2", TaskState::Running),
            item("3", TaskState::PrOpen),
        ];
        assert_eq!(open_agent_tasks(&tasks, &ProjectId::new(project)), 2);
        assert_eq!(count_words(1), "1 agent task");
        assert_eq!(count_words(3), "3 agent tasks");
    }
}
