//! Where each comment on a session's artifacts stands, derived from the session's journal
//! the same way in every app (`docs/specs/artifact-comments.md`). Drafts are the app's own;
//! only sent comments are in the journal.

use herder_protocol::{
    ArtifactComment, ArtifactCommentReply, ArtifactVersionId, Event, EventBody, ItemBody,
    Timestamp, UserId,
};

/// Where a sent comment stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArtifactCommentStatus {
    /// Sent, and the agent published no version of its artifact since.
    Sent,
    /// The agent's latest reply to it, with a version published since, says that version
    /// changed the part it is about.
    Addressed,
    /// The agent published a version since and either replied that it did not change that
    /// part or did not mention the comment.
    Open,
    /// A person resolved it, and nobody reopened it since.
    Resolved,
}

/// A comment a prompt of the session sent, and where it stands.
#[derive(Clone, Debug, PartialEq)]
pub struct ArtifactCommentState {
    /// The comment, as sent.
    pub comment: ArtifactComment,
    /// The user who sent it.
    pub sent_by: Option<UserId>,
    /// When its prompt reached the agent.
    pub sent_at: Timestamp,
    /// Where it stands.
    pub status: ArtifactCommentStatus,
    /// The agent's latest reply to it, in a version published since it was sent.
    pub reply: Option<ArtifactCommentReply>,
    /// The version that reply came with.
    pub replied_in: Option<ArtifactVersionId>,
    /// The latest version of its artifact a person published since it was sent, whose
    /// change to the anchored part the app shows as "Changed by you in vN"; that never
    /// resolves it.
    pub edited_in: Option<ArtifactVersionId>,
}

/// Every comment `events`, a session's journal in seq order, sent on its artifacts, in the
/// order first sent, once each, with where each stands.
pub fn artifact_comment_states(events: &[Event]) -> Vec<ArtifactCommentState> {
    /// A state as folded so far: whether the agent published a version of its artifact
    /// since, and whether the latest `artifact_comment_resolved` resolved it.
    struct Folded {
        state: ArtifactCommentState,
        versioned: bool,
        resolved: bool,
    }
    let mut folded: Vec<Folded> = Vec::new();
    for event in events {
        match &event.body {
            EventBody::ItemAdded { item } if item.parent_call_id.is_none() => {
                if let ItemBody::UserMessage {
                    artifact_comments, ..
                } = &item.body
                {
                    // A moved session reruns its open prompt: a comment seen already is
                    // the same comment.
                    let fresh: Vec<&ArtifactComment> = artifact_comments
                        .iter()
                        .filter(|comment| {
                            !folded
                                .iter()
                                .any(|seen| seen.state.comment.comment_id == comment.comment_id)
                        })
                        .collect();
                    folded.extend(fresh.into_iter().map(|comment| Folded {
                        state: ArtifactCommentState {
                            comment: comment.clone(),
                            sent_by: event.by.clone(),
                            sent_at: event.at,
                            status: ArtifactCommentStatus::Sent,
                            reply: None,
                            replied_in: None,
                            edited_in: None,
                        },
                        versioned: false,
                        resolved: false,
                    }));
                }
            }
            EventBody::ArtifactPublished {
                version: Some(version),
                comment_replies,
                ..
            } => {
                for folded in folded
                    .iter_mut()
                    .filter(|folded| folded.state.comment.artifact_id == version.artifact_id)
                {
                    let state = &mut folded.state;
                    if event.by.is_some() {
                        state.edited_in = Some(version.version_id.clone());
                        continue;
                    }
                    folded.versioned = true;
                    if let Some(reply) = comment_replies
                        .iter()
                        .find(|reply| reply.comment_id == state.comment.comment_id)
                    {
                        state.reply = Some(reply.clone());
                        state.replied_in = Some(version.version_id.clone());
                    }
                }
            }
            EventBody::ArtifactCommentResolved {
                comment_id,
                resolved,
                ..
            } => {
                for folded in folded
                    .iter_mut()
                    .filter(|folded| folded.state.comment.comment_id == *comment_id)
                {
                    folded.resolved = *resolved;
                }
            }
            _ => {}
        }
    }
    folded
        .into_iter()
        .map(|folded| {
            let mut state = folded.state;
            state.status = match (&state.reply, folded.versioned) {
                _ if folded.resolved => ArtifactCommentStatus::Resolved,
                (_, false) => ArtifactCommentStatus::Sent,
                (Some(reply), true) if reply.changed => ArtifactCommentStatus::Addressed,
                (_, true) => ArtifactCommentStatus::Open,
            };
            state
        })
        .collect()
}

#[cfg(test)]
mod tests;
