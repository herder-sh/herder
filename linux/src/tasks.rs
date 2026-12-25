//! Tasks (`docs/specs/agent-todos.md`, "One list of tasks"), as the Mac app's `TasksView`: one
//! list of the person's native tasks, which their agent keeps in its ledger, and the Basecamp
//! to-dos and Jira issues of every hub this device is on that no native task references. It is
//! in sections: **Under way**, the native tasks not finished; **Assigned to me** and **For the
//! agent**, the tracker items, each grouped by herder project with the tracker projects no
//! herder project takes tasks from last; and **Done**, the finished native tasks.
//!
//! A native task is read-only here: the agent owns it. Its row shows its goal, status, whether
//! it stalled and what it waits on; opened, its sessions, references, evidence, the message it
//! came from and a write-back that failed. A tracker item shows its tracker, title and state,
//! links to its session and pull request, opens its page, and has **Start** while it is not
//! running; one of an unlinked tracker project asks which herder project to run it in. An item
//! a native task references shows only as that task's reference.
//!
//! Nothing pushes tasks to the apps: the page asks each hub with `list_ledger` and `list_tasks`
//! when it shows, on Reload, every 30 seconds while it or a project's list shows, and after a
//! Start.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;
use herder_client_core::{ConnectionState, Machine};
use herder_protocol::{
    CommandBody, CommandResult, HostId, LedgerEntry, LedgerEntryId, LedgerEvidence, LedgerRef,
    LedgerRefRole, LedgerRefTarget, LedgerStatus, LedgerWait, LedgerWriteBack,
    LedgerWriteBackState, ProjectId, SessionId, TaskRef, TaskSection, TaskState, Tracker,
    TrackerTask,
};

use crate::design::{self, Kind, Tone};
use crate::session_view::Sender;
use crate::trackers::OpenUrl;

/// How often the hubs are asked again while Tasks or a project's list shows.
pub const POLL: Duration = Duration::from_secs(30);

/// A task as a hub listed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubTask {
    pub hub: HostId,
    pub task: TrackerTask,
}

/// A section's tasks of one herder project, or of one tracker project no herder project takes
/// tasks from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// The herder project's name, or "Basecamp · Website".
    pub title: String,
    /// Whether a herder project takes its tasks: Start runs them there.
    pub linked: bool,
    pub tasks: Vec<HubTask>,
}

/// A section of Tasks, its groups in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub section: TaskSection,
    pub groups: Vec<Group>,
}

/// A section's heading.
pub fn section_title(section: TaskSection) -> &'static str {
    match section {
        TaskSection::AssignedToMe => "Assigned to me",
        TaskSection::ForTheAgent => "For the agent",
    }
}

/// What a section with no tasks says.
pub fn section_empty(section: TaskSection) -> &'static str {
    match section {
        TaskSection::AssignedToMe => "Nothing is assigned to you",
        TaskSection::ForTheAgent => "No tasks for the agent",
    }
}

/// A state's word, and its dot's tone.
pub fn state_words(state: TaskState) -> (&'static str, Tone) {
    match state {
        TaskState::New => ("New", Tone::Neutral),
        TaskState::Queued => ("Queued", Tone::Info),
        TaskState::Running => ("Running", Tone::Success),
        TaskState::PrOpen => ("PR open", Tone::Success),
        TaskState::Failed => ("Failed", Tone::Danger),
        TaskState::ClosedInTracker => ("Closed in tracker", Tone::Neutral),
    }
}

/// Whether a task has **Start**: not while its run waits or goes, which the hub refuses.
pub fn startable(state: TaskState) -> bool {
    !matches!(state, TaskState::Queued | TaskState::Running)
}

/// What a task's row says under its title: its tracker, its state, the tracker project when the
/// group does not say it, the hub when there are several, and why it failed.
pub fn task_status(task: &HubTask, hub_name: Option<&str>) -> String {
    let mut parts = vec![
        crate::trackers::name(task.task.task.tracker).to_owned(),
        state_words(task.task.state).0.to_owned(),
    ];
    if task.task.project_id.is_some() {
        parts.push(task.task.tracker_project_name.clone());
    }
    if let Some(hub) = hub_name {
        parts.push(format!("on {hub}"));
    }
    if task.task.state == TaskState::Failed
        && let Some(message) = &task.task.message
    {
        parts.push(message.clone());
    }
    parts.join(" · ")
}

/// The sections, Assigned to me first, of `tasks` (of the herder project `only`, when given):
/// each by herder project in name order, then the tracker projects no herder project takes
/// tasks from, by name. A task keeps the order its hub listed it in.
pub fn sections(
    tasks: &[HubTask],
    project_name: impl Fn(&ProjectId) -> String,
    only: Option<&ProjectId>,
) -> Vec<Section> {
    [TaskSection::AssignedToMe, TaskSection::ForTheAgent]
        .into_iter()
        .map(|section| {
            // (unlinked, title, key) → tasks
            let mut groups: Vec<(bool, String, String, Vec<HubTask>)> = Vec::new();
            for task in tasks.iter().filter(|t| {
                t.task.section == section
                    && only.is_none_or(|only| t.task.project_id.as_ref() == Some(only))
            }) {
                let (unlinked, title, key) = match &task.task.project_id {
                    Some(project) => (false, project_name(project), project.to_string()),
                    None => (
                        true,
                        format!(
                            "{} · {}",
                            crate::trackers::name(task.task.task.tracker),
                            task.task.tracker_project_name
                        ),
                        format!(
                            "{}/{}",
                            task.task.task.tracker.as_str(),
                            task.task.tracker_project
                        ),
                    ),
                };
                match groups
                    .iter_mut()
                    .find(|(u, _, k, _)| *u == unlinked && *k == key)
                {
                    Some((_, _, _, found)) => found.push(task.clone()),
                    None => groups.push((unlinked, title, key, vec![task.clone()])),
                }
            }
            groups.sort_by(|a, b| {
                (a.0, a.1.to_lowercase(), &a.2).cmp(&(b.0, b.1.to_lowercase(), &b.2))
            });
            Section {
                section,
                groups: groups
                    .into_iter()
                    .map(|(unlinked, title, _, tasks)| Group {
                        title,
                        linked: !unlinked,
                        tasks,
                    })
                    .collect(),
            }
        })
        .collect()
}

/// How many of the agent's tasks of `project` are open: new, queued or running.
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

/// A project's count, as its button says it: "3 agent tasks".
pub fn count_words(count: usize) -> String {
    if count == 1 {
        "1 agent task".to_owned()
    } else {
        format!("{count} agent tasks")
    }
}

/// A project's count of its open agent tasks, in its list's header: it opens Tasks filtered
/// to the project. Hidden until the project has some.
// screen: project-task-count
pub fn count_button() -> gtk::Button {
    let button = gtk::Button::builder()
        .label(count_words(0))
        .tooltip_text("Show the project’s tasks")
        .valign(gtk::Align::Center)
        .visible(false)
        .build();
    button.add_css_class("flat");
    button
}

/// `why` as a sentence: capitalised, with its full stop.
fn sentence(why: &str) -> String {
    let why = why.trim();
    let mut chars = why.chars();
    let mut sentence: String = chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default();
    if !sentence.ends_with(['.', '!', '?']) {
        sentence.push('.');
    }
    sentence
}

/// Why a Start failed, in plain words: the hub's reason as a sentence after what failed.
pub fn start_error(title: &str, why: &str) -> String {
    format!("Couldn’t start “{title}”. {}", sentence(why))
}

/// What **Start** on a tracker item sends its hub: P42's `start_task`, a hand run of it. This is
/// the one place that decides what Start does (the spec's open question).
pub fn start_command(task: &HubTask, project: Option<ProjectId>) -> CommandBody {
    CommandBody::StartTask {
        tracker: task.task.task.tracker,
        task_id: task.task.task.task_id.clone(),
        project_id: project,
    }
}

/// A native task as a hub listed it: an entry of the person's agent's ledger.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubEntry {
    pub hub: HostId,
    pub entry: LedgerEntry,
}

/// A native task's status word, and its dot's tone.
pub fn native_words(status: LedgerStatus) -> (&'static str, Tone) {
    match status {
        LedgerStatus::Open => ("Open", Tone::Neutral),
        LedgerStatus::Active => ("Active", Tone::Success),
        LedgerStatus::Blocked => ("Blocked", Tone::Warning),
        LedgerStatus::Done => ("Done", Tone::Info),
        LedgerStatus::Dropped => ("Dropped", Tone::Neutral),
    }
}

/// A native task's dot: a stalled one's is red, else its status's.
pub fn native_tone(entry: &LedgerEntry) -> Tone {
    if entry.stalled {
        Tone::Danger
    } else {
        native_words(entry.spec.status).1
    }
}

/// Whether a native task is finished: done or dropped.
pub fn finished(status: LedgerStatus) -> bool {
    matches!(status, LedgerStatus::Done | LedgerStatus::Dropped)
}

/// What a native task waits on, in plain words.
pub fn waits_on(wait: &LedgerWait) -> String {
    match wait {
        LedgerWait::Session { .. } => "Waits on a session".to_owned(),
        LedgerWait::Question { .. } => "Waits on your answer".to_owned(),
        LedgerWait::Pr { .. } => "Waits on a pull request".to_owned(),
        LedgerWait::Text { text } => format!("Waits on {}", text.trim()),
        LedgerWait::Unknown => "Waits on something".to_owned(),
    }
}

/// Why a write-back to a tracker did not happen, for the person; none for one that did.
pub fn write_back_failure(write_back: &LedgerWriteBack) -> Option<String> {
    match &write_back.state {
        LedgerWriteBackState::Failed { reason } => Some(format!(
            "Couldn’t update {} {}. {}",
            crate::trackers::name(write_back.task.tracker),
            write_back.task.task_id,
            sentence(reason)
        )),
        LedgerWriteBackState::Pending | LedgerWriteBackState::Made { .. } => None,
    }
}

/// What a native task's row says under its goal, beside its status: whether it stalled, what
/// it waits on, that a tracker was not updated, and its hub when there are several.
pub fn native_status(entry: &HubEntry, hub_name: Option<&str>) -> String {
    let entry_ = &entry.entry;
    let mut parts: Vec<String> = Vec::new();
    if entry_.stalled {
        parts.push("Stalled".to_owned());
    }
    if let Some(wait) = &entry_.spec.blocked_on {
        parts.push(waits_on(wait));
    }
    if entry_
        .write_backs
        .iter()
        .any(|w| write_back_failure(w).is_some())
    {
        parts.push("Tracker not updated".to_owned());
    }
    if let Some(hub) = hub_name {
        parts.push(format!("on {hub}"));
    }
    parts.join(" · ")
}

/// Whether `entry` references the tracker item `task`, in either role.
pub fn references(entry: &LedgerEntry, task: &TaskRef) -> bool {
    entry.spec.refs.iter().any(|r| match &r.target {
        LedgerRefTarget::Task(t) => t.tracker == task.tracker && t.task_id == task.task_id,
        LedgerRefTarget::Url(_) => false,
    })
}

/// The tracker items no native task references, in their order: a referenced one shows only as
/// its task's reference.
pub fn unreferenced(tasks: &[HubTask], entries: &[HubEntry]) -> Vec<HubTask> {
    tasks
        .iter()
        .filter(|t| !entries.iter().any(|e| references(&e.entry, &t.task.task)))
        .cloned()
        .collect()
}

/// The native tasks Tasks shows, under way and finished (of the herder project `only`, when
/// given: those referencing one of its tracker items). Those under way keep the order their
/// hub listed them in; the finished ones are last changed first.
pub fn native(
    entries: &[HubEntry],
    tasks: &[HubTask],
    only: Option<&ProjectId>,
) -> (Vec<HubEntry>, Vec<HubEntry>) {
    let shown = entries.iter().filter(|e| {
        only.is_none_or(|only| {
            tasks.iter().any(|t| {
                t.task.project_id.as_ref() == Some(only) && references(&e.entry, &t.task.task)
            })
        })
    });
    let (mut done, under_way): (Vec<HubEntry>, Vec<HubEntry>) =
        shown.cloned().partition(|e| finished(e.entry.spec.status));
    done.sort_by_key(|e| std::cmp::Reverse(e.entry.updated_at));
    (under_way, done)
}

/// A reference's role, as its row says it.
pub fn role_word(role: LedgerRefRole) -> &'static str {
    match role {
        LedgerRefRole::Completes => "Completes",
        LedgerRefRole::Related => "Related",
    }
}

/// A reference's row: its title, what it says under it, and the page it opens. A tracker item
/// takes its title and state from its listing when it has none of its own.
pub fn ref_words(reference: &LedgerRef, tasks: &[HubTask]) -> (String, String, String) {
    let role = role_word(reference.role);
    match &reference.target {
        LedgerRefTarget::Task(task) => {
            let listed = tasks.iter().find(|t| {
                t.task.task.tracker == task.tracker && t.task.task.task_id == task.task_id
            });
            let name = crate::trackers::name(task.tracker);
            let title = reference
                .title
                .clone()
                .or_else(|| listed.map(|t| t.task.title.clone()))
                .unwrap_or_else(|| format!("{name} {}", task.task_id));
            let mut parts = vec![role.to_owned(), name.to_owned()];
            if let Some(listed) = listed {
                parts.push(state_words(listed.task.state).0.to_owned());
            }
            (title, parts.join(" · "), task.url.clone())
        }
        LedgerRefTarget::Url(url) => (
            reference.title.clone().unwrap_or_else(|| url.clone()),
            format!("{role} · Link"),
            url.clone(),
        ),
    }
}

/// Where a native task came from: the person's messages in their agent's chat, which it does
/// not link to one by one. None when it names none.
pub fn from_words(count: usize) -> Option<String> {
    match count {
        0 => None,
        1 => Some("From your message in the agent’s chat".to_owned()),
        n => Some(format!("From {n} of your messages in the agent’s chat")),
    }
}

/// A piece of evidence's row: what it says, what kind it is, and the page it opens, if any.
/// None for a kind newer than this build.
pub fn evidence_words(evidence: &LedgerEvidence) -> Option<(String, &'static str, Option<String>)> {
    match evidence {
        LedgerEvidence::Pr { url } => Some((url.clone(), "Pull request", Some(url.clone()))),
        LedgerEvidence::Deploy { url } => Some((url.clone(), "Deploy", Some(url.clone()))),
        LedgerEvidence::Answer { text } => Some((text.clone(), "Answer", None)),
        LedgerEvidence::Other { text } => Some((text.clone(), "Evidence", None)),
        LedgerEvidence::Unknown => None,
    }
}

/// A session's name, as the machines list it: its title, its task, or "Session".
pub fn session_name(machines: &[Machine], session: &SessionId) -> String {
    machines
        .iter()
        .flat_map(|m| &m.sessions)
        .find(|head| &head.session_id == session)
        .and_then(|head| head.title.clone().or_else(|| head.task.clone()))
        .unwrap_or_else(|| "Session".to_owned())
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

/// Every herder project the machines list, once each, by name: where Start may run a task.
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

/// Opens a session on a machine.
pub type OpenSession = Rc<dyn Fn(&HostId, &SessionId)>;

#[derive(Default)]
struct State {
    machines: Vec<Machine>,
    sender: Option<Sender>,
    open_url: Option<OpenUrl>,
    open_session: Option<OpenSession>,
    /// Why the last Start was refused, in plain words.
    refusal: Option<String>,
    /// Told when the tasks change, for the projects' counts.
    changed: Option<Rc<dyn Fn()>>,
    /// What each hub last answered to `list_tasks`, in the machines' order.
    read: Vec<(HostId, Result<Vec<TrackerTask>, String>)>,
    /// What each hub last answered to `list_ledger`, in the machines' order.
    ledger: Vec<(HostId, Result<Vec<LedgerEntry>, String>)>,
    /// The native tasks opened, by hub and entry.
    expanded: Vec<(HostId, LedgerEntryId)>,
    /// The herder project the page is filtered to.
    only: Option<ProjectId>,
    /// The tasks being started, by hub, tracker and id.
    starting: Vec<(HostId, Tracker, String)>,
}

/// The Tasks page. Cheap to clone.
// screen: tasks
#[derive(Clone)]
pub struct TasksPage {
    root: adw::ToolbarView,
    status: gtk::Label,
    column: gtk::Box,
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
        let status = gtk::Label::builder().xalign(0.0).wrap(true).build();
        status.add_css_class("meta");
        let titles = gtk::Box::new(gtk::Orientation::Vertical, 0);
        titles.set_valign(gtk::Align::Center);
        titles.append(&title);
        titles.append(&status);
        let reload = design::icon_button("view-refresh-symbolic", "Reload");
        let header = adw::HeaderBar::builder()
            .show_title(false)
            .show_start_title_buttons(false)
            .build();
        header.pack_start(&titles);
        header.pack_end(&reload);
        let column = gtk::Box::new(gtk::Orientation::Vertical, 18);
        column.set_margin_top(18);
        column.set_margin_bottom(24);
        column.set_margin_start(12);
        column.set_margin_end(12);
        let root = adw::ToolbarView::new();
        root.add_top_bar(&header);
        root.set_content(Some(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .vexpand(true)
                .child(
                    &adw::Clamp::builder()
                        .maximum_size(920)
                        .child(&column)
                        .build(),
                )
                .build(),
        ));
        let page = Self {
            root,
            status,
            column,
            state: Rc::default(),
        };
        let reloaded = page.clone();
        reload.connect_clicked(move |_| reloaded.refresh());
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
            state.read.retain(|(hub, _)| now.contains(hub));
            state.ledger.retain(|(hub, _)| now.contains(hub));
            drop(state);
            self.redraw();
        }
        before != now
    }

    /// Filters the page to the herder project `only`, or shows every task.
    pub fn filter(&self, only: Option<ProjectId>) {
        self.state.borrow_mut().only = only;
        self.redraw();
    }

    /// Every task the hubs last listed.
    pub fn tasks(&self) -> Vec<HubTask> {
        self.state
            .borrow()
            .read
            .iter()
            .filter_map(|(hub, read)| read.as_ref().ok().map(|tasks| (hub, tasks)))
            .flat_map(|(hub, tasks)| {
                tasks.iter().map(|task| HubTask {
                    hub: hub.clone(),
                    task: task.clone(),
                })
            })
            .collect()
    }

    /// Every native task the hubs last listed.
    pub fn entries(&self) -> Vec<HubEntry> {
        self.state
            .borrow()
            .ledger
            .iter()
            .filter_map(|(hub, read)| read.as_ref().ok().map(|entries| (hub, entries)))
            .flat_map(|(hub, entries)| {
                entries.iter().map(|entry| HubEntry {
                    hub: hub.clone(),
                    entry: entry.clone(),
                })
            })
            .collect()
    }

    /// Asks each hub for its native tasks and its tracker items.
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
                page.took(hub, |state| &mut state.read, read);
            });
        }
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

    /// Starts `task`, in `project` when its tracker project feeds none; a refusal shows over
    /// the tasks in plain words. The tasks are asked for again after.
    fn start(&self, task: &HubTask, project: Option<ProjectId>) {
        let Some(sender) = self.state.borrow().sender.clone() else {
            return;
        };
        let key = (
            task.hub.clone(),
            task.task.task.tracker,
            task.task.task.task_id.clone(),
        );
        self.state.borrow_mut().starting.push(key.clone());
        self.redraw();
        let reply = sender(task.hub.clone(), start_command(task, project));
        let (page, title) = (self.clone(), task.task.title.clone());
        glib::spawn_future_local(async move {
            let answer = reply.await;
            {
                let mut state = page.state.borrow_mut();
                state.starting.retain(|k| *k != key);
                state.refusal = answer.as_ref().err().map(|why| start_error(&title, why));
            }
            match answer {
                Ok(CommandResult::Task { task }) => {
                    {
                        let mut state = page.state.borrow_mut();
                        if let Some((_, Ok(tasks))) =
                            state.read.iter_mut().find(|(h, _)| *h == key.0)
                            && let Some(old) = tasks
                                .iter_mut()
                                .find(|t| t.task.tracker == key.1 && t.task.task_id == key.2)
                        {
                            *old = task;
                        }
                    }
                    page.redraw();
                }
                _ => page.redraw(),
            }
            page.refresh();
        });
    }

    fn redraw(&self) {
        while let Some(child) = self.column.first_child() {
            self.column.remove(&child);
        }
        let (machines, read, ledger, only, starting, refusal, expanded) = {
            let state = self.state.borrow();
            (
                state.machines.clone(),
                state.read.clone(),
                state.ledger.clone(),
                state.only.clone(),
                state.starting.clone(),
                state.refusal.clone(),
                state.expanded.clone(),
            )
        };
        let hubs = hubs(&machines);
        let several = hubs.len() > 1;
        let hub_name = |id: &HostId| {
            hubs.iter()
                .find(|m| &m.host_id == id)
                .map_or_else(|| id.to_string(), |m| m.name.clone())
        };
        let projects = projects(&machines);
        let project_name = |id: &ProjectId| {
            projects
                .iter()
                .find(|(p, _)| p == id)
                .map_or_else(|| id.to_string(), |(_, name)| name.clone())
        };
        let tasks = self.tasks();
        let entries = self.entries();
        let (under_way, done) = native(&entries, &tasks, only.as_ref());
        let shown = sections(&unreferenced(&tasks, &entries), project_name, only.as_ref());
        let count = |section: TaskSection| {
            shown
                .iter()
                .filter(|s| s.section == section)
                .flat_map(|s| &s.groups)
                .map(|g| g.tasks.len())
                .sum::<usize>()
        };
        self.status.set_label(&if hubs.is_empty() {
            String::new()
        } else {
            format!(
                "{} under way · {} assigned to you · {} for the agent",
                under_way.len(),
                count(TaskSection::AssignedToMe),
                count(TaskSection::ForTheAgent)
            )
        });
        if hubs.is_empty() {
            self.column.append(
                &adw::StatusPage::builder()
                    .icon_name("checkbox-checked-symbolic")
                    .title("Tasks need a hub")
                    .description(
                        "Your agent’s tasks, Basecamp to-dos and Jira issues come through a hub.",
                    )
                    .build(),
            );
            return;
        }
        if let Some(only) = &only {
            let all = design::button("Show all", Kind::Secondary);
            let page = self.clone();
            all.connect_clicked(move |_| page.filter(None));
            self.column.append(&design::callout(
                Tone::Info,
                &format!("Only {}’s tasks", project_name(only)),
                "",
                &[all],
            ));
        }
        if let Some(refusal) = refusal {
            let dismiss = design::button("Dismiss", Kind::Secondary);
            let page = self.clone();
            dismiss.connect_clicked(move |_| {
                page.state.borrow_mut().refusal = None;
                page.redraw();
            });
            self.column
                .append(&design::callout(Tone::Danger, &refusal, "", &[dismiss]));
        }
        for hub in &hubs {
            fn failed<T>(list: &[(HostId, Result<T, String>)], hub: &HostId) -> Option<String> {
                list.iter()
                    .find(|(h, _)| h == hub)
                    .and_then(|(_, read)| read.as_ref().err().cloned())
            }
            let mut whys: Vec<String> =
                [failed(&ledger, &hub.host_id), failed(&read, &hub.host_id)]
                    .into_iter()
                    .flatten()
                    .collect();
            whys.dedup();
            if !whys.is_empty() {
                let again = design::button("Try again", Kind::Secondary);
                let page = self.clone();
                again.connect_clicked(move |_| page.refresh());
                self.column.append(&design::callout(
                    Tone::Danger,
                    &format!("Couldn’t list the tasks on {}", hub_name(&hub.host_id)),
                    &whys.join(" "),
                    &[again],
                ));
            }
        }
        if read.is_empty() && ledger.is_empty() {
            let spinner = gtk::Spinner::builder()
                .spinning(true)
                .margin_top(48)
                .build();
            self.column.append(&spinner);
            return;
        }
        let heading = |title: &str| {
            let heading = gtk::Label::builder().label(title).xalign(0.0).build();
            heading.add_css_class("title-4");
            heading
        };
        let native_group = |entries: &[HubEntry], empty: Option<&str>| {
            let group = design::group("", None);
            if entries.is_empty()
                && let Some(empty) = empty
            {
                let row = adw::ActionRow::builder().title(empty).build();
                row.add_css_class("dim-label");
                group.add(&row);
            }
            for entry in entries {
                let hub = several.then(|| hub_name(&entry.hub));
                let open = expanded
                    .iter()
                    .any(|(h, id)| *h == entry.hub && *id == entry.entry.entry_id);
                group.add(&self.native_task_row(entry, hub.as_deref(), open, &tasks, &machines));
            }
            group
        };
        self.column.append(&heading("Under way"));
        self.column
            .append(&native_group(&under_way, Some("No tasks under way")));
        for section in shown {
            self.column.append(&heading(section_title(section.section)));
            if section.groups.is_empty() {
                let group = design::group("", None);
                let empty = adw::ActionRow::builder()
                    .title(section_empty(section.section))
                    .build();
                empty.add_css_class("dim-label");
                group.add(&empty);
                self.column.append(&group);
            }
            for group in &section.groups {
                let box_ = design::group(&group.title, None);
                if !group.linked {
                    box_.set_description(Some("Feeds no herder project"));
                }
                for task in &group.tasks {
                    let going = starting.iter().any(|(h, t, id)| {
                        *h == task.hub
                            && *t == task.task.task.tracker
                            && *id == task.task.task.task_id
                    });
                    let hub = several.then(|| hub_name(&task.hub));
                    box_.add(&self.task_row(task, hub.as_deref(), going, &projects));
                }
                self.column.append(&box_);
            }
        }
        if !done.is_empty() {
            self.column.append(&heading("Done"));
            self.column.append(&native_group(&done, None));
        }
    }

    /// A native task: its goal, status, whether it stalled and what it waits on; opened, its
    /// sessions, references, evidence, the message it came from, and each write-back that
    /// failed. Nothing on it changes the task: the agent owns it.
    // screen: native-task
    fn native_task_row(
        &self,
        entry: &HubEntry,
        hub: Option<&str>,
        expanded: bool,
        tasks: &[HubTask],
        machines: &[Machine],
    ) -> adw::ExpanderRow {
        let spec = &entry.entry.spec;
        let row = adw::ExpanderRow::builder()
            .title(glib::markup_escape_text(&spec.goal))
            .subtitle(glib::markup_escape_text(&native_status(entry, hub)))
            .title_lines(2)
            .subtitle_lines(2)
            .expanded(expanded)
            .build();
        row.add_suffix(&design::status(
            native_words(spec.status).0,
            native_tone(&entry.entry),
        ));
        for failure in entry
            .entry
            .write_backs
            .iter()
            .filter_map(write_back_failure)
        {
            row.add_row(&design::status_row(
                &failure,
                "Its tracker was left as it was",
                Some(Tone::Danger),
                None,
                &[],
                false,
            ));
        }
        for session in &spec.sessions {
            let open = design::button("Open", Kind::Ghost);
            open.set_tooltip_text(Some("Open the session in herder"));
            let (page, host, id) = (
                self.clone(),
                session.host_id.clone(),
                session.session_id.clone(),
            );
            open.connect_clicked(move |_| {
                let open = page.state.borrow().open_session.clone();
                if let Some(open) = open {
                    open(&host, &id);
                }
            });
            row.add_row(&design::status_row(
                &session_name(machines, &session.session_id),
                "A session on this task",
                None,
                Some(&gtk::Image::from_icon_name("utilities-terminal-symbolic").upcast()),
                &[open.upcast()],
                false,
            ));
        }
        for reference in &spec.refs {
            let (title, words, url) = ref_words(reference, tasks);
            let logo: gtk::Widget = match &reference.target {
                LedgerRefTarget::Task(task) => {
                    crate::integrations::logo(Some(crate::trackers::logo(task.tracker)), 20)
                }
                LedgerRefTarget::Url(_) => {
                    gtk::Image::from_icon_name("herder-link-symbolic").upcast()
                }
            };
            let link = design::status_row(&title, &words, None, Some(&logo), &[], true);
            link.set_tooltip_text(Some(&url));
            let page = self.clone();
            link.connect_activated(move |_| page.open_url(&url));
            row.add_row(&link);
        }
        for (text, kind, url) in spec.evidence.iter().filter_map(evidence_words) {
            let shown = design::status_row(
                &text,
                kind,
                None,
                Some(&gtk::Image::from_icon_name("checkbox-checked-symbolic").upcast()),
                &[],
                url.is_some(),
            );
            if let Some(url) = url {
                let page = self.clone();
                shown.connect_activated(move |_| page.open_url(&url));
            }
            row.add_row(&shown);
        }
        if let Some(from) = from_words(spec.from.len()) {
            row.add_row(&design::status_row(
                &from,
                "Tell the agent there to change this task",
                None,
                Some(&gtk::Image::from_icon_name("chat-message-new-symbolic").upcast()),
                &[],
                false,
            ));
        }
        let (page, key) = (
            self.clone(),
            (entry.hub.clone(), entry.entry.entry_id.clone()),
        );
        row.connect_expanded_notify(move |row| {
            let mut state = page.state.borrow_mut();
            state.expanded.retain(|k| *k != key);
            if row.is_expanded() {
                state.expanded.push(key.clone());
            }
        });
        row
    }

    /// A task's row: its tracker's logo, title and state, its session's and pull request's
    /// links and Start; the row opens the task's page.
    fn task_row(
        &self,
        task: &HubTask,
        hub: Option<&str>,
        going: bool,
        projects: &[(ProjectId, String)],
    ) -> adw::ActionRow {
        let tracker = task.task.task.tracker;
        let mut suffixes: Vec<gtk::Widget> = Vec::new();
        if let (Some(host), Some(session)) = (&task.task.host_id, &task.task.session_id) {
            let open = design::button("Session", Kind::Ghost);
            open.set_tooltip_text(Some("Open its session in herder"));
            let (page, host, session) = (self.clone(), host.clone(), session.clone());
            open.connect_clicked(move |_| {
                let open = page.state.borrow().open_session.clone();
                if let Some(open) = open {
                    open(&host, &session);
                }
            });
            suffixes.push(open.upcast());
        }
        if let Some(url) = &task.task.pr_url {
            let open = design::button("Pull request", Kind::Ghost);
            open.set_tooltip_text(Some(url));
            let (page, url) = (self.clone(), url.clone());
            open.connect_clicked(move |_| page.open_url(&url));
            suffixes.push(open.upcast());
        }
        if startable(task.task.state) {
            suffixes.push(self.start_button(task, going, projects));
        }
        let (_, tone) = state_words(task.task.state);
        let row = design::status_row(
            &task.task.title,
            &task_status(task, hub),
            Some(tone),
            Some(&crate::integrations::logo(
                Some(crate::trackers::logo(tracker)),
                28,
            )),
            &suffixes,
            false,
        );
        row.set_activatable(true);
        row.set_tooltip_text(Some(&format!("Open in {}", crate::trackers::name(tracker))));
        let (page, url) = (self.clone(), task.task.task.url.clone());
        row.connect_activated(move |_| page.open_url(&url));
        row
    }

    /// **Start**: a button for a task whose tracker project feeds a herder project; for one
    /// that feeds none, a menu of the herder projects to run it in.
    // screen: task-start
    fn start_button(
        &self,
        task: &HubTask,
        going: bool,
        projects: &[(ProjectId, String)],
    ) -> gtk::Widget {
        if task.task.project_id.is_some() {
            let start = design::button("Start", Kind::Secondary);
            start.set_sensitive(!going);
            let (page, task) = (self.clone(), task.clone());
            start.connect_clicked(move |_| page.start(&task, None));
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
        for (id, name) in projects {
            let entry = design::button(name, Kind::Ghost);
            entry.set_halign(gtk::Align::Fill);
            let (page, task, id, popover) =
                (self.clone(), task.clone(), id.clone(), popover.clone());
            entry.connect_clicked(move |_| {
                popover.popdown();
                page.start(&task, Some(id.clone()));
            });
            list.append(&entry);
        }
        if projects.is_empty() {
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
        menu.upcast()
    }
}

#[cfg(test)]
pub mod fixtures {
    use herder_protocol::{
        HostId, ProjectId, SessionId, TaskRef, TaskSection, TaskState, Tracker, TrackerTask,
    };

    /// A task of the fake trackers.
    pub fn task(
        tracker: Tracker,
        id: &str,
        title: &str,
        section: TaskSection,
        project: Option<&str>,
        state: TaskState,
    ) -> TrackerTask {
        let (tracker_project, tracker_project_name, url) = match tracker {
            Tracker::Basecamp => (
                "2085958499",
                "Website",
                format!("https://3.basecamp.com/1/buckets/2085958499/todos/{id}"),
            ),
            Tracker::Jira => (
                "WEB",
                "WEB",
                format!("https://acme.atlassian.net/browse/{id}"),
            ),
        };
        let ran = !matches!(state, TaskState::New);
        TrackerTask {
            task: TaskRef {
                tracker,
                task_id: id.to_owned(),
                url,
            },
            title: title.to_owned(),
            tracker_project: tracker_project.to_owned(),
            tracker_project_name: tracker_project_name.to_owned(),
            section,
            project_id: project.map(ProjectId::new),
            state,
            host_id: ran.then(|| HostId::new("devbox")),
            session_id: (ran && state != TaskState::Queued).then(|| SessionId::new("s-r5")),
            pr_url: (state == TaskState::PrOpen)
                .then(|| "https://github.com/herder-sh/herder/pull/1400".to_owned()),
            message: (state == TaskState::Failed)
                .then(|| "the run ended without a pull request".to_owned()),
            entry_id: None,
        }
    }

    /// The tasks home-hub lists: one in every state, assigned to the person and the agent's,
    /// linked to `project` or not.
    pub fn tasks(project: &str) -> Vec<TrackerTask> {
        use TaskSection::{AssignedToMe, ForTheAgent};
        use TaskState::*;
        vec![
            task(
                Tracker::Jira,
                "WEB-12",
                "Fix the login redirect",
                AssignedToMe,
                Some(project),
                New,
            ),
            task(
                Tracker::Jira,
                "WEB-31",
                "Cache the avatars",
                AssignedToMe,
                None,
                PrOpen,
            ),
            task(
                Tracker::Basecamp,
                "7001",
                "Add a dark mode toggle",
                ForTheAgent,
                Some(project),
                Running,
            ),
            task(
                Tracker::Basecamp,
                "7002",
                "Translate the settings page",
                ForTheAgent,
                Some(project),
                Queued,
            ),
            task(
                Tracker::Basecamp,
                "7003",
                "Update the pricing table",
                ForTheAgent,
                Some(project),
                PrOpen,
            ),
            task(
                Tracker::Basecamp,
                "7004",
                "Retire the old API keys",
                ForTheAgent,
                Some(project),
                Failed,
            ),
            task(
                Tracker::Basecamp,
                "7005",
                "Move the blog to the new host",
                ForTheAgent,
                Some(project),
                ClosedInTracker,
            ),
            task(
                Tracker::Jira,
                "WEB-40",
                "Index the search page",
                ForTheAgent,
                Some(project),
                New,
            ),
        ]
    }
}

#[cfg(test)]
pub mod ledger_fixtures {
    use herder_protocol::{
        HostId, LedgerEntry, LedgerEntryId, LedgerEntrySpec, LedgerEvidence, LedgerKind, LedgerRef,
        LedgerRefRole, LedgerRefTarget, LedgerSession, LedgerStatus, LedgerWait, LedgerWriteBack,
        LedgerWriteBackState, PromptId, QuestionId, SessionId, TaskRef, Timestamp, Tracker,
    };

    /// A native task, made up, changed `minutes` after the first.
    pub fn entry(id: &str, goal: &str, status: LedgerStatus, minutes: i64) -> LedgerEntry {
        let at = Timestamp::from_second(1_798_000_000 + minutes * 60).expect("a time");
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
                tasks: true,
            },
            created_at: at,
            updated_at: at,
            stalled: false,
            write_backs: Vec::new(),
            answered_at: None,
            seen_at: None,
        }
    }

    fn session(id: &str) -> LedgerSession {
        LedgerSession {
            session_id: SessionId::new(id),
            host_id: HostId::new("devbox"),
        }
    }

    /// A tracker item of the fake trackers, as `tasks::fixtures` lists it.
    pub fn item(tracker: Tracker, id: &str) -> TaskRef {
        TaskRef {
            tracker,
            task_id: id.to_owned(),
            url: match tracker {
                Tracker::Basecamp => {
                    format!("https://3.basecamp.com/1/buckets/2085958499/todos/{id}")
                }
                Tracker::Jira => format!("https://acme.atlassian.net/browse/{id}"),
            },
        }
    }

    /// The person's native tasks on home-hub: one in each status, a stalled one, one blocked
    /// on each kind of wait, two referencing tracker items `tasks::fixtures` lists (so those
    /// show only on them), and a done one whose write-back failed.
    pub fn entries() -> Vec<LedgerEntry> {
        let mut checkout = entry(
            "t-1",
            "Fix the flaky checkout test",
            LedgerStatus::Active,
            50,
        );
        checkout.spec.sessions = vec![session("s-r5")];
        checkout.spec.from = vec![PromptId::new("prompt-a"), PromptId::new("prompt-b")];
        checkout.spec.refs = vec![LedgerRef {
            target: LedgerRefTarget::Url("https://github.com/herder-sh/demo/issues/88".to_owned()),
            role: LedgerRefRole::Related,
            title: Some("Checkout test fails on Mondays".to_owned()),
        }];
        let mut search = entry("t-2", "Index the search page", LedgerStatus::Blocked, 40);
        search.spec.sessions = vec![session("s-r7")];
        search.spec.refs = vec![LedgerRef {
            target: LedgerRefTarget::Task(item(Tracker::Jira, "WEB-40")),
            role: LedgerRefRole::Completes,
            title: None,
        }];
        search.spec.blocked_on = Some(Box::new(LedgerWait::Pr {
            url: "https://github.com/herder-sh/demo/pull/1412".to_owned(),
        }));
        let mut colour = entry(
            "t-3",
            "Choose the new logo colour",
            LedgerStatus::Blocked,
            30,
        );
        colour.spec.blocked_on = Some(Box::new(LedgerWait::Question {
            session_id: SessionId::new("s-agent"),
            question_id: QuestionId::new("q-colour"),
        }));
        let mut notes = entry("t-4", "Draft the release notes", LedgerStatus::Active, 20);
        notes.stalled = true;
        let sidebar = entry("t-5", "Tidy the docs sidebar", LedgerStatus::Open, 10);
        let mut pricing = entry("t-6", "Update the pricing table", LedgerStatus::Done, 60);
        pricing.spec.sessions = vec![session("s-r8")];
        pricing.spec.refs = vec![LedgerRef {
            target: LedgerRefTarget::Task(item(Tracker::Basecamp, "7003")),
            role: LedgerRefRole::Completes,
            title: None,
        }];
        pricing.spec.evidence = vec![LedgerEvidence::Pr {
            url: "https://github.com/herder-sh/demo/pull/1400".to_owned(),
        }];
        pricing.write_backs = vec![LedgerWriteBack {
            task: item(Tracker::Basecamp, "7003"),
            state: LedgerWriteBackState::Failed {
                reason: "your Basecamp account can’t reach that project".to_owned(),
            },
        }];
        let bucket = entry("t-7", "Rename the staging bucket", LedgerStatus::Dropped, 5);
        vec![checkout, search, colour, notes, sidebar, pricing, bucket]
    }
}

#[cfg(test)]
mod tests {
    use herder_protocol::{HostId, ProjectId, TaskSection, TaskState, Tracker};

    use super::fixtures::task;
    use super::*;

    fn on(hub: &str, task: TrackerTask) -> HubTask {
        HubTask {
            hub: HostId::new(hub),
            task,
        }
    }

    fn named(id: &ProjectId) -> String {
        match id.to_string().as_str() {
            "p-site" => "Website".to_owned(),
            "p-app" => "app".to_owned(),
            other => other.to_owned(),
        }
    }

    #[test]
    fn tasks_are_grouped_by_herder_project_with_unlinked_tracker_projects_last() {
        use TaskSection::{AssignedToMe, ForTheAgent};
        let tasks = vec![
            on(
                "h",
                task(
                    Tracker::Jira,
                    "WEB-1",
                    "unlinked",
                    AssignedToMe,
                    None,
                    TaskState::New,
                ),
            ),
            on(
                "h",
                task(
                    Tracker::Jira,
                    "WEB-2",
                    "site",
                    AssignedToMe,
                    Some("p-site"),
                    TaskState::New,
                ),
            ),
            on(
                "h",
                task(
                    Tracker::Basecamp,
                    "3",
                    "app",
                    AssignedToMe,
                    Some("p-app"),
                    TaskState::New,
                ),
            ),
            on(
                "h",
                task(
                    Tracker::Basecamp,
                    "4",
                    "agent",
                    ForTheAgent,
                    Some("p-app"),
                    TaskState::Running,
                ),
            ),
            on(
                "h",
                task(
                    Tracker::Basecamp,
                    "5",
                    "app again",
                    AssignedToMe,
                    Some("p-app"),
                    TaskState::New,
                ),
            ),
        ];
        let shown = sections(&tasks, named, None);
        assert_eq!(shown.len(), 2);
        assert_eq!(shown[0].section, AssignedToMe);
        let groups: Vec<(&str, bool, Vec<&str>)> = shown[0]
            .groups
            .iter()
            .map(|g| {
                (
                    g.title.as_str(),
                    g.linked,
                    g.tasks.iter().map(|t| t.task.title.as_str()).collect(),
                )
            })
            .collect();
        assert_eq!(
            groups,
            vec![
                ("app", true, vec!["app", "app again"]),
                ("Website", true, vec!["site"]),
                ("Jira · WEB", false, vec!["unlinked"]),
            ]
        );
        assert_eq!(shown[1].section, ForTheAgent);
        assert_eq!(shown[1].groups.len(), 1);
        assert_eq!(shown[1].groups[0].tasks[0].task.title, "agent");
    }

    #[test]
    fn a_project_filters_tasks_to_its_own() {
        let tasks: Vec<HubTask> = fixtures::tasks("p-app")
            .into_iter()
            .map(|t| on("h", t))
            .collect();
        let only = ProjectId::new("p-app");
        let shown = sections(&tasks, named, Some(&only));
        let all: Vec<&HubTask> = shown
            .iter()
            .flat_map(|s| &s.groups)
            .flat_map(|g| &g.tasks)
            .collect();
        assert_eq!(all.len(), 7);
        assert!(
            all.iter()
                .all(|t| t.task.project_id.as_ref() == Some(&only))
        );
    }

    #[test]
    fn a_projects_count_is_its_open_agent_tasks() {
        let tasks: Vec<HubTask> = fixtures::tasks("p-app")
            .into_iter()
            .map(|t| on("h", t))
            .collect();
        // Running, queued and new; not the PR open, failed, closed or assigned ones.
        assert_eq!(open_agent_tasks(&tasks, &ProjectId::new("p-app")), 3);
        assert_eq!(open_agent_tasks(&tasks, &ProjectId::new("p-site")), 0);
        assert_eq!(count_words(1), "1 agent task");
        assert_eq!(count_words(3), "3 agent tasks");
    }

    #[test]
    fn each_state_has_its_word_and_start_waits_for_a_run_to_end() {
        let words: Vec<&str> = [
            TaskState::New,
            TaskState::Queued,
            TaskState::Running,
            TaskState::PrOpen,
            TaskState::Failed,
            TaskState::ClosedInTracker,
        ]
        .into_iter()
        .map(|s| state_words(s).0)
        .collect();
        assert_eq!(
            words,
            [
                "New",
                "Queued",
                "Running",
                "PR open",
                "Failed",
                "Closed in tracker"
            ]
        );
        assert!(startable(TaskState::New));
        assert!(startable(TaskState::Failed));
        assert!(startable(TaskState::PrOpen));
        assert!(startable(TaskState::ClosedInTracker));
        assert!(!startable(TaskState::Queued));
        assert!(!startable(TaskState::Running));
    }

    #[test]
    fn a_rows_status_says_state_tracker_project_hub_and_why_it_failed() {
        let failed = on(
            "h",
            task(
                Tracker::Basecamp,
                "9",
                "t",
                TaskSection::ForTheAgent,
                Some("p-app"),
                TaskState::Failed,
            ),
        );
        assert_eq!(
            task_status(&failed, Some("home-hub")),
            "Basecamp · Failed · Website · on home-hub · the run ended without a pull request"
        );
        let unlinked = on(
            "h",
            task(
                Tracker::Jira,
                "WEB-1",
                "t",
                TaskSection::AssignedToMe,
                None,
                TaskState::New,
            ),
        );
        assert_eq!(task_status(&unlinked, None), "Jira · New");
    }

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
        assert_eq!(
            start_error("Fix it", crate::app::NEWER_HERDER),
            format!("Couldn’t start “Fix it”. {}", crate::app::NEWER_HERDER)
        );
    }

    fn listed() -> (Vec<HubTask>, Vec<HubEntry>) {
        let tasks = fixtures::tasks("p-app")
            .into_iter()
            .map(|t| on("h", t))
            .collect();
        let entries = super::ledger_fixtures::entries()
            .into_iter()
            .map(|entry| HubEntry {
                hub: HostId::new("h"),
                entry,
            })
            .collect();
        (tasks, entries)
    }

    #[test]
    fn a_tracker_item_a_native_task_references_shows_only_on_that_task() {
        let (tasks, entries) = listed();
        let rows: Vec<String> = unreferenced(&tasks, &entries)
            .iter()
            .map(|t| t.task.task.task_id.clone())
            .collect();
        // WEB-40 and 7003 are on native tasks; every other item is a row of its own.
        assert_eq!(rows, ["WEB-12", "WEB-31", "7001", "7002", "7004", "7005"]);
        assert_eq!(unreferenced(&tasks, &[]).len(), 8);
    }

    #[test]
    fn native_tasks_are_under_way_in_order_then_done_last_changed_first() {
        let (tasks, entries) = listed();
        let goals = |list: &[HubEntry]| -> Vec<String> {
            list.iter().map(|e| e.entry.spec.goal.clone()).collect()
        };
        let (under_way, done) = native(&entries, &tasks, None);
        assert_eq!(
            goals(&under_way),
            [
                "Fix the flaky checkout test",
                "Index the search page",
                "Choose the new logo colour",
                "Draft the release notes",
                "Tidy the docs sidebar",
            ]
        );
        assert_eq!(
            goals(&done),
            ["Update the pricing table", "Rename the staging bucket"]
        );
        // A project's: those referencing one of its tracker items.
        let (under_way, done) = native(&entries, &tasks, Some(&ProjectId::new("p-app")));
        assert_eq!(goals(&under_way), ["Index the search page"]);
        assert_eq!(goals(&done), ["Update the pricing table"]);
        assert!(
            native(&entries, &tasks, Some(&ProjectId::new("p-site")))
                .0
                .is_empty()
        );
    }

    #[test]
    fn a_native_tasks_row_says_status_stalled_what_it_waits_on_and_a_failed_write_back() {
        let (_, entries) = listed();
        let status: Vec<String> = entries.iter().map(|e| native_status(e, None)).collect();
        assert_eq!(
            status,
            [
                "",
                "Waits on a pull request",
                "Waits on your answer",
                "Stalled",
                "",
                "Tracker not updated",
                "",
            ]
        );
        assert_eq!(native_status(&entries[0], Some("home-hub")), "on home-hub");
        assert_eq!(native_tone(&entries[3].entry), Tone::Danger);
        assert_eq!(native_tone(&entries[1].entry), Tone::Warning);
        assert_eq!(
            waits_on(&LedgerWait::Text {
                text: "the DNS change ".to_owned()
            }),
            "Waits on the DNS change"
        );
        assert_eq!(
            write_back_failure(&entries[5].entry.write_backs[0]).as_deref(),
            Some("Couldn’t update Basecamp 7003. Your Basecamp account can’t reach that project.")
        );
    }

    #[test]
    fn a_reference_says_its_role_and_takes_a_listed_items_title_and_state() {
        let (tasks, entries) = listed();
        assert_eq!(
            ref_words(&entries[1].entry.spec.refs[0], &tasks),
            (
                "Index the search page".to_owned(),
                "Completes · Jira · New".to_owned(),
                "https://acme.atlassian.net/browse/WEB-40".to_owned()
            )
        );
        assert_eq!(
            ref_words(&entries[0].entry.spec.refs[0], &tasks),
            (
                "Checkout test fails on Mondays".to_owned(),
                "Related · Link".to_owned(),
                "https://github.com/herder-sh/demo/issues/88".to_owned()
            )
        );
        // An item not listed is named by its tracker and id.
        let unlisted = LedgerRef {
            target: LedgerRefTarget::Task(super::ledger_fixtures::item(Tracker::Jira, "OPS-3")),
            role: LedgerRefRole::Related,
            title: None,
        };
        assert_eq!(ref_words(&unlisted, &tasks).0, "Jira OPS-3");
        assert_eq!(ref_words(&unlisted, &tasks).1, "Related · Jira");
        assert_eq!(from_words(0), None);
        assert_eq!(
            from_words(1).as_deref(),
            Some("From your message in the agent’s chat")
        );
        assert_eq!(
            from_words(2).as_deref(),
            Some("From 2 of your messages in the agent’s chat")
        );
        let pr = "https://github.com/herder-sh/demo/pull/1400".to_owned();
        assert_eq!(
            evidence_words(&LedgerEvidence::Pr { url: pr.clone() }),
            Some((pr.clone(), "Pull request", Some(pr)))
        );
        assert_eq!(
            evidence_words(&LedgerEvidence::Answer {
                text: "answered in the chat".to_owned()
            }),
            Some(("answered in the chat".to_owned(), "Answer", None))
        );
        assert_eq!(evidence_words(&LedgerEvidence::Unknown), None);
    }

    #[test]
    fn start_sends_p42s_start_task() {
        let (tasks, _) = listed();
        assert_eq!(
            start_command(&tasks[1], Some(ProjectId::new("p-app"))),
            CommandBody::StartTask {
                tracker: Tracker::Jira,
                task_id: "WEB-31".to_owned(),
                project_id: Some(ProjectId::new("p-app")),
            }
        );
    }
}
