//! The messages waiting in a session's queue on its machine, stacked above the composer in the
//! order they will run, as the Mac's `QueueTray`. Each can be sent now, ahead of the rest,
//! removed, or moved; a user's messages can be merged into one. Edits from other clients
//! arrive with the session list.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use herder_client_core::Machine;
use herder_protocol::{CommandBody, PromptId, QueuedPrompt};

use crate::design::{self, Kind};
use crate::lists::SessionKey;
use crate::session_view::Sender;
use crate::transcript::{hbox, vbox};

/// The `move_queued` that moves `ids[source]` to `destination`, an index in `ids` before the
/// move: the prompt and the one it is to run before, none to run last; `None` when it stays.
pub fn moved(
    source: usize,
    destination: usize,
    ids: &[PromptId],
) -> Option<(PromptId, Option<PromptId>)> {
    if source >= ids.len()
        || destination > ids.len()
        || destination == source
        || destination == source + 1
    {
        return None;
    }
    Some((ids[source].clone(), ids.get(destination).cloned()))
}

/// The messages "Merge into one" merges, in the order shown: those the user who sent the first
/// of them sent, not another agent's, which keep who sent them; none unless two are.
pub fn mergeable(queue: &[QueuedPrompt]) -> Vec<PromptId> {
    let Some(first) = queue.iter().find(|p| p.agent_message.is_none()) else {
        return Vec::new();
    };
    let ids: Vec<PromptId> = queue
        .iter()
        .filter(|p| p.agent_message.is_none() && p.by == first.by)
        .map(|p| p.prompt_id.clone())
        .collect();
    if ids.len() >= 2 { ids } else { Vec::new() }
}

/// What the tray shows, as of the last update.
#[derive(Default)]
struct State {
    key: Option<SessionKey>,
    /// The whole queue, and what of it shows.
    waiting: Vec<QueuedPrompt>,
    queue: Vec<QueuedPrompt>,
    /// Whether what other agents sent is left out, as a personal agent's chat does.
    leaves_notes: bool,
    /// Who sent another agent's message, by its session's title.
    senders: Vec<(herder_protocol::SessionId, String)>,
    running: bool,
    sender: Option<Sender>,
    /// What the last command was refused with.
    refused: Option<Rc<dyn Fn(String)>>,
}

impl State {
    fn fill(&mut self) {
        let shows = |prompt: &&QueuedPrompt| !self.leaves_notes || prompt.agent_message.is_none();
        self.queue = self.waiting.iter().filter(shows).cloned().collect();
    }
}

/// The tray. Cheap to clone.
// screen: queue-tray
#[derive(Clone)]
pub struct QueueTray {
    frame: gtk::Box,
    heading: gtk::Label,
    /// How many messages wait, after the heading.
    count: gtk::Label,
    merge: gtk::Button,
    list: gtk::ListBox,
    scroller: gtk::ScrolledWindow,
    actions: gio::SimpleActionGroup,
    state: Rc<RefCell<State>>,
}

/// How tall a row is; four show at once, more scroll.
const ROW: i32 = 38;

impl QueueTray {
    pub fn new() -> Self {
        // The design system's section header: a title and the count of what it holds.
        let heading = gtk::Label::builder()
            .xalign(0.0)
            .css_classes(["heading"])
            .build();
        let count = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .css_classes(["dim-label", "numeric"])
            .build();
        let merge = design::button("Merge into one", Kind::Ghost);
        merge.set_tooltip_text(Some(
            "Merge your queued messages into one, so they run as one turn",
        ));
        merge.set_valign(gtk::Align::Center);
        let top = hbox(6);
        top.add_css_class("queue-heading");
        top.append(&heading);
        top.append(&count);
        top.append(&merge);
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["queue-list"])
            .build();
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&list)
            .build();
        let frame = vbox(0);
        frame.add_css_class("card");
        frame.add_css_class("queue-tray");
        frame.set_overflow(gtk::Overflow::Hidden);
        frame.append(&top);
        frame.append(&scroller);
        frame.set_visible(false);
        let actions = gio::SimpleActionGroup::new();
        frame.insert_action_group("queue", Some(&actions));
        let this = Self {
            frame,
            heading,
            count,
            merge,
            list,
            scroller,
            actions,
            state: Rc::default(),
        };
        this.wire();
        this
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.frame
    }

    pub fn set_sender(&self, sender: Sender) {
        self.state.borrow_mut().sender = Some(sender);
    }

    /// What says a refusal: the session view's toast.
    pub fn set_refused(&self, refused: Rc<dyn Fn(String)>) {
        self.state.borrow_mut().refused = Some(refused);
    }

    /// Shows `key`'s queue as `machine` lists it; `running` when a turn runs, which the queue
    /// waits for.
    pub fn show(&self, key: &SessionKey, machine: &Machine, running: bool) {
        let queue = machine
            .sessions
            .iter()
            .find(|head| head.session_id == key.session_id)
            .map(|head| head.queue.clone())
            .unwrap_or_default();
        let senders = queue
            .iter()
            .filter_map(|p| p.agent_message.as_ref())
            .map(|message| {
                let id = message.sender_session_id.clone();
                let title = machine
                    .sessions
                    .iter()
                    .find(|head| head.session_id == id)
                    .and_then(|head| head.title.clone().or_else(|| head.task.clone()))
                    .unwrap_or_else(|| {
                        let id = id.as_str();
                        format!("Session …{}", &id[id.len().saturating_sub(6)..])
                    });
                (id, title)
            })
            .collect();
        {
            let mut state = self.state.borrow_mut();
            if state.key.as_ref() == Some(key) && state.waiting == queue && state.running == running
            {
                return;
            }
            state.key = Some(key.clone());
            state.waiting = queue;
            state.fill();
            state.senders = senders;
            state.running = running;
        }
        self.redraw();
    }

    /// Leaves out what other agents sent, or not, as a personal agent's chat does.
    pub fn leave_notes(&self, leave: bool) {
        {
            let mut state = self.state.borrow_mut();
            if state.leaves_notes == leave {
                return;
            }
            state.leaves_notes = leave;
            state.fill();
        }
        self.redraw();
    }

    /// The prompts queued now, which the transcript leaves to the tray.
    pub fn texts(&self) -> Vec<String> {
        self.state
            .borrow()
            .queue
            .iter()
            .map(|p| p.text.clone())
            .collect()
    }

    fn wire(&self) {
        let tray = self.clone();
        self.merge.connect_clicked(move |_| {
            let ids = mergeable(&tray.state.borrow().queue);
            tray.merge(ids);
        });
        let prompt_action = |name: &str, act: fn(&QueueTray, usize)| {
            let action = gio::SimpleAction::new(name, Some(glib::VariantTy::UINT32));
            let tray = self.clone();
            action.connect_activate(move |_, value| {
                if let Some(at) = value.and_then(|v| v.get::<u32>()) {
                    act(&tray, at as usize);
                }
            });
            self.actions.add_action(&action);
        };
        prompt_action("send-now", |tray, at| {
            if let Some(id) = tray.id(at) {
                tray.command(|session_id| CommandBody::SendQueuedNow {
                    session_id,
                    prompt_id: id,
                });
            }
        });
        prompt_action("remove", |tray, at| {
            if let Some(id) = tray.id(at) {
                tray.command(|session_id| CommandBody::RemoveQueued {
                    session_id,
                    prompt_id: id,
                });
            }
        });
        prompt_action("up", |tray, at| {
            if let Some(to) = at.checked_sub(1) {
                tray.move_to(at, to);
            }
        });
        prompt_action("down", |tray, at| tray.move_to(at, at + 2));
        prompt_action("merge", |tray, _| {
            let ids = mergeable(&tray.state.borrow().queue);
            tray.merge(ids);
        });
    }

    fn id(&self, at: usize) -> Option<PromptId> {
        self.state
            .borrow()
            .queue
            .get(at)
            .map(|p| p.prompt_id.clone())
    }

    fn merge(&self, prompt_ids: Vec<PromptId>) {
        if prompt_ids.is_empty() {
            return;
        }
        self.command(|session_id| CommandBody::MergeQueued {
            session_id,
            prompt_ids,
        });
    }

    /// Moves the message at `source` to `destination`, an index in the order before the move:
    /// at once here, then on the machine.
    fn move_to(&self, source: usize, destination: usize) {
        let ids: Vec<PromptId> = self
            .state
            .borrow()
            .queue
            .iter()
            .map(|p| p.prompt_id.clone())
            .collect();
        let Some((prompt_id, before)) = moved(source, destination, &ids) else {
            return;
        };
        {
            let mut state = self.state.borrow_mut();
            let prompt = state.queue.remove(source);
            let to = if destination > source {
                destination - 1
            } else {
                destination
            };
            state.queue.insert(to, prompt);
        }
        self.redraw();
        self.command(|session_id| CommandBody::MoveQueued {
            session_id,
            prompt_id,
            before,
        });
    }

    /// Sends what `body` makes of the session's id; a refusal is said.
    fn command(&self, body: impl FnOnce(herder_protocol::SessionId) -> CommandBody) {
        let (key, sender, refused) = {
            let state = self.state.borrow();
            (
                state.key.clone(),
                state.sender.clone(),
                state.refused.clone(),
            )
        };
        let (Some(key), Some(sender)) = (key, sender) else {
            return;
        };
        let command = body(key.session_id.clone());
        glib::spawn_future_local(async move {
            if let Err(message) = sender(key.host_id, command).await
                && let Some(refused) = refused
            {
                refused(message);
            }
        });
    }

    fn redraw(&self) {
        let state = self.state.borrow();
        self.frame.set_visible(!state.queue.is_empty());
        self.heading.set_label(if state.running {
            "Runs after this turn"
        } else {
            "Queued"
        });
        self.count.set_label(&state.queue.len().to_string());
        let merging = mergeable(&state.queue);
        self.merge.set_visible(!merging.is_empty());
        self.list.remove_all();
        let last = state.queue.len().saturating_sub(1);
        for (at, prompt) in state.queue.iter().enumerate() {
            let sender = prompt.agent_message.as_ref().and_then(|message| {
                state
                    .senders
                    .iter()
                    .find(|(id, _)| *id == message.sender_session_id)
                    .map(|(_, title)| title.clone())
            });
            let row = self.row(at, prompt, sender.as_deref());
            let menu = gio::Menu::new();
            let item = |label: &str, action: &str| {
                gio::MenuItem::new(
                    Some(label),
                    Some(&gio::Action::print_detailed_name(
                        &format!("queue.{action}"),
                        Some(&(at as u32).to_variant()),
                    )),
                )
            };
            let first = gio::Menu::new();
            first.append_item(&item("Send now", "send-now"));
            if at > 0 {
                first.append_item(&item("Move up", "up"));
            }
            if at < last {
                first.append_item(&item("Move down", "down"));
            }
            if merging.contains(&prompt.prompt_id) {
                first.append_item(&item("Merge into one message", "merge"));
            }
            menu.append_section(None, &first);
            let second = gio::Menu::new();
            second.append_item(&item("Remove", "remove"));
            menu.append_section(None, &second);
            let popover = gtk::PopoverMenu::from_model(Some(&menu));
            popover.set_parent(&row);
            popover.set_has_arrow(false);
            let click = gtk::GestureClick::builder()
                .button(gdk::BUTTON_SECONDARY)
                .build();
            click.connect_pressed(move |_, _, x, y| {
                popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                popover.popup();
            });
            row.add_controller(click);
            self.list.append(&row);
        }
        let shown = i32::try_from(state.queue.len().min(4)).unwrap_or(4);
        self.scroller.set_min_content_height(ROW * shown);
        self.scroller.set_max_content_height(ROW * shown);
        self.scroller
            .set_vscrollbar_policy(if state.queue.len() > 4 {
                gtk::PolicyType::Automatic
            } else {
                gtk::PolicyType::Never
            });
    }

    /// One queued message: its sender when another agent sent it, its text, images and files,
    /// and, on hover, Send Now and Remove.
    fn row(&self, at: usize, prompt: &QueuedPrompt, sender: Option<&str>) -> gtk::Box {
        let row = hbox(10);
        row.add_css_class("queued-row");
        row.set_height_request(ROW);
        let texts = vbox(1);
        texts.set_valign(gtk::Align::Center);
        texts.set_hexpand(true);
        if let Some(sender) = sender {
            let from = icon_label("system-users-symbolic", sender);
            from.add_css_class("dim-label");
            from.add_css_class("caption");
            from.set_tooltip_text(Some("Sent by another agent"));
            texts.append(&from);
        }
        texts.append(
            &gtk::Label::builder()
                .label(crate::session::first_line(&prompt.text))
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build(),
        );
        row.append(&texts);
        for (count, icon) in [
            (prompt.images, "image-x-generic-symbolic"),
            (prompt.files, "mail-attachment-symbolic"),
        ] {
            if count > 0 {
                let label = icon_label(icon, &count.to_string());
                label.add_css_class("dim-label");
                label.add_css_class("caption");
                row.append(&label);
            }
        }
        let send = design::button("Send now", Kind::Secondary);
        send.set_tooltip_text(Some("Stop the running turn and run this message next"));
        send.set_valign(gtk::Align::Center);
        send.set_action_name(Some("queue.send-now"));
        send.set_action_target_value(Some(&(at as u32).to_variant()));
        let remove = design::icon_button("window-close-symbolic", "Remove from queue");
        remove.set_valign(gtk::Align::Center);
        remove.set_action_name(Some("queue.remove"));
        remove.set_action_target_value(Some(&(at as u32).to_variant()));
        let buttons = hbox(6);
        buttons.append(&send);
        buttons.append(&remove);
        buttons.set_opacity(0.0);
        row.append(&buttons);
        let hover = gtk::EventControllerMotion::new();
        let shown = buttons.clone();
        hover.connect_enter(move |_, _, _| shown.set_opacity(1.0));
        let hidden = buttons.clone();
        hover.connect_leave(move |_| hidden.set_opacity(0.0));
        row.add_controller(hover);
        row
    }

    /// Shows every row's Send Now and Remove, as hovering each does.
    #[cfg(test)]
    pub fn hover_all(&self) {
        let mut row = self.list.first_child();
        while let Some(item) = row {
            if let Some(buttons) = item.first_child().and_then(|r| r.last_child()) {
                buttons.set_opacity(1.0);
            }
            row = item.next_sibling();
        }
    }

    /// The tray's heading, then each row's texts, when it shows.
    #[cfg(test)]
    pub fn shown(&self) -> Option<Vec<String>> {
        self.frame
            .get_visible()
            .then(|| crate::transcript::texts(self.frame.upcast_ref()))
    }

    /// Activates `action` on the row at `at`: `send-now`, `remove`, `up`, `down` or `merge`.
    #[cfg(test)]
    pub fn act(&self, action: &str, at: u32) {
        self.actions.activate_action(action, Some(&at.to_variant()));
    }

    /// Clicks "Merge into one".
    #[cfg(test)]
    pub fn click_merge(&self) {
        self.merge.emit_clicked();
    }
}

/// An icon and a label, side by side.
fn icon_label(icon: &str, text: &str) -> gtk::Box {
    let row = hbox(5);
    row.append(&gtk::Image::from_icon_name(icon));
    row.append(
        &gtk::Label::builder()
            .label(text)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build(),
    );
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prompt(id: &str, by: Option<&str>, agent: bool) -> QueuedPrompt {
        serde_json::from_value(serde_json::json!({
            "prompt_id": id,
            "text": id,
            "images": 0,
            "files": 0,
            "by": by,
            "agent_message": agent.then(|| serde_json::json!({
                "sender_session_id": "s-other", "message_id": "m", "hop_count": 1,
                "permission_ceiling": "ask",
            })),
        }))
        .expect("a queued prompt")
    }

    #[test]
    fn only_the_first_senders_own_messages_merge_and_only_two_or_more() {
        let ids = |list: Vec<PromptId>| {
            list.into_iter()
                .map(|id| id.as_str().to_owned())
                .collect::<Vec<_>>()
        };
        let queue = [
            prompt("a", Some("u1"), false),
            prompt("b", Some("u1"), true),
            prompt("c", Some("u2"), false),
            prompt("d", Some("u1"), false),
        ];
        assert_eq!(ids(mergeable(&queue)), ["a", "d"]);
        assert!(mergeable(&queue[..2]).is_empty());
    }

    #[test]
    fn a_move_names_the_prompt_it_runs_before_or_none_for_last() {
        let ids: Vec<PromptId> = ["a", "b", "c"].map(PromptId::new).to_vec();
        assert_eq!(
            moved(2, 0, &ids),
            Some((PromptId::new("c"), Some(PromptId::new("a"))))
        );
        assert_eq!(moved(0, 3, &ids), Some((PromptId::new("a"), None)));
        assert_eq!(moved(1, 1, &ids), None);
        assert_eq!(moved(1, 2, &ids), None);
    }
}
