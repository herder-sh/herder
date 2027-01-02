//! A person's message to their personal agent never waits behind the agent's own work
//! (`docs/specs/personal-agent.md`, Decided in #1552).
//!
//! It goes ahead of every note in the agent's queue. A turn that still runs when its
//! [`patience`] ends, seconds after the message came, is set aside: the actor interrupts it,
//! answers the message, then goes on with the interrupted work in a turn of its own, started by
//! the message [`resume`] makes. That works with every adapter, as every one can be
//! interrupted; a CLI that does not stop within [`STOPS_WITHIN`] is stopped itself, and the
//! next one gets the transcript. Work that waits to be tried again, after a limit or for a
//! login, is set aside the same way.
//!
//! The journal says so with a [`TOOL`] tool call in the turn, just before it ends interrupted.
//! Its input names the [`resume`] message to come, so the hub answers the chat thread the turn
//! came from once the work is done, not with "Stopped.".

use std::time::Duration;

use herder_protocol::{
    AgentMessage, Event, EventBody, Item, ItemBody, NoteAbout, PermissionMode, SessionId, TurnId,
};
use serde_json::{Value, json};
use tokio::time::Instant;

/// How long a running turn may go on once a message of the person's waits. Most of an agent's
/// turns end by themselves within it, and lose nothing.
const GIVE_WAY: Duration = Duration::from_secs(5);

/// The same for a turn that answers an earlier message of the person's, so that messages sent
/// one after another do not each cut off the answer to the one before.
const ANSWER: Duration = Duration::from_secs(10);

/// How long an interrupted CLI has to end its turn before it is stopped.
pub(super) const STOPS_WITHIN: Duration = Duration::from_secs(10);

/// The tool name of the item that says a turn was set aside, which herder makes, not the agent.
/// `herder-client-core` knows it too.
pub(crate) const TOOL: &str = "herder_set_aside";

/// What that item says, for the person.
const SAYS: &str = "Your message came first. herder has the agent go on with this after it.";

/// The message id of a resume, before the id of the prompt or turn it goes on with.
const ID: &str = "herder-resume:";

/// The running turn on its way out.
pub(super) struct Aside {
    pub(super) turn: TurnId,
    /// When the next step is due: the interrupt, or stopping a CLI that ignores it.
    pub(super) due: Instant,
    pub(super) interrupted: bool,
    /// Whether the work goes on afterwards; not when the person stopped it.
    pub(super) resumes: bool,
}

/// How long a running turn may go on once a message of the person's waits: longer when it
/// `answers` one, and twice as long for each of the `cut_short` turns in a row that were set
/// aside before they produced anything. A CLI that compacts its context first does so for a
/// minute or more and starts over when interrupted, so a person who keeps writing would else
/// never get an answer.
pub(super) fn patience(answers: bool, cut_short: u32) -> Duration {
    let first = if answers { ANSWER } else { GIVE_WAY };
    first * 2_u32.pow(cut_short.min(4))
}

/// The message that has the agent `session` go on with what it was set aside from: `text`, the
/// prompt `of`, which its person wrote when `from_person`, or a turn its CLI started. When what
/// it was on came `from` another agent, the resume lets it do no more than that message did.
pub(crate) fn resume(
    session: &SessionId,
    of: &str,
    text: Option<&str>,
    from_person: bool,
    from: Option<&AgentMessage>,
) -> (AgentMessage, String) {
    let mut told = String::from(
        "[herder] Your person wrote while you were on something else, so herder set that aside \
         and let you answer them first. Go on with it now from where you left off. A tool call \
         that was cut off may have gone through: check before you repeat it, and ask again what you \
         had asked and got no answer to. If what your \
         person wrote since changed this or settled it, do only what is left, and do not \
         answer again what you answered already; when nothing is left, answer only `(quiet)`.",
    );
    if let Some(text) = text {
        told.push_str(match from_person {
            true => "\n\nYou were on this, which your person wrote: ",
            false => "\n\nYou were on this, which was not from your person: ",
        });
        told.push_str(text);
    }
    let message = AgentMessage {
        sender_session_id: session.clone(),
        message_id: format!("{ID}{of}"),
        hop_count: from.map_or(1, |message| message.hop_count),
        permission_ceiling: from.map_or(PermissionMode::FullAccess, |message| {
            message.permission_ceiling
        }),
        note: Some(Box::new(NoteAbout {
            line: "Back to what your message set aside".to_owned(),
            request: None,
        })),
    };
    (message, told)
}

/// The agent's message that the turn last journaled in `events` answers, whose authority and
/// place in a relay it has; `None` when a person's prompt started it. What herder journals
/// itself, as to go on after a restart, changes neither.
pub(super) fn sent_by(events: &[Event]) -> Option<&AgentMessage> {
    let prompts = events.iter().rev().filter_map(|event| match &event.body {
        EventBody::ItemAdded { item }
            if item.parent_call_id.is_none()
                && matches!(item.body, ItemBody::UserMessage { .. }) =>
        {
            Some((event.by.is_some(), item.agent_message.as_ref()))
        }
        _ => None,
    });
    let mut sent = prompts.filter(|(by, message)| *by || message.is_some());
    sent.next().and_then(|(_, message)| message)
}

/// The prompt or turn that `message` goes on with, when it is a [`resume`].
pub(crate) fn resumed(message: &AgentMessage) -> Option<&str> {
    message.message_id.strip_prefix(ID)
}

/// The [`TOOL`] call's input, for the resume of `of`, and its result's text.
pub(crate) fn marker(of: &str) -> (Value, &'static str) {
    (json!({ "resumes": of }), SAYS)
}

/// The prompt or turn that `item` says was set aside, when it says so.
pub(crate) fn set_aside(item: &Item) -> Option<&str> {
    match &item.body {
        ItemBody::ToolCall { name, input } if name == TOOL && item.parent_call_id.is_none() => {
            input.get("resumes").and_then(Value::as_str)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_gets_longer_each_time_one_was_cut_short_before_it_did_anything() {
        assert_eq!(patience(false, 0), Duration::from_secs(5));
        assert_eq!(patience(true, 0), Duration::from_secs(10));
        assert_eq!(patience(true, 2), Duration::from_secs(40));
        // Longer than any compaction, and no longer than that.
        assert_eq!(patience(true, 9), Duration::from_secs(160));
    }

    #[test]
    fn what_herder_queues_itself_has_the_authority_of_what_came_before_it() {
        let event = |by: Option<&str>, agent_message| Event {
            session_id: SessionId::new("agent"),
            seq: 1,
            at: herder_protocol::Timestamp::now(),
            by: by.map(herder_protocol::UserId::new),
            body: EventBody::ItemAdded {
                item: Item {
                    agent_message,
                    follow_up: None,
                    parent_call_id: None,
                    id: herder_protocol::ItemId::new("p"),
                    turn_id: TurnId::new("t"),
                    body: ItemBody::UserMessage {
                        text: "Go on.".into(),
                        attachments: Vec::new(),
                        artifact_comments: Vec::new(),
                    },
                },
            },
        };
        let message = AgentMessage {
            sender_session_id: SessionId::new("other"),
            message_id: "m".into(),
            hop_count: 7,
            permission_ceiling: PermissionMode::Ask,
            note: None,
        };
        // Another session's message, then the prompt that goes on with it after a restart.
        let events = [event(None, Some(message.clone())), event(None, None)];
        assert_eq!(sent_by(&events), Some(&message));
        let events = [event(None, Some(message)), event(Some("alice"), None)];
        assert_eq!(sent_by(&events), None);
    }

    #[test]
    fn a_resume_names_the_work_and_whose_it_was() {
        let (message, told) = resume(&SessionId::new("agent"), "p1", Some("Fix it."), true, None);
        assert_eq!(resumed(&message), Some("p1"));
        assert!(told.ends_with("which your person wrote: Fix it."), "{told}");
        assert_eq!(message.permission_ceiling, PermissionMode::FullAccess);

        // Another agent's message: the resume carries no more authority than it did.
        let from = AgentMessage {
            hop_count: 7,
            permission_ceiling: PermissionMode::Ask,
            ..message
        };
        let agent = SessionId::new("agent");
        let (message, told) = resume(&agent, "p2", Some("CI is red."), false, Some(&from));
        assert!(told.ends_with("not from your person: CI is red."), "{told}");
        assert_eq!(
            (message.hop_count, message.permission_ceiling),
            (7, PermissionMode::Ask)
        );
    }
}
