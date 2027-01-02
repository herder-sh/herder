//! Comments on a session's artifacts, and people's own edits of them (spec
//! `docs/specs/artifact-comments.md`).
//!
//! - A prompt's `artifact_comments` are checked when it is sent, journaled on its
//!   `user_message`, and rendered into the text the agent gets when it is delivered
//!   ([`render`]), so every CLI sees them.
//! - The agent answers them in its `publish` call's `comments`, by the `c1` labels the prompt
//!   showed or by their full ids; [`replies`] keeps those that name a comment sent on that
//!   artifact in this session, and drops any other id, so a client never sees a reply to a
//!   comment it does not know.
//! - `resolve_artifact_comment` journals `artifact_comment_resolved`.
//! - `publish_artifact_version` publishes a person's edit as the artifact's next version,
//!   under the same head check as the agent's. The next prompt the agent gets starts with a
//!   unified diff of every such edit since its last prompt ([`edits`]), read from the journal
//!   when the prompt is delivered, so a restart loses none; a retry of that prompt tells them
//!   again.

use std::collections::HashMap;

use herder_protocol::{
    ArtifactAnchor, ArtifactComment, ArtifactCommentId, ArtifactCommentReply, ArtifactId,
    ArtifactVersion, ArtifactVersionId, Attachment, AttachmentId, CommandResult, ErrorCode,
    ErrorInfo, Event, EventBody, FILE_MEDIA_TYPE, ItemBody, MAX_ARTIFACT_COMMENT_NOTE_BYTES,
    MAX_ARTIFACT_COMMENTS, PromptFile, PromptId, SessionId, UserId,
};
use herder_tasktools::PublishComment;

use super::{SessionManager, attachments, error, internal};

/// Most bytes of the diffs of people's edits the agent gets with one prompt.
pub(super) const MAX_EDIT_DIFF_BYTES: usize = 16 * 1024;

/// A version of an artifact the session published, as its journal has it.
#[derive(Clone, Debug)]
pub(super) struct Published {
    pub(super) version: ArtifactVersion,
    pub(super) title: String,
    pub(super) attachment: Attachment,
    /// Its place among the session's versions of the artifact, from 1.
    pub(super) number: usize,
}

/// Every versioned artifact `events` published, each with its versions oldest first.
pub(super) fn published(events: &[Event]) -> HashMap<ArtifactId, Vec<Published>> {
    let mut artifacts: HashMap<ArtifactId, Vec<Published>> = HashMap::new();
    for event in events {
        if let EventBody::ArtifactPublished {
            title,
            attachment,
            version: Some(version),
            ..
        } = &event.body
        {
            let versions = artifacts.entry(version.artifact_id.clone()).or_default();
            versions.push(Published {
                version: version.clone(),
                title: title.clone(),
                attachment: attachment.clone(),
                number: versions.len() + 1,
            });
        }
    }
    artifacts
}

fn version_of<'a>(
    artifacts: &'a HashMap<ArtifactId, Vec<Published>>,
    artifact: &ArtifactId,
    version: &ArtifactVersionId,
) -> Option<&'a Published> {
    artifacts
        .get(artifact)?
        .iter()
        .find(|published| published.version.version_id == *version)
}

/// Refuses `comments`, sent with `images` images, unless each is within its limits and on a
/// version of an artifact `events` published, and no two share an id.
pub(super) fn check(
    events: &[Event],
    comments: &[ArtifactComment],
    images: usize,
) -> Result<(), ErrorInfo> {
    let bad = |message: String| error(ErrorCode::BadRequest, message);
    if comments.len() > MAX_ARTIFACT_COMMENTS {
        return Err(bad(format!(
            "a prompt carries at most {MAX_ARTIFACT_COMMENTS} comments"
        )));
    }
    let artifacts = published(events);
    let mut ids = std::collections::HashSet::new();
    for comment in comments {
        comment.check(images).map_err(bad)?;
        if !ids.insert(&comment.comment_id) {
            return Err(bad(format!(
                "two comments have the id {}",
                comment.comment_id
            )));
        }
        if version_of(&artifacts, &comment.artifact_id, &comment.version_id).is_none() {
            return Err(bad(format!(
                "version {} of artifact {} is not one this session published",
                comment.version_id, comment.artifact_id
            )));
        }
    }
    Ok(())
}

/// The bytes of a session's kept attachments, for the line numbers of text comments and the
/// diffs of edits.
pub(super) type Sources = HashMap<AttachmentId, Vec<u8>>;

/// The attachments whose bytes [`render`] and [`edits`] read, for `comments` and `edits`.
pub(super) fn sources_needed(
    events: &[Event],
    comments: &[ArtifactComment],
    edits: &[Published],
) -> Vec<Attachment> {
    let artifacts = published(events);
    let mut needed = Vec::new();
    for comment in comments {
        if matches!(comment.anchor, ArtifactAnchor::Text { start: Some(_), .. })
            && let Some(published) =
                version_of(&artifacts, &comment.artifact_id, &comment.version_id)
        {
            needed.push(published.attachment.clone());
        }
    }
    for edit in edits {
        needed.push(edit.attachment.clone());
        if let Some(base) = edit
            .version
            .base_version_id
            .as_ref()
            .and_then(|base| version_of(&artifacts, &edit.version.artifact_id, base))
        {
            needed.push(base.attachment.clone());
        }
    }
    needed
}

/// `comments` as the agent reads them: one header per artifact, then a `[cN]` line per
/// comment, numbered by its place in the prompt, with its anchor and, indented, its body.
pub(super) fn render(events: &[Event], comments: &[ArtifactComment], sources: &Sources) -> String {
    let artifacts = published(events);
    let mut order: Vec<&ArtifactId> = Vec::new();
    for comment in comments {
        if !order.contains(&&comment.artifact_id) {
            order.push(&comment.artifact_id);
        }
    }
    let mut blocks = Vec::new();
    for artifact in order {
        let on: Vec<(usize, &ArtifactComment)> = comments
            .iter()
            .enumerate()
            .filter(|(_, comment)| comment.artifact_id == *artifact)
            .collect();
        // The header names the newest version commented on; a comment on an older one says so.
        let newest = on
            .iter()
            .filter_map(|(_, comment)| {
                version_of(&artifacts, &comment.artifact_id, &comment.version_id)
            })
            .max_by_key(|published| published.number);
        let (title, number) = newest.map_or(("an artifact", 0), |published| {
            (published.title.as_str(), published.number)
        });
        let count = match on.len() {
            1 => "1 comment".to_owned(),
            n => format!("{n} comments"),
        };
        let mut block = format!(
            "{count} on the artifact “{title}” ({artifact}, version {number}).\n\
             Revise those parts, then publish the next version with `artifact` and, in\n\
             `comments`, say for each id whether you changed it and how.\n"
        );
        for (index, comment) in on {
            let version = version_of(&artifacts, &comment.artifact_id, &comment.version_id);
            let mut anchor = anchor_line(comment, version, sources);
            if let Some(version) = version.filter(|version| version.number != number) {
                anchor.push_str(&format!(" (on version {})", version.number));
            }
            block.push_str(&format!("\n[c{}] {anchor}\n", index + 1));
            for line in comment.body.lines() {
                block.push_str(&format!("     {line}\n"));
            }
        }
        blocks.push(block);
    }
    blocks.join("\n")
}

/// Percent of a fraction, rounded.
fn percent(fraction: f64) -> String {
    format!("{}%", (fraction * 100.0).round())
}

/// Text on one line, for an anchor.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn anchor_line(
    comment: &ArtifactComment,
    version: Option<&Published>,
    sources: &Sources,
) -> String {
    match &comment.anchor {
        ArtifactAnchor::Text { quote, start, .. } => {
            let line = start.zip(version).and_then(|(start, version)| {
                let source = sources.get(&version.attachment.attachment_id)?;
                let before = source.get(..usize::try_from(start).ok()?)?;
                Some(before.iter().filter(|byte| **byte == b'\n').count() + 1)
            });
            let mut anchor = format!("text: “{}”", one_line(quote));
            if let Some(line) = line {
                anchor.push_str(&format!(" (line {line})"));
            }
            anchor
        }
        ArtifactAnchor::Region { x, y, w, h, t } => {
            let of = version
                .and_then(|version| version.attachment.name.clone())
                .or_else(|| version.map(|version| version.title.clone()))
                .unwrap_or_else(|| "the picture".to_owned());
            let mut anchor = if *w == 0.0 && *h == 0.0 {
                format!("point at {}, {} of {of}", percent(*x), percent(*y))
            } else {
                format!(
                    "region {} × {} at {}, {} of {of}",
                    percent(*w),
                    percent(*h),
                    percent(*x),
                    percent(*y)
                )
            };
            if let Some(t) = t {
                anchor.push_str(&format!(", at {t:.1} s"));
            }
            if let Some(crop) = comment.crop {
                anchor.push_str(&format!(
                    " (crop attached as image {})",
                    u32::from(crop) + 1
                ));
            }
            anchor
        }
        ArtifactAnchor::Element { selector, text, .. } => {
            let path = selector
                .split('>')
                .map(str::trim)
                .collect::<Vec<_>>()
                .join(" › ");
            if text.trim().is_empty() {
                format!("element {path}")
            } else {
                format!("element {path}, “{}”", one_line(text))
            }
        }
        ArtifactAnchor::Whole => "the whole artifact".to_owned(),
        ArtifactAnchor::Unknown => "a part this herder cannot describe".to_owned(),
    }
}

/// The seq of the agent's last prompt in `events`: the latest `user_message` of the main
/// conversation other than `prompt_id`'s, whose retry it may be; 0 for none.
pub(super) fn last_prompt(events: &[Event], prompt_id: &PromptId) -> u64 {
    events
        .iter()
        .rev()
        .find(|event| match &event.body {
            EventBody::ItemAdded { item } => {
                item.parent_call_id.is_none()
                    && matches!(item.body, ItemBody::UserMessage { .. })
                    && item.id.as_str() != prompt_id.as_str()
            }
            _ => false,
        })
        .map_or(0, |event| event.seq)
}

/// The versions people published in `events` after the seq `since`.
pub(super) fn edits(events: &[Event], since: u64) -> Vec<Published> {
    let artifacts = published(events);
    events
        .iter()
        .filter(|event| event.seq > since)
        .filter_map(|event| match &event.body {
            EventBody::ArtifactPublished {
                version: Some(version),
                ..
            } if event.by.is_some() => {
                version_of(&artifacts, &version.artifact_id, &version.version_id).cloned()
            }
            _ => None,
        })
        .collect()
}

/// What the agent is told of `edits`: per edit, "You edited …: version N → M" and a unified
/// diff from the version it was made on, all the diffs together cut at
/// [`MAX_EDIT_DIFF_BYTES`] with a note.
pub(super) fn render_edits(events: &[Event], edits: &[Published], sources: &Sources) -> String {
    let artifacts = published(events);
    let mut budget = MAX_EDIT_DIFF_BYTES;
    let mut out = Vec::new();
    for edit in edits {
        let base = edit
            .version
            .base_version_id
            .as_ref()
            .and_then(|base| version_of(&artifacts, &edit.version.artifact_id, base));
        let from = base.map_or_else(|| "?".to_owned(), |base| base.number.to_string());
        let mut block = format!(
            "You edited “{}”: version {from} → {}\n",
            edit.title, edit.number
        );
        let old = base
            .and_then(|base| sources.get(&base.attachment.attachment_id))
            .map(|bytes| std::str::from_utf8(bytes));
        let new = sources
            .get(&edit.attachment.attachment_id)
            .map(|bytes| std::str::from_utf8(bytes));
        match (old, new) {
            (Some(Ok(old)), Some(Ok(new))) => {
                let name = edit.attachment.name.as_deref().unwrap_or("artifact");
                let diff = similar::TextDiff::from_lines(old, new)
                    .unified_diff()
                    .context_radius(3)
                    .header(
                        &format!("{name} (version {from})"),
                        &format!("{name} (version {})", edit.number),
                    )
                    .to_string();
                let (diff, cut) = cut_at_line(&diff, budget);
                budget -= diff.len();
                block.push_str("```diff\n");
                block.push_str(diff);
                if !diff.ends_with('\n') && !diff.is_empty() {
                    block.push('\n');
                }
                block.push_str("```\n");
                if cut {
                    block.push_str(&format!(
                        "(The diff is cut at {} KB; the whole of version {} is the artifact's \
                         latest.)\n",
                        MAX_EDIT_DIFF_BYTES / 1024,
                        edit.number
                    ));
                }
            }
            (Some(_), Some(_)) => block.push_str("(It is not a text file, so there is no diff.)\n"),
            _ => block
                .push_str("(Its earlier version is not on this machine, so there is no diff.)\n"),
        }
        out.push(block);
    }
    out.join("\n")
}

/// The start of `text` at most `budget` bytes long, ending at a line's end when it is cut;
/// and whether it was.
fn cut_at_line(text: &str, budget: usize) -> (&str, bool) {
    if text.len() <= budget {
        return (text, false);
    }
    let mut end = budget;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let end = text[..end].rfind('\n').map_or(0, |at| at + 1);
    (&text[..end], true)
}

/// The text the agent gets for a prompt: what people's `edits` changed, then its
/// `comments`, then `text`.
pub(super) fn compose(edits: String, comments: String, text: &str) -> String {
    [edits.as_str(), comments.as_str(), text]
        .into_iter()
        .map(str::trim_end)
        .filter(|part| !part.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The comments sent on `artifact` in `events`, in the order sent, each with its place in its
/// prompt's `artifact_comments`.
fn sent_on<'a>(
    events: &'a [Event],
    artifact: &ArtifactId,
) -> Vec<Vec<(usize, &'a ArtifactComment)>> {
    events
        .iter()
        .filter_map(|event| match &event.body {
            EventBody::ItemAdded { item } => match &item.body {
                ItemBody::UserMessage {
                    artifact_comments, ..
                } if item.parent_call_id.is_none() => Some(
                    artifact_comments
                        .iter()
                        .enumerate()
                        .filter(|(_, comment)| comment.artifact_id == *artifact)
                        .collect::<Vec<_>>(),
                ),
                _ => None,
            },
            _ => None,
        })
        .filter(|prompt| !prompt.is_empty())
        .collect()
}

/// The agent's `answers` as `comment_replies` of a version of `artifact`: an answer names a
/// comment sent on that artifact in this session by its full id, or by the `cN` label of the
/// latest prompt that sent comments on it. Answers naming no such comment are dropped, and a
/// later answer to the same comment replaces an earlier one.
pub(super) fn replies(
    events: &[Event],
    artifact: &ArtifactId,
    answers: Vec<PublishComment>,
) -> Vec<ArtifactCommentReply> {
    let prompts = sent_on(events, artifact);
    let latest = prompts.last();
    let mut out: Vec<ArtifactCommentReply> = Vec::new();
    for answer in answers {
        let id = answer.id.trim();
        let by_id = prompts
            .iter()
            .flatten()
            .find(|(_, comment)| comment.comment_id.as_str() == id);
        let by_label = || {
            let place: usize = id.strip_prefix(['c', 'C'])?.parse().ok()?;
            latest?.iter().find(|(index, _)| index + 1 == place)
        };
        let Some((_, comment)) = by_id.or_else(by_label) else {
            continue;
        };
        let mut note = answer.note.trim().to_owned();
        if note.len() > MAX_ARTIFACT_COMMENT_NOTE_BYTES {
            let mut end = MAX_ARTIFACT_COMMENT_NOTE_BYTES;
            while !note.is_char_boundary(end) {
                end -= 1;
            }
            note.truncate(end);
        }
        out.retain(|reply| reply.comment_id != comment.comment_id);
        out.push(ArtifactCommentReply {
            comment_id: comment.comment_id.clone(),
            changed: answer.changed,
            note,
        });
    }
    out
}

/// The artifact the comment `comment_id` is on, when a prompt in `events` sent it.
fn commented(events: &[Event], comment_id: &ArtifactCommentId) -> Option<ArtifactId> {
    events.iter().find_map(|event| match &event.body {
        EventBody::ItemAdded { item } => match &item.body {
            ItemBody::UserMessage {
                artifact_comments, ..
            } => artifact_comments
                .iter()
                .find(|comment| comment.comment_id == *comment_id)
                .map(|comment| comment.artifact_id.clone()),
            _ => None,
        },
        _ => None,
    })
}

impl SessionManager {
    /// Checks a prompt's `comments`, sent to `session_id` with `images` images.
    pub(super) async fn check_comments(
        &self,
        session_id: &SessionId,
        comments: &[ArtifactComment],
        images: usize,
    ) -> Result<(), ErrorInfo> {
        if comments.is_empty() {
            return Ok(());
        }
        let events = self
            .inner
            .journal
            .all(session_id.clone())
            .await
            .map_err(internal)?;
        check(&events, comments, images)
    }

    /// `resolve_artifact_comment` from `by`.
    pub(super) async fn resolve_comment(
        &self,
        by: UserId,
        session_id: SessionId,
        comment_id: ArtifactCommentId,
        resolved: bool,
    ) -> Result<CommandResult, ErrorInfo> {
        self.writable(&session_id).await?;
        let events = self
            .inner
            .journal
            .all(session_id.clone())
            .await
            .map_err(internal)?;
        let artifact_id = commented(&events, &comment_id).ok_or_else(|| {
            error(
                ErrorCode::NotFound,
                format!("no prompt of session {session_id} sent the comment {comment_id}"),
            )
        })?;
        let body = EventBody::ArtifactCommentResolved {
            comment_id,
            artifact_id,
            resolved,
        };
        self.inner
            .journal
            .record(session_id, Some(by), body)
            .await
            .map_err(internal)?;
        Ok(CommandResult::Applied)
    }

    /// `publish_artifact_version` from `by`: `file` as the next version of `artifact_id`,
    /// which `session_id` published, made on `base_version_id`.
    pub(super) async fn publish_edit(
        &self,
        by: UserId,
        session_id: SessionId,
        artifact_id: ArtifactId,
        base_version_id: ArtifactVersionId,
        file: PromptFile,
    ) -> Result<CommandResult, ErrorInfo> {
        self.writable(&session_id).await?;
        attachments::validate(&[], std::slice::from_ref(&file))?;
        let events = self
            .inner
            .journal
            .all(session_id.clone())
            .await
            .map_err(internal)?;
        let artifacts = published(&events);
        let head = artifacts
            .get(&artifact_id)
            .and_then(|versions| versions.last())
            .ok_or_else(|| {
                error(
                    ErrorCode::NotFound,
                    format!("session {session_id} published no artifact {artifact_id}"),
                )
            })?;
        let conflict = || {
            error(
                ErrorCode::Conflict,
                "the artifact has a newer version than the one edited: reload it and edit that",
            )
        };
        if head.version.version_id != base_version_id {
            return Err(conflict());
        }
        let title = head.title.clone();
        let data = crate::artifact_web::prepare_file(&file.name, file.data.0)
            .map_err(|why| error(ErrorCode::BadRequest, why))?;
        if data.len() > super::publish::MAX_ARTIFACT_BYTES {
            return Err(error(
                ErrorCode::BadRequest,
                format!(
                    "an artifact may have at most {} bytes",
                    super::publish::MAX_ARTIFACT_BYTES
                ),
            ));
        }
        let data = herder_protocol::Bytes(data);
        let attachment = Attachment {
            attachment_id: AttachmentId::new(ulid::Ulid::generate().to_string()),
            media_type: FILE_MEDIA_TYPE.to_owned(),
            size: data.0.len() as u64,
            name: Some(file.name),
        };
        let version = ArtifactVersion {
            artifact_id,
            version_id: ArtifactVersionId::new(ulid::Ulid::generate().to_string()),
            base_version_id: Some(base_version_id),
        };
        let published = self
            .hub_publications()
            .publish_version(
                version.clone(),
                title.clone(),
                herder_protocol::AttachmentData {
                    session_id: session_id.clone(),
                    attachment: attachment.clone(),
                    data: data.clone(),
                },
                None,
            )
            .await;
        use crate::hub::artifacts::Failure;
        use herder_protocol::ArtifactPublishRefusal as Refusal;
        let url = match published {
            Ok(Some(url)) => url,
            Ok(None) => {
                return Err(error(
                    ErrorCode::Unavailable,
                    "this machine's hub is not connected; save again in a minute",
                ));
            }
            Err(Failure::Refused(Refusal::Conflict)) => return Err(conflict()),
            Err(Failure::Refused(Refusal::Forbidden)) => {
                return Err(error(
                    ErrorCode::Forbidden,
                    "the hub refused: this artifact belongs to another machine or session",
                ));
            }
            Err(Failure::Refused(Refusal::Invalid)) => {
                return Err(error(
                    ErrorCode::BadRequest,
                    "the hub refused the file as invalid: check its size",
                ));
            }
            Err(Failure::Refused(Refusal::Disabled)) => {
                return Err(error(
                    ErrorCode::Unsupported,
                    "the hub no longer publishes artifacts",
                ));
            }
            Err(Failure::Refused(Refusal::Unavailable) | Failure::Unanswered(_)) => {
                return Err(error(
                    ErrorCode::Unavailable,
                    "the hub could not take the version now; save again in a minute",
                ));
            }
        };
        attachments::keep(
            &self.inner.attachments,
            &session_id,
            vec![(attachment.clone(), data)],
        )
        .await?;
        let body = EventBody::ArtifactPublished {
            title,
            attachment,
            version: Some(version.clone()),
            url: Some(url.clone()),
            expires_at: None,
            comment_replies: Vec::new(),
        };
        self.inner
            .journal
            .record(session_id.clone(), Some(by), body)
            .await
            .map_err(internal)?;
        self.inner.mark_edited(session_id);
        Ok(CommandResult::ArtifactVersionPublished { version, url })
    }
}

#[cfg(test)]
mod tests;
