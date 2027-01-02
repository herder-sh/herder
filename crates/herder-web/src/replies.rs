//! Replies in the personal agent's chat (`docs/specs/personal-agent.md`, Decided in #1782): the
//! quote at the top of a reply's bubble, what the composer's reply bar says and sends, and which
//! entries the view of one message's replies shows.

use std::collections::HashMap;

use herder_protocol::{Item, ItemBody, ItemId, ReplyTo};

use crate::session::{Entry, first_line};

/// What a reply quotes, as its bubble shows it: who said the message, and the words quoted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quote {
    /// The entry of the message quoted, which a click on the quote shows.
    pub at: Option<usize>,
    pub who: String,
    pub text: String,
}

/// The quote `item` carries, if it answers a message: "You" for one of the person's, `agent`
/// for one of the agent's. The words are the quote the daemon kept, else the message's first
/// line; `ids` finds the message among `entries`.
pub fn quote(
    item: &Item,
    entries: &[Entry],
    ids: &HashMap<ItemId, usize>,
    agent: &str,
) -> Option<Quote> {
    let reply_to = item.reply_to.as_deref()?;
    let at = ids.get(&reply_to.item_id).copied();
    let quoted = at.and_then(|at| match entries.get(at) {
        Some(Entry::Item(item)) => Some(item),
        _ => None,
    });
    let (who, said) = match quoted.map(|item| &item.body) {
        Some(ItemBody::AssistantMessage { text }) => (agent.to_owned(), Some(text)),
        Some(ItemBody::UserMessage { text, .. }) => ("You".to_owned(), Some(text)),
        // A message not loaded: the person answers the agent's, the agent the person's.
        _ if item_is_persons(item) => (agent.to_owned(), None),
        _ => ("You".to_owned(), None),
    };
    let text = reply_to
        .quote
        .clone()
        .filter(|quote| !quote.trim().is_empty())
        .or_else(|| said.map(|said| first_line(said).to_owned()))?;
    Some(Quote { at, who, text })
}

fn item_is_persons(item: &Item) -> bool {
    matches!(item.body, ItemBody::UserMessage { .. })
}

/// What the composer's bar says of the agent's message `text` it replies to: its first line.
pub fn replying_line(text: &str) -> String {
    first_line(text).to_owned()
}

/// What a prompt that replies to the message `id` sends: the message, and no words picked of it,
/// so the daemon quotes the message's start.
pub fn reply_to(id: ItemId) -> ReplyTo {
    ReplyTo {
        item_id: id,
        quote: None,
        task: None,
    }
}

/// The button under a message of the person's that got `count` replies.
pub fn count(count: usize) -> String {
    match count {
        1 => "1 reply".to_owned(),
        count => format!("{count} replies"),
    }
}

/// The entries the view of the replies to the message `root` shows: the message, then its
/// replies in order. Empty while the message is not among the entries.
pub fn thread(
    root: &ItemId,
    replies: &HashMap<ItemId, Vec<ItemId>>,
    ids: &HashMap<ItemId, usize>,
) -> Vec<usize> {
    let Some(&first) = ids.get(root) else {
        return Vec::new();
    };
    let replies = replies.get(root).into_iter().flatten();
    std::iter::once(first)
        .chain(replies.filter_map(|id| ids.get(id).copied()))
        .collect()
}

#[cfg(test)]
mod tests {
    use herder_protocol::TurnId;

    use super::*;

    fn item(id: &str, body: ItemBody, reply_to: Option<(&str, Option<&str>)>) -> Item {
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

    fn mine(id: &str, text: &str, to: Option<(&str, Option<&str>)>) -> Entry {
        let body = ItemBody::UserMessage {
            text: text.into(),
            attachments: Vec::new(),
        };
        Entry::Item(item(id, body, to))
    }

    fn says(id: &str, text: &str, to: Option<(&str, Option<&str>)>) -> Entry {
        let body = ItemBody::AssistantMessage { text: text.into() };
        Entry::Item(item(id, body, to))
    }

    fn ids(entries: &[Entry]) -> HashMap<ItemId, usize> {
        let items = entries
            .iter()
            .enumerate()
            .filter_map(|(at, entry)| match entry {
                Entry::Item(item) => Some((item.id.clone(), at)),
                _ => None,
            });
        items.collect()
    }

    fn of(entry: &Entry) -> &Item {
        match entry {
            Entry::Item(item) => item,
            _ => unreachable!("an item"),
        }
    }

    #[test]
    fn a_reply_quotes_what_it_answers_and_who_said_it() {
        let entries = [
            mine(
                "m",
                "Morning! Three things:\n1. Invite emails land in spam",
                None,
            ),
            says(
                "a",
                "On it.",
                Some(("m", Some("invite emails land in spam"))),
            ),
            says("b", "Hello.", Some(("m", None))),
            mine("r", "Ship it tonight.", Some(("a", Some("On it.")))),
            says("c", "Plain.", None),
            says("d", "Lost.", Some(("gone", Some("trial length")))),
        ];
        let ids = ids(&entries);
        let quote = |at: usize| quote(of(&entries[at]), &entries, &ids, "Juniper");
        assert_eq!(
            quote(1),
            Some(Quote {
                at: Some(0),
                who: "You".into(),
                text: "invite emails land in spam".into(),
            })
        );
        // Without the daemon's words, the message's first line.
        assert_eq!(quote(2).unwrap().text, "Morning! Three things:");
        // The person's reply names the agent.
        assert_eq!(quote(3).unwrap().who, "Juniper");
        assert_eq!(quote(3).unwrap().at, Some(1));
        assert_eq!(quote(4), None);
        // A message not loaded still shows its quote, with nowhere to go.
        assert_eq!(quote(5).unwrap().at, None);
        assert_eq!(quote(5).unwrap().who, "You");
    }

    #[test]
    fn the_reply_bar_says_the_first_line_and_sends_the_message() {
        assert_eq!(
            replying_line("\n  PR #418 is open; checks are running.\nMore."),
            "PR #418 is open; checks are running."
        );
        let sent = reply_to(ItemId::new("a"));
        assert_eq!(sent.item_id, ItemId::new("a"));
        assert_eq!((sent.quote, sent.task), (None, None));
    }

    #[test]
    fn the_replies_view_shows_the_message_then_its_replies() {
        let entries = [
            mine("m", "Three things", None),
            says("a", "On it.", Some(("m", None))),
            mine("x", "Other", None),
            says("b", "14 days.", Some(("m", None))),
            says("c", "Other answer.", Some(("x", None))),
        ];
        let ids = ids(&entries);
        let items = entries.iter().map(of);
        let replies = herder_client_core::replies_to(items);
        assert_eq!(thread(&ItemId::new("m"), &replies, &ids), [0, 1, 3]);
        assert_eq!(thread(&ItemId::new("x"), &replies, &ids), [2, 4]);
        assert_eq!(thread(&ItemId::new("a"), &replies, &ids), [1]);
        assert!(thread(&ItemId::new("gone"), &replies, &ids).is_empty());
        assert_eq!(count(1), "1 reply");
        assert_eq!(count(6), "6 replies");
    }
}
