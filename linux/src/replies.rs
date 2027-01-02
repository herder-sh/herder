//! Replies that quote what they answer, in the personal agent's chat (#1782,
//! `docs/specs/personal-agent.md`, Decided in #1782).
//!
//! - An agent message with `reply_to` quotes the person's message it answers at the top of its
//!   bubble: a thin neutral rule, "You", and the words on one line. A click on the quote goes to
//!   that message and marks it for a moment. A person's reply quotes the agent's message the
//!   same way, under the agent's name.
//! - Right-click on an agent message offers Reply and Copy; Ctrl+R replies to the latest. The
//!   composer then says "Replying to ‹name›" over the editor until the prompt goes, or Escape or
//!   its close button drops it.
//! - Under a message of the person's that got replies, "N replies" opens the message on its own
//!   with only its replies; what is written there replies to it.

use adw::prelude::*;
use gtk::{gio, pango};
use herder_protocol::{Item, ItemBody, ItemId, QUIET_REPLY, ReplyTo};

use crate::session::{Entry, Session};

/// The message the composer replies to: its id, and its first line, which the bar shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replying {
    pub item_id: ItemId,
    pub line: String,
}

/// What a count of replies says under the message that got them.
pub fn count(replies: usize) -> String {
    if replies == 1 {
        "1 reply".to_owned()
    } else {
        format!("{replies} replies")
    }
}

/// The text of a message of the chat, the person's or the agent's.
pub fn text(item: &Item) -> Option<&str> {
    match &item.body {
        ItemBody::UserMessage { text, .. } | ItemBody::AssistantMessage { text } => Some(text),
        _ => None,
    }
}

/// An agent message of the main conversation that says something to the person.
fn says(item: &Item) -> bool {
    matches!(&item.body, ItemBody::AssistantMessage { text }
        if !text.trim().is_empty() && text.trim() != QUIET_REPLY)
        && item.parent_call_id.is_none()
}

/// The reply bar for the message `id` of `session`, when it is one of the agent's.
pub fn replying_to(session: &Session, id: &ItemId) -> Option<Replying> {
    let (_, item) = session.item(id)?;
    says(item).then(|| Replying {
        item_id: item.id.clone(),
        line: herder_agent_line::first_line(text(item).unwrap_or_default()),
    })
}

/// The latest agent message the chat shows, as `shown` says of each entry, for Ctrl+R.
pub fn latest(session: &Session, shown: impl Fn(usize) -> bool) -> Option<Replying> {
    let at = session
        .entries
        .iter()
        .enumerate()
        .rposition(|(at, entry)| matches!(entry, Entry::Item(item) if says(item)) && shown(at))?;
    let Entry::Item(item) = &session.entries[at] else {
        return None;
    };
    replying_to(session, &item.id)
}

/// What the next prompt replies to: the message the bar shows, else, in the view of one
/// message's replies, that message. The daemon picks the quote.
pub fn reply_to(replying: Option<&Replying>, thread: Option<&ItemId>) -> Option<ReplyTo> {
    let item_id = replying.map(|r| &r.item_id).or(thread)?;
    Some(ReplyTo {
        item_id: item_id.clone(),
        quote: None,
        task: None,
    })
}

/// Whether the entry `at` shows in the view of `pinned`'s replies: the message itself, and
/// the messages of the conversation that reply to it, or to one of those: the agent's replies,
/// what the person wrote there and the agent's answers to that.
pub fn in_thread(session: &Session, pinned: &ItemId, at: usize) -> bool {
    let Some(Entry::Item(item)) = session.entries.get(at) else {
        return false;
    };
    let message = match &item.body {
        ItemBody::AssistantMessage { .. } => true,
        ItemBody::UserMessage { .. } => item.agent_message.is_none(),
        _ => false,
    };
    message
        && item.parent_call_id.is_none()
        && (item.id == *pinned || leads_to(session, item.reply_to.as_deref(), pinned))
}

/// Whether what `reply_to` answers is `pinned`, or replies to it in turn.
pub fn leads_to(session: &Session, reply_to: Option<&ReplyTo>, pinned: &ItemId) -> bool {
    let mut next = reply_to;
    // A chain is as long as the chat at most; a loop, which the daemon never makes, ends.
    for _ in 0..=session.entries.len() {
        let Some(reply_to) = next else {
            return false;
        };
        if reply_to.item_id == *pinned {
            return true;
        }
        next = session
            .item(&reply_to.item_id)
            .and_then(|(_, item)| item.reply_to.as_deref());
    }
    false
}

/// Who said the message `reply_to` names, and the words its quote shows: the quote the daemon
/// kept, else the message's first line. `None` when there is nothing to show of it.
pub fn quoted(
    session: &Session,
    reply_to: &ReplyTo,
    from_agent: bool,
    agent_name: &str,
) -> Option<(String, String)> {
    let message = session.item(&reply_to.item_id).map(|(_, item)| item);
    let words = reply_to
        .quote
        .clone()
        .filter(|quote| !quote.trim().is_empty())
        .or_else(|| message.and_then(text).map(herder_agent_line::first_line))
        .filter(|words| !words.is_empty())?;
    // Unknown, the message is the person's when the agent answers it, and the other way round.
    let agents = message.map_or(!from_agent, |item| {
        matches!(item.body, ItemBody::AssistantMessage { .. })
    });
    let who = if agents { agent_name } else { "You" };
    Some((who.to_owned(), words))
}

/// The quote at the top of a bubble: a neutral rule, who said it and the words, on one line.
/// A click goes to the message, `session.go-to-message`.
pub fn quote(who: &str, words: &str, id: &ItemId) -> gtk::Box {
    let quote = gtk::Box::new(gtk::Orientation::Vertical, 0);
    quote.add_css_class("reply-quote");
    quote.set_tooltip_text(Some("Go to the message"));
    quote.set_cursor_from_name(Some("pointer"));
    quote.append(
        &gtk::Label::builder()
            .label(who)
            .xalign(0.0)
            .css_classes(["caption-heading", "dim-label"])
            .build(),
    );
    quote.append(
        &gtk::Label::builder()
            .label(words.split_whitespace().collect::<Vec<_>>().join(" "))
            .xalign(0.0)
            .single_line_mode(true)
            .ellipsize(pango::EllipsizeMode::End)
            .css_classes(["caption", "dim-label"])
            .build(),
    );
    let click = gtk::GestureClick::new();
    let target = id.to_string();
    click.connect_released(move |gesture, _, _, _| {
        if let Some(widget) = gesture.widget() {
            let _ = widget.activate_action("session.go-to-message", Some(&target.to_variant()));
        }
    });
    quote.add_controller(click);
    quote
}

/// What a right-click on an agent message offers: Reply and Copy, unless words of it are
/// selected, which its labels' own menu copies and comments on.
pub fn offer_menu(bubble: &gtk::Box, id: &ItemId) {
    let click = gtk::GestureClick::new();
    click.set_button(3);
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let target = id.to_string();
    click.connect_pressed(move |gesture, _, x, y| {
        let Some(bubble) = gesture.widget() else {
            return;
        };
        if selects(&bubble) {
            return;
        }
        gesture.set_state(gtk::EventSequenceState::Claimed);
        let popover = gtk::PopoverMenu::from_model(Some(&menu(&target)));
        popover.set_has_arrow(false);
        popover.set_halign(gtk::Align::Start);
        popover.set_parent(&bubble);
        let (x, y) = (x.round() as i32, y.round() as i32);
        popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x, y, 1, 1)));
        popover.connect_closed(|popover| {
            let popover = popover.clone();
            // After the item's action ran: unparented at once, it would not.
            gtk::glib::idle_add_local_once(move || popover.unparent());
        });
        popover.popup();
    });
    bubble.add_controller(click);
}

/// The menu of an agent message.
pub fn menu(id: &str) -> gio::Menu {
    let menu = gio::Menu::new();
    for (label, action) in [("Reply", "session.reply"), ("Copy", "session.copy-message")] {
        let item = gio::MenuItem::new(Some(label), None);
        item.set_action_and_target_value(Some(action), Some(&id.to_variant()));
        menu.append_item(&item);
    }
    menu
}

/// Whether a label in `widget` has words selected.
fn selects(widget: &gtk::Widget) -> bool {
    if let Some(label) = widget.downcast_ref::<gtk::Label>()
        && label
            .selection_bounds()
            .is_some_and(|(start, end)| start != end)
    {
        return true;
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        if selects(&current) {
            return true;
        }
        child = current.next_sibling();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use herder_protocol::{AgentMessage, PermissionMode, SessionId, TurnId};

    fn message(id: &str, body: ItemBody, reply_to: Option<(&str, Option<&str>)>) -> Item {
        Item {
            agent_message: None,
            follow_up: None,
            parent_call_id: None,
            reply_to: reply_to.map(|(to, quote)| {
                Box::new(ReplyTo {
                    item_id: ItemId::new(to),
                    quote: quote.map(Into::into),
                    task: None,
                })
            }),
            id: ItemId::new(id),
            turn_id: TurnId::new("t1"),
            body,
        }
    }

    fn mine(id: &str, text: &str, to: Option<&str>) -> Item {
        let body = ItemBody::UserMessage {
            text: text.into(),
            attachments: Vec::new(),
        };
        message(id, body, to.map(|to| (to, None)))
    }

    fn says(id: &str, text: &str, to: Option<(&str, Option<&str>)>) -> Item {
        message(id, ItemBody::AssistantMessage { text: text.into() }, to)
    }

    fn session(items: Vec<Item>) -> Session {
        let mut session = Session::default();
        session.personal_agent = true;
        session.entries = items.into_iter().map(Entry::Item).collect();
        session
    }

    /// Three requests, three replies quoting each, a later one, and the person's reply to one.
    fn chat() -> Session {
        let mut note = mine("n1", "[herder] PR 418 merged", None);
        note.agent_message = Some(AgentMessage {
            sender_session_id: SessionId::new("helper"),
            message_id: "m".into(),
            hop_count: 1,
            permission_ceiling: PermissionMode::FullAccess,
            note: None,
        });
        session(vec![
            mine("m1", "Morning! Three things:\n1. Invite emails…", None),
            says(
                "a1",
                "On it.",
                Some(("m1", Some("invite emails land in spam"))),
            ),
            says("a2", "On it, v15.", Some(("m1", Some("Stripe SDK to v15")))),
            says("a3", "14 days.", Some(("m1", None))),
            says("a4", "(quiet)", None),
            note,
            says(
                "a5",
                "PR #418 is open.",
                Some(("m1", Some("Stripe SDK to v15"))),
            ),
            mine("m2", "Ship it tonight.", Some("a5")),
            says(
                "a6",
                "**Will do.** I'll hold it.\nFor 18:00.",
                Some(("m2", None)),
            ),
        ])
    }

    #[test]
    fn a_count_reads_as_words() {
        assert_eq!(count(1), "1 reply");
        assert_eq!(count(6), "6 replies");
    }

    #[test]
    fn ctrl_r_replies_to_the_latest_agent_message_shown() {
        let chat = chat();
        let latest_of = |shown: &dyn Fn(usize) -> bool| latest(&chat, shown);
        assert_eq!(
            latest_of(&|_| true),
            Some(Replying {
                item_id: ItemId::new("a6"),
                line: "Will do. I'll hold it.".into(),
            })
        );
        // Not one the chat leaves out, nor a quiet reply.
        assert_eq!(
            latest_of(&|at| at < 5).map(|r| r.item_id),
            Some(ItemId::new("a3"))
        );
        assert_eq!(latest_of(&|at| at == 4), None);
        // A message of the person's takes no reply bar.
        assert_eq!(replying_to(&chat, &ItemId::new("m2")), None);
        assert_eq!(replying_to(&chat, &ItemId::new("gone")), None);
    }

    #[test]
    fn the_bar_wins_over_the_view_of_a_messages_replies() {
        let bar = Replying {
            item_id: ItemId::new("a5"),
            line: "PR #418 is open.".into(),
        };
        let thread = ItemId::new("m1");
        let to = |replying, thread| reply_to(replying, thread).map(|r: ReplyTo| r.item_id);
        assert_eq!(to(Some(&bar), Some(&thread)), Some(ItemId::new("a5")));
        assert_eq!(to(None, Some(&thread)), Some(ItemId::new("m1")));
        assert_eq!(to(Some(&bar), None), Some(ItemId::new("a5")));
        assert_eq!(to(None, None), None);
        // The quote is the daemon's to pick.
        assert_eq!(reply_to(Some(&bar), None).and_then(|r| r.quote), None);
    }

    #[test]
    fn the_view_of_a_messages_replies_shows_it_and_only_them() {
        let chat = chat();
        let shown = |pinned: &str| {
            (0..chat.entries.len())
                .filter(|at| in_thread(&chat, &ItemId::new(pinned), *at))
                .map(|at| match &chat.entries[at] {
                    Entry::Item(item) => item.id.to_string(),
                    _ => String::new(),
                })
                .collect::<Vec<_>>()
        };
        // With what the person said to one of its replies, and the agent's answer to that.
        assert_eq!(shown("m1"), ["m1", "a1", "a2", "a3", "a5", "m2", "a6"]);
        assert_eq!(shown("a5"), ["a5", "m2", "a6"]);
        assert_eq!(shown("m2"), ["m2", "a6"]);
        // Not the quiet reply, a note, nor another message.
        assert_eq!(shown("a1"), ["a1"]);
    }

    #[test]
    fn a_quote_says_who_said_it_and_falls_back_to_the_first_line() {
        let chat = chat();
        let reply_to_of = |id: &str| match &chat.entries[chat.item(&ItemId::new(id)).unwrap().0] {
            Entry::Item(item) => *item.reply_to.clone().unwrap(),
            _ => unreachable!(),
        };
        assert_eq!(
            quoted(&chat, &reply_to_of("a1"), true, "Juniper"),
            Some(("You".into(), "invite emails land in spam".into()))
        );
        assert_eq!(
            quoted(&chat, &reply_to_of("a3"), true, "Juniper"),
            Some(("You".into(), "Morning! Three things:".into()))
        );
        assert_eq!(
            quoted(&chat, &reply_to_of("m2"), false, "Juniper"),
            Some(("Juniper".into(), "PR #418 is open.".into()))
        );
        // A message not loaded: who by who answers it; without words, no quote.
        let gone = ReplyTo {
            item_id: ItemId::new("gone"),
            quote: Some("trial length".into()),
            task: None,
        };
        assert_eq!(
            quoted(&chat, &gone, true, "Juniper"),
            Some(("You".into(), "trial length".into()))
        );
        let bare = ReplyTo {
            quote: None,
            ..gone
        };
        assert_eq!(quoted(&chat, &bare, true, "Juniper"), None);
    }
}
