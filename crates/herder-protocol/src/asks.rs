//! The person's pending asks: every open question or approval request of a session that waits
//! for a person (`docs/specs/asks.md`, One list of the person's asks).
//!
//! A hub keeps one list, built from the journals as they replicate, and sends each client the
//! asks its person may answer with [`crate::ServerMessage::PendingAsks`]: when it connects, and
//! again each time the list changes for that person. A client answers one with
//! [`crate::CommandBody::AnswerAsk`], which the hub forwards to the session's host.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    ApprovalId, EscalationReason, HostId, LedgerEntryId, ProjectId, QuestionId, SecretRequest,
    SecretStoreRequest, SessionId, Timestamp,
};

/// An open question or approval request of a session that waits for a person, with what a
/// card needs to show and answer it without opening the session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PendingAsk {
    /// The machine the session runs on.
    pub host_id: HostId,
    /// The session that asks.
    pub session_id: SessionId,
    /// The session's primary; absent for a primary session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<SessionId>,
    /// The project the session works on.
    pub project_id: ProjectId,
    /// The session's title, else its task; absent when it has neither.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The person's ledger task whose sessions include the session or its primary; absent
    /// when none does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_id: Option<LedgerEntryId>,
    /// What the session asks.
    pub request: AskRequest,
    /// Why the request went to the person rather than the session's primary; absent when it
    /// followed the default route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<EscalationReason>,
    /// When the session asked.
    #[schemars(with = "crate::TimestampSchema")]
    pub asked_at: Timestamp,
}

/// What a [`PendingAsk`] asks, as the session's journal has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AskRequest {
    /// An approval request, as [`crate::EventBody::ApprovalRequested`] has it; answered with
    /// [`crate::SessionAnswerBody::Approval`].
    Approval {
        /// The request, answered by this id.
        approval_id: ApprovalId,
        /// One-line description of what the agent wants to do.
        summary: String,
        /// For an agent's `store_secret`, what to store. `answer_ask` may only deny it: the
        /// value goes through the session's own secret sheet.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        secret: Option<SecretStoreRequest>,
        /// For an agent's `request_secret`, the secret it asks the person to supply.
        /// `answer_ask` may only decline it: the value goes through the session's own secret
        /// sheet.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        secret_request: Option<SecretRequest>,
    },
    /// A question, as [`crate::EventBody::QuestionAsked`] has it; answered with
    /// [`crate::SessionAnswerBody::Question`].
    Question {
        /// The question, answered by this id.
        question_id: QuestionId,
        /// The question, as Markdown.
        text: String,
        /// Answers to pick from; empty for a free-text answer.
        choices: Vec<String>,
        /// Whether several choices may be picked, answered with `choices`.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        multi_select: bool,
    },
}
