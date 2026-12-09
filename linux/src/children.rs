//! The child sessions an agent spawned, live, as the Mac's `ChildrenCard`: how many, where
//! they stand together, and a row per child with its title and state that opens it. Their
//! reports: a quiet line per run in the transcript, and in full on the inspector's Agents page.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use herder_protocol::{SessionHead, SessionId, SessionStatus};

use crate::session::Entry;
use crate::transcript::{hbox, vbox};

/// Where a child stands, as the card says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Running,
    Waiting,
    NeedsYou,
    Idle,
    Done,
    Failed,
    Archived,
    Moved,
}

impl Progress {
    /// A child's progress from its status; one that went idle has done its task, as a child
    /// starts on it.
    pub fn of(head: Option<&SessionHead>) -> Self {
        match head.map(|head| head.status) {
            Some(SessionStatus::Running) => Self::Running,
            Some(SessionStatus::WaitingForCapacity) => Self::Waiting,
            Some(SessionStatus::NeedsYou | SessionStatus::NeedsLogin) => Self::NeedsYou,
            Some(SessionStatus::Error) => Self::Failed,
            Some(SessionStatus::Archived) => Self::Archived,
            Some(SessionStatus::Moved) => Self::Moved,
            Some(SessionStatus::Idle) => Self::Done,
            Some(SessionStatus::Unknown) | None => Self::Idle,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Running => "Running",
            Self::Waiting => "Waiting for a free slot",
            Self::NeedsYou => "Needs you",
            Self::Idle => "Idle",
            Self::Done => "Done",
            Self::Failed => "Failed",
            Self::Archived => "Archived",
            Self::Moved => "Moved",
        }
    }

    /// The style class of its colour.
    pub fn class(self) -> &'static str {
        match self {
            Self::Running => "state-running",
            Self::NeedsYou => "state-attention",
            Self::Done => "state-done",
            Self::Failed => "state-error",
            Self::Waiting | Self::Idle | Self::Archived | Self::Moved => "state-waiting",
        }
    }
}

/// The children's states together, the most pressing first: "1 needs you · 2 running".
pub fn summary(progress: &[Progress]) -> String {
    use Progress::*;
    [
        NeedsYou, Running, Waiting, Failed, Done, Idle, Archived, Moved,
    ]
    .into_iter()
    .filter_map(|state| {
        let count = progress.iter().filter(|p| **p == state).count();
        (count > 0).then(|| {
            let word = if state == Waiting {
                "waiting".to_owned()
            } else {
                state.label().to_lowercase()
            };
            format!("{count} {word}")
        })
    })
    .collect::<Vec<_>>()
    .join(" · ")
}

/// The children spawned in a row with the one at `at`, when it is the first of them; `None`
/// for any other entry, which the first one's card draws.
pub fn run(entries: &[Entry], at: usize) -> Option<Vec<(SessionId, String)>> {
    let is_child = |entry: &Entry| matches!(entry, Entry::Child { .. });
    if !entries.get(at).is_some_and(is_child) || (at > 0 && is_child(&entries[at - 1])) {
        return None;
    }
    Some(
        entries[at..]
            .iter()
            .map_while(|entry| match entry {
                Entry::Child { session_id, task } => Some((session_id.clone(), task.clone())),
                _ => None,
            })
            .collect(),
    )
}

/// What a run's card is drawn from beyond its entries: each child's status and title.
pub fn signature(entries: &[Entry], at: usize, heads: &[SessionHead]) -> String {
    run(entries, at)
        .unwrap_or_default()
        .iter()
        .map(|(id, _)| {
            let head = heads.iter().find(|head| head.session_id == *id);
            format!(
                "{:?} {:?}",
                head.map(|h| h.status),
                head.and_then(|h| h.title.as_ref())
            )
        })
        .collect()
}

/// The card of `children`, as `heads` list them; a row opens its child with `open`.
// screen: children-card
pub fn card(
    children: &[(SessionId, String)],
    heads: &[SessionHead],
    open: &Rc<dyn Fn(SessionId)>,
) -> gtk::Box {
    let head = |id: &SessionId| heads.iter().find(|head| head.session_id == *id);
    let progress: Vec<Progress> = children
        .iter()
        .map(|(id, _)| Progress::of(head(id)))
        .collect();
    let frame = vbox(0);
    frame.add_css_class("children-card");
    let top = hbox(10);
    top.add_css_class("children-heading");
    let dots = hbox(0);
    dots.add_css_class("children-dots");
    for state in progress.iter().take(3) {
        dots.append(&dot(*state));
    }
    top.append(&dots);
    let texts = vbox(1);
    texts.append(
        &gtk::Label::builder()
            .label(if children.len() == 1 {
                "Started 1 agent".to_owned()
            } else {
                format!("Started {} agents", children.len())
            })
            .xalign(0.0)
            .css_classes(["heading"])
            .build(),
    );
    let together = gtk::Label::builder()
        .label(summary(&progress))
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["caption"])
        .build();
    let tint = [Progress::Running, Progress::NeedsYou, Progress::Failed]
        .into_iter()
        .find(|state| progress.contains(state));
    together.add_css_class(tint.map_or("dim-label", Progress::class));
    texts.append(&together);
    top.append(&texts);
    frame.append(&top);

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["children-list"])
        .build();
    for ((id, task), state) in children.iter().zip(&progress) {
        let head = head(id);
        let title = head
            .and_then(|head| head.title.clone())
            .unwrap_or_else(|| task.clone());
        let row = hbox(10);
        row.add_css_class("child-row");
        row.set_tooltip_text(Some(task));
        row.append(&dot(*state));
        let texts = vbox(2);
        texts.set_hexpand(true);
        texts.append(
            &gtk::Label::builder()
                .label(&title)
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["heading"])
                .build(),
        );
        let line = hbox(5);
        line.add_css_class("caption");
        let label = gtk::Label::new(Some(state.label()));
        label.add_css_class(state.class());
        line.append(&label);
        // What it was asked, when its title says something else.
        if title != *task {
            line.append(
                &gtk::Label::builder()
                    .label("·")
                    .css_classes(["dim-label"])
                    .build(),
            );
            line.append(
                &gtk::Label::builder()
                    .label(crate::session::first_line(task))
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .css_classes(["dim-label"])
                    .build(),
            );
        }
        texts.append(&line);
        row.append(&texts);
        let chevron = gtk::Image::from_icon_name("go-next-symbolic");
        chevron.add_css_class("dim-label");
        row.append(&chevron);
        let item = gtk::ListBoxRow::builder()
            .child(&row)
            .activatable(true)
            .tooltip_text(format!("Open child session: {title}"))
            .build();
        list.append(&item);
    }
    let ids: Vec<SessionId> = children.iter().map(|(id, _)| id.clone()).collect();
    let open = Rc::clone(open);
    list.connect_row_activated(move |_, row| {
        if let Some(id) = usize::try_from(row.index()).ok().and_then(|at| ids.get(at)) {
            open(id.clone());
        }
    });
    frame.append(&list);
    frame
}

/// What stands for a report in a line: its first line past any headings, which name a section
/// rather than say anything; a heading's own text when there is nothing else.
pub fn preview(summary: &str) -> &str {
    fn heading(line: &str) -> Option<&str> {
        let marks = line.chars().take_while(|c| *c == '#').count();
        ((1..=6).contains(&marks) && line[marks..].starts_with(' ')).then(|| line[marks..].trim())
    }
    let mut lines = summary
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let first = lines.clone().next();
    lines
        .find(|line| heading(line).is_none())
        .or_else(|| first.map(|line| heading(line).unwrap_or(line)))
        .unwrap_or("")
}

/// Whether the report at `at` stays in the transcript as it is: its child's latest, from a
/// child that failed, so it stands there until the owner sees to it. Any other report is
/// plain, and moves to the inspector's agents behind one line per run.
pub fn stands(entries: &[Entry], at: usize, heads: &[SessionHead]) -> bool {
    let Some(Entry::Report { session_id, .. }) = entries.get(at) else {
        return false;
    };
    let later = entries[at + 1..].iter().any(
        |entry| matches!(entry, Entry::Report { session_id: other, .. } if other == session_id),
    );
    !later
        && Progress::of(heads.iter().find(|head| head.session_id == *session_id))
            == Progress::Failed
}

/// The children of the plain reports in a row with the one at `at`, when it is the first of
/// them; `None` for any other entry, which the first one's line draws.
pub fn reports_run(entries: &[Entry], at: usize, heads: &[SessionHead]) -> Option<Vec<SessionId>> {
    let plain = |at: usize| {
        matches!(entries.get(at), Some(Entry::Report { .. })) && !stands(entries, at, heads)
    };
    if !plain(at) || (at > 0 && plain(at - 1)) {
        return None;
    }
    Some(
        (at..entries.len())
            .take_while(|at| plain(*at))
            .filter_map(|at| match &entries[at] {
                Entry::Report { session_id, .. } => Some(session_id.clone()),
                _ => None,
            })
            .collect(),
    )
}

/// What a report's drawing depends on beyond the entry: whether it stands, and the run its
/// line counts.
pub fn report_signature(entries: &[Entry], at: usize, heads: &[SessionHead]) -> String {
    format!(
        "{} {:?}",
        stands(entries, at, heads),
        reports_run(entries, at, heads)
    )
}

/// A run of plain reports as one quiet line, "3 agents reported ›": the transcript stays the
/// owner's conversation with the lead. A click opens the inspector on the agents, the last one
/// to report open, as the Mac's `AgentsReported`.
// screen: agents-reported
pub fn reported(
    children: &[SessionId],
    heads: &[SessionHead],
    show: &Rc<dyn Fn(SessionId)>,
) -> gtk::Button {
    let mut distinct: Vec<&SessionId> = Vec::new();
    for child in children {
        if !distinct.contains(&child) {
            distinct.push(child);
        }
    }
    let title = if distinct.len() == 1 {
        "1 agent reported".to_owned()
    } else {
        format!("{} agents reported", distinct.len())
    };
    let names: Vec<String> = distinct
        .iter()
        .map(|id| {
            heads
                .iter()
                .find(|head| head.session_id == **id)
                .and_then(|head| head.title.clone())
                .unwrap_or_else(|| {
                    format!(
                        "Session …{}",
                        &id.as_str()[id.as_str().len().saturating_sub(6)..]
                    )
                })
        })
        .collect();
    let line = hbox(4);
    line.append(&gtk::Label::new(Some(&title)));
    let chevron = gtk::Image::from_icon_name("go-next-symbolic");
    chevron.set_pixel_size(12);
    line.append(&chevron);
    let button = gtk::Button::builder()
        .child(&line)
        .halign(gtk::Align::Start)
        .tooltip_text(format!("Read the reports of {}", names.join(", ")))
        .css_classes(["flat", "agents-reported", "dim-label", "caption"])
        .build();
    let last = children.last().cloned();
    let show = Rc::clone(show);
    button.connect_clicked(move |_| {
        if let Some(child) = last.clone() {
            show(child);
        }
    });
    button
}

/// The session's agents in its inspector, an expander row each, as the Mac's `AgentReports`:
/// its name and where it stands, opening on its latest report, with the earlier ones a row
/// each under it and a row that opens the child. `open` keeps the agent shown open.
// screen: agent-reports
pub fn agents(
    entries: &[Entry],
    heads: &[SessionHead],
    open: &Rc<RefCell<Option<SessionId>>>,
    open_child: &Rc<dyn Fn(SessionId)>,
) -> adw::PreferencesGroup {
    let children: Vec<(&SessionId, &String)> = entries
        .iter()
        .filter_map(|entry| match entry {
            Entry::Child { session_id, task } => Some((session_id, task)),
            _ => None,
        })
        .collect();
    let group = crate::design::group("Agents", None);
    for (id, task) in children {
        let head = heads.iter().find(|head| head.session_id == *id);
        let state = Progress::of(head);
        let reports: Vec<&String> = entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Report {
                    session_id,
                    summary,
                } if session_id == id => Some(summary),
                _ => None,
            })
            .collect();
        let row = adw::ExpanderRow::builder()
            .title(
                head.and_then(|head| head.title.clone())
                    .unwrap_or_else(|| task.clone()),
            )
            .subtitle(state.label())
            .use_markup(false)
            .title_lines(0)
            .build();
        row.add_prefix(&dot(state));
        match reports.split_last() {
            Some((latest, earlier)) => {
                row.add_row(&report_row(latest));
                for summary in earlier.iter().rev() {
                    let earlier = adw::ExpanderRow::builder()
                        .title("Earlier report")
                        .subtitle(preview(summary))
                        .use_markup(false)
                        .build();
                    earlier.add_row(&report_row(summary));
                    row.add_row(&earlier);
                }
            }
            None => row.add_row(
                &adw::ActionRow::builder()
                    .title("No report yet")
                    .css_classes(["dim-label"])
                    .build(),
            ),
        }
        let session = adw::ActionRow::builder()
            .title("Open session")
            .activatable(true)
            .build();
        session.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        let (child, opener) = (id.clone(), Rc::clone(open_child));
        session.connect_activated(move |_| opener(child.clone()));
        row.add_row(&session);
        row.set_expanded(open.borrow().as_ref() == Some(id));
        let (child, open) = (id.clone(), Rc::clone(open));
        row.connect_expanded_notify(move |row| {
            if row.is_expanded() {
                open.replace(Some(child.clone()));
            } else if open.borrow().as_ref() == Some(&child) {
                open.replace(None);
            }
        });
        group.add(&row);
    }
    group
}

/// A report in full, as the transcript draws the agent's Markdown.
fn report_row(summary: &str) -> gtk::ListBoxRow {
    let text = crate::transcript::assistant(summary, false);
    text.set_margin_top(10);
    text.set_margin_bottom(10);
    text.set_margin_start(12);
    text.set_margin_end(12);
    gtk::ListBoxRow::builder()
        .child(&text)
        .activatable(false)
        .build()
}

/// A child's state as a coloured dot.
fn dot(state: Progress) -> gtk::Label {
    gtk::Label::builder()
        .label("●")
        .css_classes(["child-dot", state.class()])
        .tooltip_text(state.label())
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn children_spawned_in_a_row_are_one_card_said_most_pressing_first() {
        let child = |id: &str| Entry::Child {
            session_id: SessionId::new(id),
            task: format!("task {id}"),
        };
        let entries = [
            child("a"),
            child("b"),
            Entry::Report {
                session_id: SessionId::new("a"),
                summary: "done".to_owned(),
            },
            child("c"),
        ];
        let ids = |run: Option<Vec<(SessionId, String)>>| {
            run.map(|run| {
                run.into_iter()
                    .map(|(id, _)| id.as_str().to_owned())
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(
            ids(run(&entries, 0)),
            Some(vec!["a".to_owned(), "b".to_owned()])
        );
        assert_eq!(ids(run(&entries, 1)), None);
        assert_eq!(ids(run(&entries, 3)), Some(vec!["c".to_owned()]));
        assert_eq!(
            summary(&[
                Progress::Done,
                Progress::Running,
                Progress::NeedsYou,
                Progress::Running
            ]),
            "1 needs you · 2 running · 1 done"
        );
    }

    #[test]
    fn a_reports_preview_is_its_first_line_past_the_headings() {
        assert_eq!(preview("## Docs\n\nFixed the typos."), "Fixed the typos.");
        assert_eq!(preview("# Done"), "Done");
        assert_eq!(
            preview("\n#13 is still a draft.\nMore."),
            "#13 is still a draft."
        );
        assert_eq!(preview("Tests pass."), "Tests pass.");
    }
}
