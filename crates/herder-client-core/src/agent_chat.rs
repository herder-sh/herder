//! What a personal agent's chat shows of its turns (`docs/specs/personal-agent.md`, Decided in
//! P39.15), decided here so every app shows the same conversation.
//!
//! herder sends the agent notes about the sessions it watches. The chat reads as a
//! conversation between the person and their agent: a turn only notes started is hidden while
//! it runs and when it ends with nothing for the person, and otherwise shows what it says,
//! with the note folded into a line. A turn the person wrote in is always shown.
//!
//! A turn herder set aside to have the agent answer a newer message is not one that was stopped:
//! one a note started stays hidden, and the turn that goes on with the work shows what it says.
//!
//! The agent answers a message's requests with replies that quote them (Decided in #1782): an
//! agent message with `reply_to`. A reply is for the person whatever started its turn, so it
//! shows at once, even in a turn a note started that ends with `(quiet)`. [`replies_to`] counts
//! the replies each of the person's messages got, for its "N replies".
//!
//! An app folds each event of the chat's session through [`agent_turn_after`], keeps the
//! [`AgentTurn`] of each turn by its id, and asks it how to show the turn and its items.

use std::collections::HashMap;

use herder_protocol::{Event, EventBody, Item, ItemBody, ItemId, QUIET_REPLY, TurnId};

/// The tool call herder makes in a turn it sets aside for a newer message of the person's, just
/// before the turn ends interrupted: the agent goes on with the work in a later turn.
const SET_ASIDE: &str = "herder_set_aside";

/// One turn of a personal agent's chat, as far as its events were folded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentTurn {
    /// The turn.
    pub turn_id: TurnId,
    /// Whether another session's message or herder's note started it. So counts a turn whose
    /// start is not among the events folded, as when an app shows a chat's latest first: a
    /// quiet one does not show until the rest has loaded.
    pub noted: bool,
    /// Whether it has a message of the person's.
    pub person: bool,
    /// Whether it has a prompt of its own. One without, as a retry after a failover, answers
    /// the turn before it, and takes `noted` and `person` from there.
    pub prompted: bool,
    /// Whether it put something before the person besides its reply: a question, an approval
    /// request, an artifact, or that it failed or was stopped.
    pub reached: bool,
    /// Whether it ended.
    pub ended: bool,
    /// Its last message.
    pub reply: Option<ItemId>,
    /// Whether that message only says that the person need hear nothing; with no message, that
    /// herder set the turn aside for a newer message of the person's.
    pub quiet: bool,
    /// Its latest reply: a message of the agent's answering one of the chat's, with
    /// `reply_to`, which the person sees whatever started the turn.
    pub replied: Option<ItemId>,
}

/// How a personal agent's chat shows a turn, or an item of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AgentView {
    /// As in any session.
    Shown,
    /// A turn a note started, with something for the person: its note as one line that
    /// opens. An item: that line.
    Folded,
    /// Not at all, unless the person asked to see the agent's activity.
    Hidden,
}

impl AgentTurn {
    fn new(turn_id: TurnId, before: Option<&Self>) -> Self {
        Self {
            turn_id,
            noted: before.is_none_or(|turn| turn.noted),
            person: before.is_some_and(|turn| turn.person),
            prompted: false,
            reached: false,
            ended: false,
            reply: None,
            quiet: false,
            replied: None,
        }
    }

    fn take(&mut self, item: &Item) {
        match &item.body {
            ItemBody::UserMessage { .. } => {
                if !self.prompted {
                    (self.prompted, self.noted, self.person) = (true, false, false);
                }
                match item.agent_message {
                    Some(_) => self.noted = true,
                    None => self.person = true,
                }
            }
            ItemBody::AssistantMessage { text } if !text.trim().is_empty() => {
                self.reply = Some(item.id.clone());
                self.quiet = text.trim() == QUIET_REPLY;
                if item.reply_to.is_some() {
                    self.replied = Some(item.id.clone());
                }
            }
            // Whatever it says, it says in the later turn.
            ItemBody::ToolCall { name, .. } if name == SET_ASIDE => {
                (self.reply, self.quiet, self.reached) = (None, true, false);
            }
            _ => {}
        }
    }

    /// How the chat shows the turn: its items by [`AgentTurn::item_view`], and everything
    /// else of it unless the turn is [`AgentView::Hidden`].
    pub fn view(&self) -> AgentView {
        if self.person || !self.noted {
            AgentView::Shown
        } else if self.reached
            || self.replied.is_some()
            || (self.ended && self.reply.is_some() && !self.quiet)
        {
            AgentView::Folded
        } else {
            AgentView::Hidden
        }
    }

    /// How the chat shows `item`, one of the turn's, complete or still streaming.
    pub fn item_view(&self, item: &Item) -> AgentView {
        let view = self.view();
        match &item.body {
            _ if view == AgentView::Hidden => view,
            ItemBody::UserMessage { .. } if item.agent_message.is_some() => AgentView::Folded,
            ItemBody::UserMessage { .. } => AgentView::Shown,
            _ if view == AgentView::Shown => view,
            // A reply is for the person as soon as it is said.
            ItemBody::AssistantMessage { .. } if item.reply_to.is_some() => AgentView::Shown,
            // Only what the turn came to is for the person, not how it got there.
            ItemBody::AssistantMessage { .. }
                if self.ended && !self.quiet && self.reply.as_ref() == Some(&item.id) =>
            {
                AgentView::Shown
            }
            _ => AgentView::Hidden,
        }
    }
}

/// The latest turn once `event` is folded into it, given the latest before it: the next one
/// when `event` starts one. `None` until the session's first turn.
pub fn agent_turn_after(turn: Option<AgentTurn>, event: &Event) -> Option<AgentTurn> {
    let turn_id = match &event.body {
        EventBody::ItemAdded { item } if item.parent_call_id.is_none() => &item.turn_id,
        EventBody::TurnStarted { turn_id }
        | EventBody::TurnCompleted { turn_id, .. }
        | EventBody::TurnFailed { turn_id, .. }
        | EventBody::TurnInterrupted { turn_id }
        | EventBody::ApprovalRequested { turn_id, .. }
        | EventBody::QuestionAsked { turn_id, .. } => turn_id,
        EventBody::ArtifactPublished { .. } => {
            return turn.map(|turn| AgentTurn {
                reached: true,
                ..turn
            });
        }
        _ => return turn,
    };
    let mut turn = match turn {
        Some(turn) if turn.turn_id == *turn_id => turn,
        before => AgentTurn::new(turn_id.clone(), before.as_ref()),
    };
    match &event.body {
        EventBody::ItemAdded { item } => turn.take(item),
        EventBody::TurnCompleted { .. } => turn.ended = true,
        // Set aside, not stopped: only the later turn is for the person.
        EventBody::TurnInterrupted { .. } | EventBody::TurnFailed { .. }
            if turn.reply.is_none() && turn.quiet =>
        {
            (turn.ended, turn.reached) = (true, false);
        }
        EventBody::TurnFailed { .. } | EventBody::TurnInterrupted { .. } => {
            (turn.ended, turn.reached) = (true, true);
        }
        EventBody::ApprovalRequested { .. } | EventBody::QuestionAsked { .. } => {
            turn.reached = true;
        }
        _ => {}
    }
    Some(turn)
}

/// The replies each message of the chat got, by the message's id: the agent's messages of the
/// main conversation whose `reply_to` names it, in the order of `items`. A message with none
/// is left out. An app shows "N replies" under a message of the person's with the count, and
/// the message with only these when it is tapped.
pub fn replies_to<'a>(items: impl IntoIterator<Item = &'a Item>) -> HashMap<ItemId, Vec<ItemId>> {
    let mut replies: HashMap<ItemId, Vec<ItemId>> = HashMap::new();
    for item in items {
        if let (Some(reply_to), None, ItemBody::AssistantMessage { .. }) =
            (&item.reply_to, &item.parent_call_id, &item.body)
        {
            replies
                .entry(reply_to.item_id.clone())
                .or_default()
                .push(item.id.clone());
        }
    }
    replies
}

/// What the chat's folded line says of `item`, a message the person did not write.
pub fn note_line(item: &Item) -> String {
    item.agent_message
        .as_ref()
        .and_then(|message| message.note.as_ref())
        .map_or_else(
            || "Note from another session".to_owned(),
            |note| note.line.clone(),
        )
}

#[cfg(test)]
mod tests {
    use herder_protocol::{
        AgentMessage, ErrorClass, NoteAbout, PermissionMode, QuestionId, Route, SessionId,
        Timestamp, TurnError, UserId,
    };

    use super::*;

    fn item(turn: &str, id: &str, body: ItemBody, note: bool) -> Item {
        Item {
            agent_message: note.then(|| AgentMessage {
                sender_session_id: SessionId::new("helper"),
                message_id: format!("herder-note:helper:{id}"),
                hop_count: 1,
                permission_ceiling: PermissionMode::FullAccess,
                note: Some(Box::new(NoteAbout {
                    line: "PR 1342 helper finished".into(),
                    request: None,
                })),
            }),
            follow_up: None,
            parent_call_id: None,
            reply_to: None,
            id: ItemId::new(id),
            turn_id: TurnId::new(turn),
            body,
        }
    }

    fn user(turn: &str, id: &str, note: bool) -> Item {
        let body = ItemBody::UserMessage {
            text: "text".into(),
            attachments: Vec::new(),
        };
        item(turn, id, body, note)
    }

    fn says(turn: &str, id: &str, text: &str) -> Item {
        item(
            turn,
            id,
            ItemBody::AssistantMessage { text: text.into() },
            false,
        )
    }

    fn reply(turn: &str, id: &str, to: &str, text: &str) -> Item {
        Item {
            reply_to: Some(Box::new(herder_protocol::ReplyTo {
                item_id: ItemId::new(to),
                quote: Some("upgrade Stripe".into()),
                task: None,
            })),
            ..says(turn, id, text)
        }
    }

    fn added(item: &Item) -> EventBody {
        EventBody::ItemAdded { item: item.clone() }
    }

    fn started(turn: &str) -> EventBody {
        EventBody::TurnStarted {
            turn_id: TurnId::new(turn),
        }
    }

    fn completed(turn: &str) -> EventBody {
        EventBody::TurnCompleted {
            turn_id: TurnId::new(turn),
            usage: None,
        }
    }

    fn failed(turn: &str) -> EventBody {
        EventBody::TurnFailed {
            turn_id: TurnId::new(turn),
            error: TurnError {
                class: ErrorClass::LimitReached,
                message: "limit".into(),
            },
        }
    }

    fn after(turn: Option<AgentTurn>, bodies: Vec<EventBody>) -> AgentTurn {
        bodies
            .into_iter()
            .fold(turn, |turn, body| {
                let event = Event {
                    session_id: SessionId::new("agent"),
                    seq: 1,
                    at: Timestamp::UNIX_EPOCH,
                    by: None::<UserId>,
                    body,
                };
                agent_turn_after(turn, &event)
            })
            .unwrap()
    }

    #[test]
    fn a_quiet_exchange_is_hidden_from_its_start() {
        let (note, reply) = (user("t1", "n", true), says("t1", "r", " (quiet)\n"));
        let running = after(None, vec![added(&note), started("t1")]);
        assert_eq!(running.view(), AgentView::Hidden);
        assert_eq!(running.item_view(&note), AgentView::Hidden);
        // What streams before the turn's verdict is known does not flash up either.
        assert_eq!(
            running.item_view(&says("t1", "s", "(qui")),
            AgentView::Hidden
        );
        let ended = after(Some(running), vec![added(&reply), completed("t1")]);
        assert_eq!(ended.view(), AgentView::Hidden);
        assert_eq!(ended.item_view(&reply), AgentView::Hidden);
    }

    #[test]
    fn a_note_with_an_answer_folds_and_only_the_answer_shows() {
        let (note, passing) = (user("t1", "n", true), says("t1", "p", "Let me look."));
        let reply = says("t1", "r", "It is merged.");
        let turn = after(
            None,
            vec![added(&note), started("t1"), added(&passing), added(&reply)],
        );
        assert_eq!(turn.view(), AgentView::Hidden);
        let turn = after(Some(turn), vec![completed("t1")]);
        assert_eq!(turn.view(), AgentView::Folded);
        assert_eq!(turn.item_view(&note), AgentView::Folded);
        assert_eq!(turn.item_view(&passing), AgentView::Hidden);
        assert_eq!(turn.item_view(&reply), AgentView::Shown);
        assert_eq!(note_line(&note), "PR 1342 helper finished");
    }

    #[test]
    fn a_persons_message_shows_next_to_a_quiet_exchange_and_beside_a_note() {
        let quiet = after(
            None,
            vec![
                added(&user("t1", "n", true)),
                added(&says("t1", "r", "(quiet)")),
                completed("t1"),
            ],
        );
        // The person's next message, queued behind the note, is a turn of its own.
        let mine = user("t2", "m", false);
        let turn = after(Some(quiet), vec![added(&mine), started("t2")]);
        assert_eq!(turn.view(), AgentView::Shown);
        assert_eq!(turn.item_view(&mine), AgentView::Shown);

        // In one turn with a note, whichever came first and whatever the agent answers.
        for note_first in [true, false] {
            let note = user("t3", "n", true);
            let mine = user("t3", "m", false);
            let mut events = vec![added(&note), added(&mine)];
            if !note_first {
                events.reverse();
            }
            events.extend([added(&says("t3", "r", "(quiet)")), completed("t3")]);
            let turn = after(Some(turn.clone()), events);
            assert_eq!(turn.view(), AgentView::Shown);
            assert_eq!(turn.item_view(&mine), AgentView::Shown);
            assert_eq!(turn.item_view(&note), AgentView::Folded);
        }
    }

    #[test]
    fn a_failed_turn_stays_visible_and_its_quiet_retry_does_not_show() {
        let failed = after(
            None,
            vec![added(&user("t1", "n", true)), started("t1"), failed("t1")],
        );
        assert_eq!(failed.view(), AgentView::Folded);
        // The retry on another account has no prompt of its own.
        let retry = after(
            Some(failed),
            vec![
                started("t2"),
                added(&says("t2", "r", "(quiet)")),
                completed("t2"),
            ],
        );
        assert_eq!(retry.view(), AgentView::Hidden);
    }

    #[test]
    fn a_note_set_aside_for_the_persons_message_stays_hidden() {
        let call = ItemBody::ToolCall {
            name: SET_ASIDE.into(),
            input: serde_json::Value::Null,
        };
        let aside = |turn: &str, note: bool| {
            let events = vec![
                added(&user(turn, "n", note)),
                started(turn),
                added(&says(turn, "r", "Looking.")),
                added(&item(turn, "c", call.clone(), false)),
                EventBody::TurnInterrupted {
                    turn_id: TurnId::new(turn),
                },
            ];
            after(None, events).view()
        };
        assert_eq!(aside("t1", true), AgentView::Hidden);
        assert_eq!(aside("t2", false), AgentView::Shown);

        // One that hit a limit is set aside once the person writes, after it failed.
        let marker = added(&item("t3", "c", call, false));
        let events = vec![added(&user("t3", "n", true)), started("t3"), failed("t3")];
        let turn = after(None, events);
        assert_eq!(turn.view(), AgentView::Folded);
        assert_eq!(after(Some(turn), vec![marker]).view(), AgentView::Hidden);
    }

    #[test]
    fn a_question_to_the_person_shows_while_the_turn_runs() {
        let turn = after(
            None,
            vec![
                added(&user("t1", "n", true)),
                EventBody::QuestionAsked {
                    question_id: QuestionId::new("q"),
                    turn_id: TurnId::new("t1"),
                    text: "Which?".into(),
                    choices: Vec::new(),
                    multi_select: false,
                    routed_to: Route::User,
                    reason: None,
                },
            ],
        );
        assert_eq!(turn.view(), AgentView::Folded);
        assert_eq!(turn.item_view(&says("t1", "s", "Hm")), AgentView::Hidden);
    }

    #[test]
    fn a_retry_of_the_persons_message_shows() {
        let turn = after(
            None,
            vec![
                added(&user("t1", "m", false)),
                failed("t1"),
                started("t2"),
                added(&says("t2", "r", "Done.")),
                completed("t2"),
            ],
        );
        assert_eq!(turn.view(), AgentView::Shown);
    }

    #[test]
    fn a_turn_cut_from_its_note_shows_nothing_until_it_says_something() {
        let (looks, quiet) = (says("t1", "p", "Let me look."), says("t1", "a", "(quiet)"));
        let running = after(None, vec![added(&looks)]);
        assert_eq!(running.view(), AgentView::Hidden);
        let turn = after(Some(running.clone()), vec![added(&quiet), completed("t1")]);
        assert_eq!(turn.view(), AgentView::Hidden);
        let told = says("t1", "a", "It is merged.");
        let turn = after(Some(running), vec![added(&told), completed("t1")]);
        assert_eq!(turn.item_view(&looks), AgentView::Hidden);
        assert_eq!(turn.item_view(&told), AgentView::Shown);
    }

    #[test]
    fn the_first_turn_of_a_chat_is_the_persons_once_its_message_is_known() {
        let mine = user("t1", "m", false);
        let turn = after(None, vec![started("t1"), added(&mine)]);
        assert_eq!(turn.view(), AgentView::Shown);
    }

    #[test]
    fn a_note_turn_that_replies_and_ends_quiet_shows_its_replies() {
        let note = user("t1", "n", true);
        let (passing, answer) = (
            says("t1", "p", "Let me look."),
            reply("t1", "r", "m", "Merged."),
        );
        let quiet = says("t1", "q", "(quiet)");
        // The reply shows as soon as it is said, while the turn runs.
        let running = after(None, vec![added(&note), started("t1"), added(&passing)]);
        assert_eq!(running.view(), AgentView::Hidden);
        let running = after(Some(running), vec![added(&answer)]);
        assert_eq!(running.view(), AgentView::Folded);
        assert_eq!(running.item_view(&answer), AgentView::Shown);
        assert_eq!(running.item_view(&passing), AgentView::Hidden);
        // Ended with `(quiet)`, the turn still shows its reply, and only that.
        let ended = after(Some(running), vec![added(&quiet), completed("t1")]);
        assert_eq!(ended.replied, Some(ItemId::new("r")));
        assert_eq!(ended.view(), AgentView::Folded);
        assert_eq!(ended.item_view(&note), AgentView::Folded);
        assert_eq!(ended.item_view(&answer), AgentView::Shown);
        assert_eq!(ended.item_view(&passing), AgentView::Hidden);
        assert_eq!(ended.item_view(&quiet), AgentView::Hidden);
        // A quiet note turn without one stays hidden.
        let hidden = after(
            Some(ended),
            vec![
                added(&user("t2", "n2", true)),
                added(&says("t2", "q2", "(quiet)")),
                completed("t2"),
            ],
        );
        assert_eq!(hidden.replied, None);
        assert_eq!(hidden.view(), AgentView::Hidden);
    }

    #[test]
    fn replies_are_counted_per_message_in_order() {
        let mut child = reply("t1", "c", "m1", "inside a helper");
        child.parent_call_id = Some(ItemId::new("call"));
        let mine = Item {
            reply_to: reply("t2", "x", "a", "").reply_to,
            ..user("t2", "m2", false)
        };
        let items = [
            user("t1", "m1", false),
            reply("t1", "a", "m1", "On it."),
            reply("t1", "b", "m1", "14 days."),
            says("t1", "q", "(quiet)"),
            child,
            mine,
            reply("t3", "d", "m1", "Merged."),
            reply("t3", "e", "m2", "Will do."),
        ];
        let replies = replies_to(&items);
        assert_eq!(replies.len(), 2);
        let ids = |ids: &[&str]| ids.iter().map(|id| ItemId::new(*id)).collect::<Vec<_>>();
        assert_eq!(replies[&ItemId::new("m1")], ids(&["a", "b", "d"]));
        assert_eq!(replies[&ItemId::new("m2")], ids(&["e"]));
    }
}
