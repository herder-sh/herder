//! A task's page, as a panel over the board (`docs/specs/agent-todos.md`, Decided in P43.5):
//! its title, project, area and source; a stepper of its stages; its Spec, the criteria a
//! separate checker records with their evidence; what it links to; a short timeline; and
//! Send back while it is being checked. A tracker item no task took up shows what its hub
//! says of it, and Start.

use std::rc::Rc;

use adw::prelude::*;
use gtk::pango;
use herder_client_core::{TaskStage, check_count, task_stage};
use herder_protocol::{
    AreaId, HostId, LedgerCriterionState, LedgerEntry, LedgerEvidence, LedgerRefRole,
    LedgerRefTarget, LedgerWriteBackState, ProjectArea, SessionId, Timestamp, Tracker, TrackerTask,
};

use crate::task_board::{Action, Card, STAGES, passed_words, stage_word};

/// What the page's buttons do.
#[derive(Clone)]
pub struct PageActions {
    pub close: Rc<dyn Fn()>,
    pub open_url: Rc<dyn Fn(&str)>,
    pub open_session: crate::tasks::OpenSession,
    /// Sends the task back from checking, asking why first.
    pub send_back: Rc<dyn Fn()>,
    /// Answers the agent's question, asking for the answer first.
    pub answer: Rc<dyn Fn()>,
    /// Moves the task to another area of its project.
    pub set_area: Rc<dyn Fn(AreaId)>,
    /// Starts a tracker item.
    pub start: Rc<dyn Fn()>,
}

/// A session's host, name and state, as the machines list it.
pub type SessionOf<'a> = &'a dyn Fn(&SessionId) -> Option<(HostId, String, String)>;

/// What the page shows of the task beyond its card.
pub struct PageData<'a> {
    pub card: &'a Card,
    pub entry: Option<&'a LedgerEntry>,
    pub item: Option<&'a TrackerTask>,
    pub project_name: String,
    /// Its project's areas, for the picker; empty where it cannot move.
    pub areas: Vec<&'a ProjectArea>,
    /// A session's name and state, as the machines list it.
    pub session: SessionOf<'a>,
    pub starting: bool,
}

/// A time on the timeline: "09:12" today, else "Dec 28, 09:12".
pub fn when(at: Timestamp, today: Timestamp) -> String {
    let zone = jiff::tz::TimeZone::system();
    let local = at.to_zoned_datetime(zone);
    if at >= today {
        local.strftime("%H:%M").to_string()
    } else {
        local.strftime("%b %-d, %H:%M").to_string()
    }
}

/// A criterion's glyph and its colour class.
pub fn criterion_glyph(state: LedgerCriterionState) -> (&'static str, &'static str) {
    match state {
        LedgerCriterionState::Passed => ("object-select-symbolic", "success"),
        LedgerCriterionState::Failed => ("window-close-symbolic", "danger"),
        LedgerCriterionState::NeedsPerson => ("avatar-default-symbolic", "neutral"),
        _ => ("content-loading-symbolic", "neutral"),
    }
}

/// Where a task came from, in a few words.
pub fn source_words(entry: Option<&LedgerEntry>, item: Option<&TrackerTask>) -> String {
    let tracker = |t: Tracker| crate::trackers::name(t).to_owned();
    if let Some(item) = item {
        return tracker(item.task.tracker);
    }
    let Some(entry) = entry else {
        return String::new();
    };
    let referenced = entry.spec.refs.iter().find_map(|r| match &r.target {
        LedgerRefTarget::Task(task) if r.role == LedgerRefRole::Completes => Some(task.tracker),
        _ => None,
    });
    match referenced {
        Some(t) => tracker(t),
        None if !entry.spec.from.is_empty() => "From your message".to_owned(),
        None => "From the agent".to_owned(),
    }
}

/// The timeline: what the task's record holds, oldest first, as (time, what).
pub fn timeline(entry: &LedgerEntry, today: Timestamp) -> Vec<(String, String)> {
    let mut events: Vec<(Timestamp, String)> = vec![(
        entry.created_at,
        if entry.spec.from.is_empty() {
            "Task made".to_owned()
        } else {
            "Task made from your message".to_owned()
        },
    )];
    if let Some(answered) = entry.answered_at {
        events.push((answered, "Answered".to_owned()));
    }
    for write_back in &entry.write_backs {
        if let LedgerWriteBackState::Made { at } = write_back.state {
            events.push((
                at,
                format!(
                    "Completed in {}",
                    crate::trackers::name(write_back.task.tracker)
                ),
            ));
        }
    }
    if entry.updated_at > entry.created_at {
        let stage = task_stage(entry).map_or("Dropped", stage_word);
        events.push((entry.updated_at, format!("Last change · {stage}")));
    }
    events.sort_by_key(|(at, _)| *at);
    events
        .into_iter()
        .map(|(at, what)| (when(at, today), what))
        .collect()
}

fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .build();
    for class in classes {
        label.add_css_class(class);
    }
    label
}

fn dot(class: &str) -> gtk::Box {
    let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    dot.add_css_class("ds-dot");
    dot.add_css_class(class);
    dot.set_valign(gtk::Align::Center);
    dot
}

/// A section's heading: its title and a quiet count.
fn heading(title: &str, count: Option<&str>) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.set_margin_top(12);
    row.append(&label(title, &["heading"]));
    if let Some(count) = count {
        let count = label(count, &["dim-label", "caption", "numeric"]);
        count.set_valign(gtk::Align::Baseline);
        row.append(&count);
    }
    row
}

fn boxed() -> gtk::ListBox {
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    list
}

/// The stepper: each stage, those past ticked, the current one bold.
pub fn stepper(at: TaskStage) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.add_css_class("tasks-stepper");
    let current = STAGES.iter().position(|s| *s == at).unwrap_or(0);
    for (i, stage) in STAGES.iter().enumerate() {
        let step = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        if i < current {
            let tick = gtk::Image::from_icon_name("object-select-symbolic");
            tick.add_css_class("dim-label");
            step.append(&tick);
        } else {
            // The stage it is at in the text's colour, those ahead dimmed: no stage has a colour.
            let mark = dot(if i == current { "current" } else { "neutral" });
            if i > current {
                mark.add_css_class("later");
            }
            step.append(&mark);
        }
        let word = label(stage_word(*stage), &["caption"]);
        if i == current {
            word.add_css_class("heading");
        } else {
            word.add_css_class("dim-label");
        }
        step.append(&word);
        row.append(&step);
        if i + 1 < STAGES.len() {
            let line = gtk::Separator::new(gtk::Orientation::Horizontal);
            line.set_size_request(16, -1);
            line.set_valign(gtk::Align::Center);
            row.append(&line);
        }
    }
    row
}

/// A linked row: an icon, a title, a quiet note, and what a click does.
fn link_row(
    icon: Option<gtk::Widget>,
    title: &str,
    note: &str,
    act: Option<Rc<dyn Fn()>>,
    out: bool,
) -> gtk::ListBoxRow {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    line.set_margin_top(8);
    line.set_margin_bottom(8);
    line.set_margin_start(12);
    line.set_margin_end(12);
    if let Some(icon) = icon {
        line.append(&icon);
    }
    let title = label(title, &[]);
    title.set_wrap(false);
    title.set_ellipsize(pango::EllipsizeMode::End);
    line.append(&title);
    if !note.is_empty() {
        let note = label(note, &["dim-label", "caption"]);
        note.set_wrap(false);
        note.set_ellipsize(pango::EllipsizeMode::End);
        note.set_hexpand(true);
        line.append(&note);
    } else {
        title.set_hexpand(true);
    }
    if act.is_some() {
        let chevron = gtk::Image::from_icon_name(if out {
            "adw-external-link-symbolic"
        } else {
            "go-next-symbolic"
        });
        chevron.add_css_class("dim-label");
        line.append(&chevron);
    }
    let row = gtk::ListBoxRow::builder().child(&line).build();
    row.set_activatable(act.is_some());
    if let Some(act) = act {
        row.connect_activate(move |_| act());
    }
    row
}

fn icon(name: &str, class: Option<&str>) -> gtk::Widget {
    let image = gtk::Image::from_icon_name(name);
    match class {
        Some(class) => image.add_css_class(class),
        None => image.add_css_class("dim-label"),
    }
    image.upcast()
}

/// The page of `data`'s task.
// screen: task-page
pub fn task_page(data: &PageData, actions: &PageActions, today: Timestamp) -> gtk::Widget {
    let card = data.card;
    let column = gtk::Box::new(gtk::Orientation::Vertical, 6);
    column.set_margin_top(12);
    column.set_margin_bottom(24);
    column.set_margin_start(24);
    column.set_margin_end(24);

    let close = gtk::Button::builder().tooltip_text("Close (Esc)").build();
    close.add_css_class("flat");
    let inner = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    inner.append(&gtk::Image::from_icon_name("sidebar-show-right-symbolic"));
    inner.append(&gtk::Label::new(Some("Close · Esc")));
    close.set_child(Some(&inner));
    close.set_halign(gtk::Align::Start);
    close.add_css_class("dim-label");
    let closing = Rc::clone(&actions.close);
    close.connect_clicked(move |_| closing());
    column.append(&close);

    let top = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let titles = gtk::Box::new(gtk::Orientation::Vertical, 4);
    titles.set_hexpand(true);
    titles.append(&label(&card.title, &["title-4"]));
    let meta = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    meta.add_css_class("caption");
    let folder = gtk::Image::from_icon_name("folder-symbolic");
    folder.add_css_class("dim-label");
    meta.append(&folder);
    meta.append(&label(&data.project_name, &["dim-label"]));
    let area = area_picker(data, actions);
    if let Some(area) = area {
        meta.append(&label("·", &["dim-label"]));
        meta.append(&area);
    }
    let source = source_words(data.entry, data.item);
    if !source.is_empty() {
        meta.append(&label("·", &["dim-label"]));
        if let Some(tracker) = card.tracker {
            meta.append(&crate::tasks::tracker_mark(tracker));
        }
        meta.append(&label(&source, &["dim-label"]));
    }
    titles.append(&meta);
    top.append(&titles);
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    buttons.set_valign(gtk::Align::Start);
    if card
        .ask
        .as_ref()
        .is_some_and(|a| a.action == Action::Answer)
    {
        let answer = crate::design::button("Answer", crate::design::Kind::Secondary);
        let act = Rc::clone(&actions.answer);
        answer.connect_clicked(move |_| act());
        buttons.append(&answer);
    }
    if card.stage == Some(TaskStage::Checking) {
        let back = crate::design::button("Send back", crate::design::Kind::Secondary);
        back.set_tooltip_text(Some(
            "Tell the agent what is wrong and send it back to work",
        ));
        let act = Rc::clone(&actions.send_back);
        back.connect_clicked(move |_| act());
        buttons.append(&back);
    }
    if card.start {
        let start = crate::design::button("Start", crate::design::Kind::Secondary);
        start.set_sensitive(!data.starting);
        let act = Rc::clone(&actions.start);
        start.connect_clicked(move |_| act());
        buttons.append(&start);
    }
    top.append(&buttons);
    column.append(&top);

    if let Some(ask) = &card.ask {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        line.set_margin_top(6);
        let glyph = gtk::Image::from_icon_name(ask.icon);
        glyph.add_css_class(if ask.failure { "danger" } else { "dim-label" });
        glyph.set_valign(gtk::Align::Start);
        line.append(&glyph);
        line.append(&label(&ask.text, &[]));
        column.append(&line);
    }
    if let Some(stage) = card.stage {
        let steps = stepper(stage);
        steps.set_margin_top(8);
        column.append(&steps);
    }

    if let Some(entry) = data.entry {
        let checks = check_count(entry);
        let count = (checks.total > 0).then(|| passed_words(checks));
        column.append(&heading("Spec", count.as_deref()));
        let list = boxed();
        for criterion in &entry.spec.criteria {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            line.set_margin_top(8);
            line.set_margin_bottom(8);
            line.set_margin_start(12);
            line.set_margin_end(12);
            let (glyph, class) = criterion_glyph(criterion.state);
            let mark = gtk::Image::from_icon_name(glyph);
            mark.add_css_class(if class == "neutral" {
                "dim-label"
            } else {
                class
            });
            mark.set_valign(gtk::Align::Start);
            line.append(&mark);
            let texts = gtk::Box::new(gtk::Orientation::Vertical, 2);
            texts.append(&label(&criterion.text, &[]));
            if let Some(evidence) = &criterion.evidence {
                texts.append(&label(evidence, &["dim-label", "caption"]));
            }
            line.append(&texts);
            list.append(
                &gtk::ListBoxRow::builder()
                    .child(&line)
                    .activatable(false)
                    .build(),
            );
        }
        if entry.spec.criteria.is_empty() {
            list.append(&link_row(
                None,
                "No criteria yet",
                "The agent writes them before the work is checked",
                None,
                false,
            ));
        }
        column.append(&list);
        let note = label(
            "Checked by a separate agent against the evidence, never by the agent that did the work.",
            &["dim-label", "caption"],
        );
        note.set_margin_top(4);
        column.append(&note);
        let answer = entry.spec.evidence.iter().find_map(|e| match e {
            LedgerEvidence::Answer { text } => Some(text.clone()),
            _ => None,
        });
        if let Some(answer) = answer {
            column.append(&heading("Answer", None));
            let list = boxed();
            let text = label(&answer, &[]);
            text.set_selectable(true);
            text.set_margin_top(8);
            text.set_margin_bottom(8);
            text.set_margin_start(12);
            text.set_margin_end(12);
            list.append(
                &gtk::ListBoxRow::builder()
                    .child(&text)
                    .activatable(false)
                    .build(),
            );
            column.append(&list);
        }
    }

    let linked = linked_rows(data, actions);
    if !linked.is_empty() {
        column.append(&heading("Linked", Some(&linked.len().to_string())));
        let list = boxed();
        for row in linked {
            list.append(&row);
        }
        column.append(&list);
    }

    if let Some(entry) = data.entry {
        let events = timeline(entry, today);
        column.append(&heading("Timeline", None));
        let list = boxed();
        for (at, what) in events {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            line.set_margin_top(8);
            line.set_margin_bottom(8);
            line.set_margin_start(12);
            line.set_margin_end(12);
            let what = label(&what, &[]);
            what.set_hexpand(true);
            line.append(&what);
            line.append(&label(&at, &["dim-label", "caption", "numeric"]));
            list.append(
                &gtk::ListBoxRow::builder()
                    .child(&line)
                    .activatable(false)
                    .build(),
            );
        }
        column.append(&list);
    }
    if let Some(why) = &card.failed {
        column.append(&heading("Last run", None));
        column.append(&label(why, &["dim-label"]));
    }

    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&column)
        .build();
    scroller.upcast()
}

/// The area picker: a pop-up of the project's areas for a native task with a project that has
/// some, else the area's name, if any.
fn area_picker(data: &PageData, actions: &PageActions) -> Option<gtk::Widget> {
    let card = data.card;
    if data.entry.is_none() || data.areas.is_empty() {
        return card
            .place
            .area_name
            .as_deref()
            .map(|name| label(name, &["dim-label"]).upcast());
    }
    let names: Vec<&str> = data.areas.iter().map(|a| a.name.as_str()).collect();
    let mut model_names = names.clone();
    let unset = card.place.area.is_none();
    if unset {
        model_names.insert(0, "No area");
    }
    let picker = gtk::DropDown::from_strings(&model_names);
    picker.set_tooltip_text(Some("Area"));
    picker.update_property(&[gtk::accessible::Property::Label("Area")]);
    picker.add_css_class("flat");
    picker.add_css_class("tasks-area-picker");
    let at = card
        .place
        .area
        .as_ref()
        .and_then(|id| data.areas.iter().position(|a| &a.area_id == id))
        .map_or(0, |at| at + usize::from(unset));
    picker.set_selected(u32::try_from(at).unwrap_or(0));
    let ids: Vec<AreaId> = data.areas.iter().map(|a| a.area_id.clone()).collect();
    let current = card.place.area.clone();
    let set = Rc::clone(&actions.set_area);
    picker.connect_selected_notify(move |picker| {
        let at = picker.selected() as usize;
        let Some(at) = at.checked_sub(usize::from(unset)) else {
            return;
        };
        if let Some(id) = ids.get(at)
            && Some(id) != current.as_ref()
        {
            set(id.clone());
        }
    });
    Some(picker.upcast())
}

/// The Linked rows: tracker items, the PR, the sessions and the checker.
fn linked_rows(data: &PageData, actions: &PageActions) -> Vec<gtk::ListBoxRow> {
    let mut rows = Vec::new();
    let open = |url: String| -> Option<Rc<dyn Fn()>> {
        let act = Rc::clone(&actions.open_url);
        Some(Rc::new(move || act(&url)))
    };
    if let Some(entry) = data.entry {
        for reference in &entry.spec.refs {
            match &reference.target {
                LedgerRefTarget::Task(task) => {
                    let name = crate::trackers::name(task.tracker);
                    let failed = entry.write_backs.iter().find_map(|w| match &w.state {
                        LedgerWriteBackState::Failed { reason }
                            if w.task.tracker == task.tracker && w.task.task_id == task.task_id =>
                        {
                            Some(reason.clone())
                        }
                        _ => None,
                    });
                    let note = match (reference.role, failed) {
                        (_, Some(reason)) => format!("Not completed: {reason}"),
                        (LedgerRefRole::Completes, None) => "Completes when checks pass".to_owned(),
                        (LedgerRefRole::Related, None) => "Related".to_owned(),
                    };
                    let title = match task.tracker {
                        Tracker::Basecamp => format!("{name} to-do"),
                        Tracker::Jira => format!("{name} {}", task.task_id),
                    };
                    rows.push(link_row(
                        Some(crate::tasks::tracker_mark(task.tracker).upcast()),
                        &title,
                        &note,
                        open(task.url.clone()),
                        true,
                    ));
                }
                LedgerRefTarget::Url(url) => rows.push(link_row(
                    Some(icon("adw-external-link-symbolic", None)),
                    reference.title.as_deref().unwrap_or(url),
                    "Link",
                    open(url.clone()),
                    true,
                )),
            }
        }
    }
    if let Some(item) = data.item {
        let name = crate::trackers::name(item.task.tracker);
        rows.push(link_row(
            Some(crate::tasks::tracker_mark(item.task.tracker).upcast()),
            &format!("{name} · {}", item.tracker_project_name),
            &item.title,
            open(item.task.url.clone()),
            true,
        ));
    }
    if let Some(pr) = &data.card.pr {
        let note = pr.state.map(|(_, word)| word).unwrap_or_default();
        rows.push(link_row(
            Some(icon("herder-pull-request-symbolic", None)),
            &format!("PR {}", pr.label()),
            note,
            open(pr.url.clone()),
            true,
        ));
    }
    let mut session_row = |session: &SessionId, checker: bool| {
        let found = (data.session)(session);
        let (title, note) = match &found {
            Some((_, name, state)) if checker => (format!("Checker · {name}"), state.clone()),
            Some((_, name, state)) => (name.clone(), state.clone()),
            None if checker => ("Checker session".to_owned(), "not listed".to_owned()),
            None => ("Session".to_owned(), "not listed".to_owned()),
        };
        let act: Option<Rc<dyn Fn()>> = found.map(|(host, _, _)| {
            let (act, session) = (Rc::clone(&actions.open_session), session.clone());
            Rc::new(move || act(&host, &session)) as Rc<dyn Fn()>
        });
        rows.push(link_row(
            Some(icon(
                if checker {
                    "security-high-symbolic"
                } else {
                    "utilities-terminal-symbolic"
                },
                checker.then_some("checking"),
            )),
            &title,
            &note,
            act,
            false,
        ));
    };
    if let Some(entry) = data.entry {
        for session in &entry.spec.sessions {
            session_row(&session.session_id, false);
        }
        if let Some(checker) = &entry.checked_by {
            session_row(checker, true);
        }
    }
    if let Some(item) = data.item
        && let Some(session) = &item.session_id
    {
        session_row(session, false);
    }
    rows
}

#[cfg(test)]
mod tests {
    use herder_protocol::{LedgerStatus, LedgerWriteBack};

    use super::*;
    use crate::task_board::fixtures::{at, entry, item_ref, today};

    #[test]
    fn the_source_is_the_tracker_or_the_persons_message() {
        let spaces = crate::task_board::fixtures::entries().remove(0);
        assert_eq!(source_words(Some(&spaces), None), "Basecamp");
        let filters = entry("t", "Search filters", LedgerStatus::Open, 1);
        assert_eq!(source_words(Some(&filters), None), "From your message");
    }

    #[test]
    fn the_timeline_holds_what_the_record_says() {
        let mut done = entry("t", "Refund estimate", LedgerStatus::Done, 45);
        done.write_backs = vec![LedgerWriteBack {
            task: item_ref(Tracker::Basecamp, "1"),
            state: LedgerWriteBackState::Made { at: at(44) },
        }];
        let what: Vec<String> = timeline(&done, today())
            .into_iter()
            .map(|(_, what)| what)
            .collect();
        assert_eq!(
            what,
            [
                "Task made from your message",
                "Completed in Basecamp",
                "Last change · Done"
            ]
        );
    }
}
