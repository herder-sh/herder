//! Replies that quote what they answer, in a personal agent's chat (`docs/specs/personal-agent.md`,
//! Decided in #1782): the agent's `reply` tool, which journals its message in its running turn
//! answering a message of its person's, and a person's prompt sent as a reply to a message of
//! the chat ([`SessionManager::reply_of`]).
//!
//! A quote is always the daemon's: the words asked for when the message holds them, else the
//! start of the message's first line, at most [`MAX_REPLY_QUOTE_CHARS`] characters.

use herder_protocol::{
    CommandResult, ErrorCode as WireCode, ErrorInfo, EventBody, Item, ItemBody, ItemId,
    LedgerEntryId, MAX_REPLY_QUOTE_CHARS, PersonalAgentCommandBody, PromptId, ReplyTo, SessionId,
};
use herder_tasktools::{ErrorCode, ReplyInput, ReplyOutput, ToolError};

use super::SessionManager;
use super::actor::{Reply, Request};
use super::tasks::tool_error;
use crate::bots::memory::looks_secret;

impl SessionManager {
    /// `reply`, from `caller`'s agent: its message, journaled in its running turn, answering
    /// the message of its person's the input names, with the quote herder keeps.
    pub(super) async fn reply(
        &self,
        caller: SessionId,
        input: ReplyInput,
    ) -> Result<ReplyOutput, ToolError> {
        let (_, person) = self.agent_person(&caller).await?;
        let text = input.text.trim().to_owned();
        if text.is_empty() {
            return Err(invalid("`text` is what you say, and cannot be empty"));
        }
        if looks_secret(&text) {
            return Err(ToolError::new(
                ErrorCode::NotAllowed,
                "that looks like a secret, a login code or a token, which never goes in a \
                 message: point to the hub secret instead",
            ));
        }
        let ledger = || async {
            match self
                .agent_command(&caller, &person, PersonalAgentCommandBody::ListLedger)
                .await
                .map_err(tool_error)?
            {
                CommandResult::Ledger { entries } => Ok(entries),
                _ => Err(ToolError::new(
                    ErrorCode::Internal,
                    "the hub answered `list_ledger` with something else",
                )),
            }
        };
        let (message, task) = match (input.task, input.message) {
            (Some(_), Some(_)) => {
                return Err(invalid(
                    "give the `task` or the `message` it answers, not both",
                ));
            }
            (Some(task), None) => {
                let entries = ledger().await?;
                let entry = entries
                    .iter()
                    .find(|entry| entry.entry_id == task)
                    .ok_or_else(|| {
                        ToolError::new(
                            ErrorCode::NotFound,
                            format!("your ledger has no task {task}; `ledger` `list` shows it"),
                        )
                    })?;
                let message = entry.spec.from.first().cloned().ok_or_else(|| {
                    ToolError::new(
                        ErrorCode::NotFound,
                        format!(
                            "task {task} came from no message of your person's (its `from` is \
                             empty), so there is nothing to quote: say it as a plain message"
                        ),
                    )
                })?;
                (message, Some(task))
            }
            (None, Some(message)) => (message, None),
            (None, None) => {
                let message = self.answering(&caller).await.ok_or_else(|| {
                    invalid(
                        "no message of your person's is being answered in this turn: name the \
                         `task` or the `message` it answers",
                    )
                })?;
                (message, None)
            }
        };
        let item_id = ItemId::new(message.as_str());
        let Some(said) = self.persons_message(&caller, &item_id).await else {
            return Err(ToolError::new(
                ErrorCode::NotFound,
                format!(
                    "no message {message} of your person's is in this conversation: reply to one \
                     of theirs here, or say it as a plain message"
                ),
            ));
        };
        // A reply to a message that made one task is about that task.
        let task = match task {
            Some(task) => Some(task),
            None => only_task(&ledger().await.unwrap_or_default(), &message),
        };
        let quote = quote(&said, input.quote.as_deref());
        let reply_to = ReplyTo {
            item_id: item_id.clone(),
            quote: Some(quote.clone()).filter(|quote| !quote.is_empty()),
            task,
        };
        let id = ItemId::new(ulid::Ulid::generate().to_string());
        self.send(
            caller,
            None,
            Request::Reply {
                item_id: id.clone(),
                text,
                reply_to,
            },
        )
        .await
        .map_err(tool_error)?;
        Ok(ReplyOutput {
            item_id: id,
            message,
            quote,
        })
    }

    /// The text of `item_id` in `session`'s journal when it is a message its person wrote.
    async fn persons_message(&self, session: &SessionId, item_id: &ItemId) -> Option<String> {
        let (typed, item) = self.find_item(session, item_id).await?;
        match item.body {
            ItemBody::UserMessage { text, .. }
                if typed && item.agent_message.is_none() && item.follow_up.is_none() =>
            {
                Some(text)
            }
            _ => None,
        }
    }

    /// The item `item_id` of `session`'s main conversation, and whether someone wrote it (its
    /// event has a `by`).
    async fn find_item(&self, session: &SessionId, item_id: &ItemId) -> Option<(bool, Item)> {
        self.latest(session, |event| match event.body {
            EventBody::ItemAdded { item } if item.id == *item_id => Some(
                item.parent_call_id
                    .is_none()
                    .then_some((event.by.is_some(), item)),
            ),
            _ => None,
        })
        .await?
    }

    /// What a prompt to `session` sent as a reply to `asked` answers: a message of the
    /// session's main conversation, an agent's or one its person wrote, with the quote the
    /// daemon keeps and the line that tells the agent. Refused with `not_found` for any other.
    pub(super) async fn reply_of(
        &self,
        session: &SessionId,
        asked: ReplyTo,
    ) -> Result<Reply, ErrorInfo> {
        let not_found = || ErrorInfo {
            code: WireCode::NotFound,
            message: format!(
                "the session has no message {} to reply to",
                asked.item_id.as_str()
            ),
        };
        let (typed, item) = self
            .find_item(session, &asked.item_id)
            .await
            .ok_or_else(not_found)?;
        let (text, whose, task) = match item.body {
            ItemBody::AssistantMessage { text } => (
                text,
                "your message",
                item.reply_to.and_then(|reply_to| reply_to.task),
            ),
            ItemBody::UserMessage { text, .. }
                if typed && item.agent_message.is_none() && item.follow_up.is_none() =>
            {
                (text, "my message", None)
            }
            _ => return Err(not_found()),
        };
        let quote = quote(&text, asked.quote.as_deref());
        Ok(Reply {
            line: format!("(Replying to {whose}: \"{quote}\")"),
            to: ReplyTo {
                item_id: asked.item_id,
                quote: Some(quote).filter(|quote| !quote.is_empty()),
                task,
            },
        })
    }
}

/// The only task of `entries` that came from `message`, if just one did.
fn only_task(
    entries: &[herder_protocol::LedgerEntry],
    message: &PromptId,
) -> Option<LedgerEntryId> {
    let mut from = entries
        .iter()
        .filter(|entry| entry.spec.from.contains(message));
    match (from.next(), from.next()) {
        (Some(entry), None) => Some(entry.entry_id.clone()),
        _ => None,
    }
}

/// The quote of `message` a reply carries: `asked`, on one line, when the message holds it,
/// else the start of the message's first line; at most [`MAX_REPLY_QUOTE_CHARS`] characters,
/// cut at a word.
pub(crate) fn quote(message: &str, asked: Option<&str>) -> String {
    let flat = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some(asked) = asked.map(flat).filter(|asked| !asked.is_empty())
        && flat(message).contains(&asked)
    {
        return cap(&asked);
    }
    let first = message
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    cap(&flat(first))
}

/// `text`, cut at a word to at most [`MAX_REPLY_QUOTE_CHARS`] characters with its ellipsis.
fn cap(text: &str) -> String {
    if text.chars().count() <= MAX_REPLY_QUOTE_CHARS {
        return text.to_owned();
    }
    let cut: String = text.chars().take(MAX_REPLY_QUOTE_CHARS - 1).collect();
    let cut = match cut.rfind(' ') {
        Some(at) if at > 0 => &cut[..at],
        _ => cut.as_str(),
    };
    format!("{}…", cut.trim_end())
}

fn invalid(message: &str) -> ToolError {
    ToolError::new(ErrorCode::InvalidArguments, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quote_is_kept_only_when_the_message_holds_it() {
        let message = "Three things:\n- check why invites land in spam\n- upgrade Stripe to v15";
        assert_eq!(
            quote(message, Some(" upgrade  Stripe to v15 ")),
            "upgrade Stripe to v15"
        );
        // Words across a line break are still the message's.
        assert_eq!(
            quote(message, Some("spam - upgrade")),
            "spam - upgrade",
            "whitespace is read as one space"
        );
        // Not in it, or nothing asked: the start of its first line.
        assert_eq!(quote(message, Some("downgrade Stripe")), "Three things:");
        assert_eq!(quote(message, None), "Three things:");
        assert_eq!(quote("\n\n  Hi there  \nmore", Some("")), "Hi there");
        assert_eq!(quote("", None), "");
    }

    #[test]
    fn a_long_quote_is_cut_at_a_word() {
        let long = "word ".repeat(100);
        let cut = quote(&long, None);
        assert!(cut.chars().count() <= MAX_REPLY_QUOTE_CHARS, "{cut}");
        assert!(cut.ends_with("word…"), "{cut}");
        let one = "x".repeat(300);
        assert_eq!(quote(&one, None).chars().count(), MAX_REPLY_QUOTE_CHARS);
    }
}
