//! A session's details beside its chat, as the Mac's `SessionInspector`: what happened, turn
//! by turn, the agents it started with their reports, and its statistics.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use adw::prelude::*;
use herder_protocol::{Item, ItemBody, SessionHead, SessionId};

use crate::failures::summary;
use crate::session::{Entry, Session, duration, first_line};
use crate::transcript::{hbox, vbox};

/// What happened, as a line on a turn's rail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Moment {
    /// A prompt, from the user or, `agent`, from another agent or herder.
    Prompt {
        text: String,
        agent: bool,
    },
    /// The tools a stretch of the turn called, by name and count.
    Tools(Vec<(String, usize)>),
    Completed(Option<i64>),
    Interrupted(Option<i64>),
    Failed(String),
    Spawned(String),
    Reported(String),
    Pr(u64),
    Resolved {
        approval: bool,
        text: String,
    },
    Switched(String),
}

/// A turn's moments, or those before the first turn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Group {
    /// The turn's number, from 1; `None` before the first.
    pub turn: Option<usize>,
    pub moments: Vec<Moment>,
}

/// The transcript's moments, grouped by turn, oldest first.
pub fn groups(entries: &[Entry]) -> Vec<Group> {
    let mut groups = vec![Group::default()];
    let mut tools: BTreeMap<String, usize> = BTreeMap::new();
    let flush = |groups: &mut Vec<Group>, tools: &mut BTreeMap<String, usize>| {
        if tools.is_empty() {
            return;
        }
        let mut counted: Vec<(String, usize)> = std::mem::take(tools).into_iter().collect();
        counted.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        if let Some(group) = groups.last_mut() {
            group.moments.push(Moment::Tools(counted));
        }
    };
    for entry in entries {
        let moment = match entry {
            Entry::Item(Item {
                body: ItemBody::UserMessage { text, .. },
                agent_message,
                follow_up,
                ..
            }) => {
                flush(&mut groups, &mut tools);
                let number = groups.iter().filter(|g| g.turn.is_some()).count() + 1;
                groups.push(Group {
                    turn: Some(number),
                    moments: Vec::new(),
                });
                Some(Moment::Prompt {
                    text: first_line(text).to_owned(),
                    agent: agent_message.is_some() || follow_up.is_some(),
                })
            }
            Entry::Item(Item {
                body: ItemBody::ToolCall { name, .. },
                ..
            }) => {
                *tools.entry(name.clone()).or_default() += 1;
                None
            }
            Entry::Item(_) | Entry::Notice { .. } | Entry::Artifact(_) => None,
            Entry::TurnEnded {
                took, interrupted, ..
            } => Some(if *interrupted {
                Moment::Interrupted(*took)
            } else {
                Moment::Completed(*took)
            }),
            Entry::TurnFailed { class, message } => Some(Moment::Failed(summary(*class, message))),
            Entry::Switch(text) => Some(Moment::Switched(text.clone())),
            Entry::Resolved { approval, text } => Some(Moment::Resolved {
                approval: *approval,
                text: text.clone(),
            }),
            Entry::Child { task, .. } => Some(Moment::Spawned(first_line(task).to_owned())),
            Entry::Report { summary, .. } => Some(Moment::Reported(
                crate::children::preview(summary).to_owned(),
            )),
            Entry::Pr(number) => Some(Moment::Pr(*number)),
        };
        if let Some(moment) = moment {
            if !matches!(moment, Moment::Prompt { .. }) {
                flush(&mut groups, &mut tools);
            }
            if let Some(group) = groups.last_mut() {
                group.moments.push(moment);
            }
        }
    }
    flush(&mut groups, &mut tools);
    groups.retain(|g| g.turn.is_some() || !g.moments.is_empty());
    groups
}

/// A session's numbers, from its transcript.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub turns: usize,
    pub completed: usize,
    pub interrupted: usize,
    pub failed: usize,
    pub prompts: usize,
    pub replies: usize,
    /// Seconds spent in turns that ended.
    pub working: i64,
    pub tools: Vec<(String, usize)>,
    pub switches: usize,
}

pub fn stats(entries: &[Entry]) -> Stats {
    let mut stats = Stats::default();
    let mut tools: BTreeMap<String, usize> = BTreeMap::new();
    for entry in entries {
        match entry {
            Entry::Item(item) => match &item.body {
                ItemBody::UserMessage { .. } => {
                    stats.turns += 1;
                    if item.agent_message.is_none() && item.follow_up.is_none() {
                        stats.prompts += 1;
                    }
                }
                ItemBody::AssistantMessage { .. } => stats.replies += 1,
                ItemBody::ToolCall { name, .. } => *tools.entry(name.clone()).or_default() += 1,
                _ => {}
            },
            Entry::TurnEnded {
                took, interrupted, ..
            } => {
                if *interrupted {
                    stats.interrupted += 1;
                } else {
                    stats.completed += 1;
                }
                stats.working += took.unwrap_or_default();
            }
            Entry::TurnFailed { .. } => stats.failed += 1,
            Entry::Switch(_) => stats.switches += 1,
            _ => {}
        }
    }
    let mut tools: Vec<(String, usize)> = tools.into_iter().collect();
    tools.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    stats.tools = tools;
    stats
}

/// The inspector, a pane beside the transcript. Cheap to clone.
// screen: inspector
#[derive(Clone)]
pub struct Inspector {
    frame: gtk::Box,
    stack: gtk::Stack,
    events: gtk::Box,
    agents: gtk::Box,
    stats: gtk::Box,
    /// The agent shown open on the Agents page.
    open: Rc<RefCell<Option<SessionId>>>,
}

impl Inspector {
    pub fn new() -> Self {
        let stack = gtk::Stack::new();
        let events = vbox(20);
        events.add_css_class("inspector-content");
        let agents = vbox(18);
        agents.add_css_class("inspector-content");
        let stats = vbox(18);
        stats.add_css_class("inspector-content");
        for (name, title, content) in [
            ("events", "Activity", &events),
            ("agents", "Agents", &agents),
            ("stats", "Details", &stats),
        ] {
            let scroller = gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .vexpand(true)
                .child(content)
                .build();
            stack.add_titled(&scroller, Some(name), title);
        }
        let switcher = gtk::StackSwitcher::builder()
            .stack(&stack)
            .halign(gtk::Align::Center)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        let frame = vbox(0);
        frame.add_css_class("inspector");
        frame.set_width_request(320);
        frame.append(&switcher);
        frame.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        frame.append(&stack);
        Self {
            frame,
            stack,
            events,
            agents,
            stats,
            open: Rc::default(),
        }
    }

    /// Shows the Agents page with `child`'s reports open.
    pub fn open_agent(&self, child: &SessionId) {
        self.open.replace(Some(child.clone()));
        self.stack.set_visible_child_name("agents");
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.frame
    }

    /// Shows `session`, which runs on `machine`, as it stands; its children as `heads` list
    /// them, each opening with `open_child`.
    pub fn show(
        &self,
        session: &Session,
        machine: &str,
        heads: &[SessionHead],
        open_child: &Rc<dyn Fn(SessionId)>,
    ) {
        clear(&self.agents);
        // Agents only for a session that started some.
        let spawned = session
            .entries
            .iter()
            .any(|entry| matches!(entry, Entry::Child { .. }));
        if let Some(page) = self.agents.parent().and_then(|viewport| viewport.parent()) {
            self.stack.page(&page).set_visible(spawned);
        }
        if spawned {
            self.agents.append(&crate::children::agents(
                &session.entries,
                heads,
                &self.open,
                open_child,
            ));
        } else if self.stack.visible_child_name().as_deref() == Some("agents") {
            self.stack.set_visible_child_name("events");
        }

        clear(&self.events);
        let groups = groups(&session.entries);
        let stats = stats(&session.entries);
        let count = gtk::Label::builder()
            .label(if stats.turns == 1 {
                "1 turn".to_owned()
            } else {
                format!("{} turns", stats.turns)
            })
            .xalign(0.0)
            .css_classes(["dim-label", "caption"])
            .build();
        self.events.append(&count);
        let running = session.running();
        let last = groups.len().saturating_sub(1);
        for (at, group) in groups.iter().enumerate().rev() {
            self.events
                .append(&group_card(group, running && at == last, session));
        }

        clear(&self.stats);
        // The four numbers on one card, as one group.
        let tiles = gtk::Grid::builder()
            .column_homogeneous(true)
            .css_classes(["card"])
            .build();
        let tools: usize = stats.tools.iter().map(|(_, count)| count).sum();
        for (at, (label, value)) in [
            ("Turns", stats.turns.to_string()),
            ("Working", duration(stats.working)),
            ("Prompts", stats.prompts.to_string()),
            ("Tools", tools.to_string()),
        ]
        .into_iter()
        .enumerate()
        {
            let tile = vbox(2);
            tile.add_css_class("stat-tile");
            tile.append(
                &gtk::Label::builder()
                    .label(&value)
                    .css_classes(["heading", "numeric"])
                    .build(),
            );
            tile.append(
                &gtk::Label::builder()
                    .label(label)
                    .css_classes(["dim-label", "caption"])
                    .build(),
            );
            tiles.attach(&tile, at as i32, 0, 1, 1);
        }
        self.stats.append(&tiles);
        self.stats.append(&section(
            "Turns",
            Some(&format!(
                "{} done · {} stopped · {} failed",
                stats.completed, stats.interrupted, stats.failed
            )),
        ));
        if !stats.tools.is_empty() {
            let shown = stats.tools.len().min(8);
            self.stats.append(&section(
                "Tools",
                (stats.tools.len() > shown)
                    .then(|| format!("top 8 of {}", stats.tools.len()))
                    .as_deref(),
            ));
            let most = stats.tools.first().map_or(1, |(_, count)| *count).max(1);
            for (name, count) in stats.tools.iter().take(shown) {
                let row = hbox(8);
                row.append(
                    &gtk::Label::builder()
                        .label(name)
                        .xalign(0.0)
                        .width_chars(10)
                        .max_width_chars(14)
                        .ellipsize(gtk::pango::EllipsizeMode::Middle)
                        .css_classes(["caption", "dim-label"])
                        .build(),
                );
                let bar = gtk::LevelBar::builder()
                    .min_value(0.0)
                    .max_value(most as f64)
                    .value(*count as f64)
                    .hexpand(true)
                    .valign(gtk::Align::Center)
                    .build();
                row.append(&bar);
                row.append(
                    &gtk::Label::builder()
                        .label(count.to_string())
                        .css_classes(["dim-label", "caption", "numeric"])
                        .build(),
                );
                self.stats.append(&row);
            }
        }
        // The session's facts as libadwaita draws them: a boxed list of rows, each value dim
        // at the trailing end.
        let facts = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        let or_dash = |text: &str| {
            if text.is_empty() {
                "—".to_owned()
            } else {
                text.to_owned()
            }
        };
        let pairs = [
            ("Machine", or_dash(machine)),
            ("Model", or_dash(&session.model)),
            (
                "Account",
                or_dash(session.account_id.as_ref().map_or("", |id| id.as_str())),
            ),
            (
                "Permissions",
                crate::integrations::mode_label(session.permission_mode).to_owned(),
            ),
            ("Branch", or_dash(&session.branch)),
            ("Worktree", or_dash(&session.worktree)),
        ];
        for (label, value) in pairs {
            let row = adw::ActionRow::builder().title(label).build();
            row.add_suffix(
                &gtk::Label::builder()
                    .label(&value)
                    .selectable(true)
                    .ellipsize(gtk::pango::EllipsizeMode::Middle)
                    .max_width_chars(24)
                    .tooltip_text(&value)
                    .css_classes(["dim-label"])
                    .build(),
            );
            facts.append(&row);
        }
        // What the session runs on leads, as on the Mac; the numbers follow.
        self.stats.prepend(&facts);
    }

    /// The events pane's texts, newest turn first.
    #[cfg(test)]
    pub fn event_texts(&self) -> Vec<String> {
        crate::transcript::texts(self.events.upcast_ref())
    }

    /// The stats pane's texts.
    #[cfg(test)]
    pub fn stat_texts(&self) -> Vec<String> {
        crate::transcript::texts(self.stats.upcast_ref())
    }

    /// The Agents page's texts.
    #[cfg(test)]
    pub fn agent_texts(&self) -> Vec<String> {
        crate::transcript::texts(self.agents.upcast_ref())
    }

    /// The page shown: `events`, `agents` or `stats`.
    #[cfg(test)]
    pub fn page(&self) -> Option<String> {
        self.stack.visible_child_name().map(|name| name.to_string())
    }

    /// Shows `name`: `events`, `agents` or `stats`.
    #[cfg(test)]
    pub fn pick(&self, name: &str) {
        self.stack.set_visible_child_name(name);
    }
}

fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

/// A section's heading, with what sums it up on the right.
fn section(title: &str, trailing: Option<&str>) -> gtk::Box {
    let row = hbox(8);
    row.append(
        &gtk::Label::builder()
            .label(title)
            .xalign(0.0)
            .hexpand(true)
            .css_classes(["heading"])
            .build(),
    );
    if let Some(trailing) = trailing {
        row.append(
            &gtk::Label::builder()
                .label(trailing)
                .css_classes(["dim-label", "caption"])
                .build(),
        );
    }
    row
}

/// A turn's moments under its heading on a rail, or the moments before the first turn.
fn group_card(group: &Group, running: bool, session: &Session) -> gtk::Box {
    let card = vbox(6);
    card.add_css_class("moment-group");
    if let Some(turn) = group.turn {
        card.add_css_class("turn");
        card.append(
            &gtk::Label::builder()
                .label(format!("Turn {turn}"))
                .xalign(0.0)
                .css_classes(["caption", "dim-label"])
                .build(),
        );
    }
    for moment in &group.moments {
        card.append(&moment_line(moment, session));
    }
    if running {
        card.append(&line(
            "content-loading-symbolic",
            "state-running",
            "Running",
            "state-running",
        ));
    }
    card
}

/// One moment: a small coloured icon on the rail, and what happened.
fn moment_line(moment: &Moment, session: &Session) -> gtk::Box {
    let took = |word: &str, took: &Option<i64>| match took {
        Some(seconds) => format!("{word} · {}", duration(*seconds)),
        None => word.to_owned(),
    };
    match moment {
        Moment::Prompt { text, agent } => line(
            if *agent {
                "system-users-symbolic"
            } else {
                "avatar-default-symbolic"
            },
            if *agent { "accent" } else { "state-running" },
            text,
            "",
        ),
        Moment::Tools(counts) => {
            let text = counts
                .iter()
                .map(|(name, count)| {
                    if *count > 1 {
                        format!("{name} ×{count}")
                    } else {
                        name.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            line("system-run-symbolic", "dim-label", &text, "dim-label")
        }
        Moment::Completed(seconds) => line(
            "object-select-symbolic",
            "state-done",
            &took("Completed", seconds),
            "state-done",
        ),
        Moment::Interrupted(seconds) => line(
            "media-playback-stop-symbolic",
            "state-waiting",
            &took("Interrupted", seconds),
            "dim-label",
        ),
        Moment::Failed(why) => line(
            "dialog-error-symbolic",
            "state-error",
            &format!("Failed · {why}"),
            "state-error",
        ),
        Moment::Spawned(task) => line(
            "system-users-symbolic",
            "accent",
            &format!("Started {task}"),
            "",
        ),
        Moment::Reported(summary) => line(
            "mail-reply-sender-symbolic",
            "dim-label",
            &format!("Reported: {summary}"),
            "",
        ),
        Moment::Pr(number) => {
            let title = session
                .prs
                .iter()
                .find(|pr| pr.number == *number)
                .map(|pr| format!(" · {}", pr.title))
                .unwrap_or_default();
            line(
                "emblem-symbolic-link-symbolic",
                "dim-label",
                &format!("#{number} linked{title}"),
                "",
            )
        }
        Moment::Resolved { approval, text } => line(
            if *approval {
                "security-high-symbolic"
            } else {
                "dialog-question-symbolic"
            },
            "accent",
            text,
            "dim-label",
        ),
        Moment::Switched(text) => line(
            "preferences-system-symbolic",
            "dim-label",
            text,
            "dim-label",
        ),
    }
}

fn line(icon: &str, tint: &str, text: &str, text_class: &str) -> gtk::Box {
    let row = hbox(8);
    row.add_css_class("moment");
    let image = gtk::Image::from_icon_name(icon);
    image.set_valign(gtk::Align::Start);
    image.add_css_class(tint);
    row.append(&image);
    let label = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .lines(3)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .hexpand(true)
        .build();
    if !text_class.is_empty() {
        label.add_css_class(text_class);
    }
    row.append(&label);
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(body: serde_json::Value) -> Entry {
        Entry::Item(
            serde_json::from_value(serde_json::json!({ "id": "i", "turn_id": "t", "body": body }))
                .expect("an item"),
        )
    }

    #[test]
    fn moments_group_by_turn_with_the_tools_counted() {
        let tool = |name: &str| {
            item(serde_json::json!({ "type": "tool_call", "name": name, "input": {} }))
        };
        let entries = [
            Entry::Pr(3),
            item(
                serde_json::json!({ "type": "user_message", "text": "Add a health endpoint\nand test it" }),
            ),
            tool("Read"),
            tool("Edit"),
            tool("Read"),
            Entry::TurnEnded {
                took: Some(92),
                interrupted: false,
                account: String::new(),
                model: String::new(),
            },
            item(serde_json::json!({ "type": "user_message", "text": "Now the docs" })),
            Entry::TurnFailed {
                class: herder_protocol::ErrorClass::Auth,
                message: "401".to_owned(),
            },
        ];
        assert_eq!(
            groups(&entries),
            [
                Group {
                    turn: None,
                    moments: vec![Moment::Pr(3)]
                },
                Group {
                    turn: Some(1),
                    moments: vec![
                        Moment::Prompt {
                            text: "Add a health endpoint".to_owned(),
                            agent: false
                        },
                        Moment::Tools(vec![("Read".to_owned(), 2), ("Edit".to_owned(), 1)]),
                        Moment::Completed(Some(92)),
                    ]
                },
                Group {
                    turn: Some(2),
                    moments: vec![
                        Moment::Prompt {
                            text: "Now the docs".to_owned(),
                            agent: false
                        },
                        Moment::Failed("the account needs signing in again".to_owned()),
                    ]
                },
            ]
        );
        let stats = stats(&entries);
        assert_eq!(
            (stats.turns, stats.completed, stats.failed, stats.working),
            (2, 1, 1, 92)
        );
        assert_eq!(stats.tools[0], ("Read".to_owned(), 2));
    }
}
