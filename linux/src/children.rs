//! The child sessions an agent spawned, live, as the Mac's `ChildrenCard`: how many, where
//! they stand together, and a row per child with its title and state that opens it.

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
}
