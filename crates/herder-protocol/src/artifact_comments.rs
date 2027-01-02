//! Comments a person makes on a published artifact, and the agent's replies to them.
//!
//! A person comments on one place of one version of an artifact: a text range, a region of a
//! picture or recording, an element of a page, or the whole of it ([`ArtifactAnchor`]). The
//! client keeps unsent comments as a draft. Sending them rides on `send_prompt`'s
//! `artifact_comments`. The daemon renders them into the text the agent gets, and journals
//! them on the prompt's `user_message`. The agent answers each one in the `comments` of the
//! `publish` call that makes the next version. The daemon journals those answers as
//! `artifact_published`'s `comment_replies`. `resolve_artifact_comment` journals
//! `artifact_comment_resolved`.
//!
//! A comment's state is derived from the journal, never stored (spec
//! `docs/specs/artifact-comments.md`):
//! - `sent`: in a `user_message`, with no version of its artifact published since.
//! - `addressed`: a later `artifact_published` of its artifact replied `changed: true`.
//! - `open`: a later version exists, and it replied `changed: false` or did not mention it.
//! - `resolved`: the latest `artifact_comment_resolved` for it says `resolved: true`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{ArtifactCommentId, ArtifactId, ArtifactVersionId};

/// Most comments one prompt may carry.
pub const MAX_ARTIFACT_COMMENTS: usize = 100;

/// Most bytes a comment's `body` may have.
pub const MAX_ARTIFACT_COMMENT_BYTES: usize = 4 * 1024;

/// Most bytes a text anchor's `quote` may have.
pub const MAX_ANCHOR_QUOTE_BYTES: usize = 1024;

/// Most characters a text anchor's `prefix` or `suffix` may have each.
pub const MAX_ANCHOR_CONTEXT_CHARS: usize = 32;

/// Most bytes an element anchor's `selector` may have.
pub const MAX_ANCHOR_SELECTOR_BYTES: usize = 1024;

/// Most characters an element anchor's `text` may have.
pub const MAX_ANCHOR_ELEMENT_TEXT_CHARS: usize = 200;

/// Most bytes an element anchor's `html` may have.
pub const MAX_ANCHOR_ELEMENT_HTML_BYTES: usize = 1024;

/// Most bytes the `note` of an agent's reply to a comment may have.
pub const MAX_ARTIFACT_COMMENT_NOTE_BYTES: usize = 4 * 1024;

/// A person's comment on one place of one version of an artifact.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ArtifactComment {
    /// Made by the client when the comment is drafted; a ULID string.
    pub comment_id: ArtifactCommentId,
    /// The artifact.
    pub artifact_id: ArtifactId,
    /// The version on screen when the comment was made, which its anchor points into.
    pub version_id: ArtifactVersionId,
    /// Where in that version.
    pub anchor: ArtifactAnchor,
    /// What the person says about it, at most [`MAX_ARTIFACT_COMMENT_BYTES`].
    pub body: String,
    /// For a region comment, the position in the prompt's `images` of the client's crop of
    /// that region, from 0; the agent sees it with the prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<u8>,
}

impl ArtifactComment {
    /// Checks the comment against the size limits above, for a prompt carrying `images`
    /// images; the reason it fails, for the person.
    pub fn check(&self, images: usize) -> Result<(), String> {
        if self.comment_id.as_str().is_empty() || self.comment_id.as_str().len() > 64 {
            return Err("a comment's `comment_id` must be 1 to 64 bytes".to_owned());
        }
        if self.body.len() > MAX_ARTIFACT_COMMENT_BYTES {
            return Err(format!(
                "a comment's body is over {MAX_ARTIFACT_COMMENT_BYTES} bytes"
            ));
        }
        if let Some(crop) = self.crop
            && usize::from(crop) >= images
        {
            return Err(format!(
                "a comment names image {crop} as its crop, but the prompt has {images}"
            ));
        }
        self.anchor.check()
    }
}

/// Where a comment points, in the version it was made on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ArtifactAnchor {
    /// A range of text. A newer version finds it by the quote with matching context, then
    /// the quote alone.
    Text {
        /// The selected text, at most [`MAX_ANCHOR_QUOTE_BYTES`].
        quote: String,
        /// Text just before it, at most [`MAX_ANCHOR_CONTEXT_CHARS`] characters.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        prefix: String,
        /// Text just after it, at most [`MAX_ANCHOR_CONTEXT_CHARS`] characters.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        suffix: String,
        /// Byte offset of its start in the version's source, when the client knows it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<u64>,
        /// Byte offset just past its end in the version's source, when the client knows it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end: Option<u64>,
    },
    /// A region of a picture or of a recording's frame, in fractions 0 to 1 of its width and
    /// height from its top-left corner; `w = h = 0` is a point. It stays on its version.
    Region {
        /// Left edge.
        x: f64,
        /// Top edge.
        y: f64,
        /// Width.
        w: f64,
        /// Height.
        h: f64,
        /// For a recording, the time of the frame, in seconds from its start.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        t: Option<f64>,
    },
    /// An element of an HTML or React page. A newer version finds it by its selector, then
    /// by the same tag with the same text.
    Element {
        /// Its CSS path, such as `main > div.hero > h1`, at most
        /// [`MAX_ANCHOR_SELECTOR_BYTES`].
        selector: String,
        /// Its text, at most [`MAX_ANCHOR_ELEMENT_TEXT_CHARS`] characters.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        text: String,
        /// Its outer HTML, at most [`MAX_ANCHOR_ELEMENT_HTML_BYTES`].
        #[serde(default, skip_serializing_if = "String::is_empty")]
        html: String,
        /// Its box, in fractions 0 to 1 of the page, when the client measured it.
        #[serde(rename = "box", default, skip_serializing_if = "Option::is_none")]
        bounds: Option<ArtifactBox>,
        /// The page's width in CSS pixels when the comment was made.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        viewport_width: Option<u32>,
    },
    /// The whole artifact; it always points at the current version.
    Whole,
    /// An anchor kind newer than this build; show the comment without its anchor.
    #[serde(other, skip_serializing)]
    #[schemars(skip)]
    Unknown,
}

impl ArtifactAnchor {
    /// Checks the anchor against the size limits above; the reason it fails, for the person.
    pub fn check(&self) -> Result<(), String> {
        let fraction = |value: f64| (0.0..=1.0).contains(&value);
        match self {
            Self::Text {
                quote,
                prefix,
                suffix,
                start,
                end,
            } => {
                if quote.is_empty() || quote.len() > MAX_ANCHOR_QUOTE_BYTES {
                    return Err(format!(
                        "a text comment's quote must be 1 to {MAX_ANCHOR_QUOTE_BYTES} bytes"
                    ));
                }
                if prefix.chars().count() > MAX_ANCHOR_CONTEXT_CHARS
                    || suffix.chars().count() > MAX_ANCHOR_CONTEXT_CHARS
                {
                    return Err(format!(
                        "a text comment's prefix and suffix are at most \
                         {MAX_ANCHOR_CONTEXT_CHARS} characters each"
                    ));
                }
                if let (Some(start), Some(end)) = (start, end)
                    && start > end
                {
                    return Err("a text comment's start is after its end".to_owned());
                }
                Ok(())
            }
            Self::Region { x, y, w, h, t } => {
                if ![x, y, w, h].into_iter().all(|value| fraction(*value))
                    || x + w > 1.0 + f64::EPSILON
                    || y + h > 1.0 + f64::EPSILON
                {
                    return Err("a region is given in fractions 0 to 1 of the picture".to_owned());
                }
                if t.is_some_and(|t| !t.is_finite() || t < 0.0) {
                    return Err("a region's time is seconds from the recording's start".to_owned());
                }
                Ok(())
            }
            Self::Element {
                selector,
                text,
                html,
                bounds,
                viewport_width: _,
            } => {
                if selector.is_empty() || selector.len() > MAX_ANCHOR_SELECTOR_BYTES {
                    return Err(format!(
                        "an element comment's selector must be 1 to \
                         {MAX_ANCHOR_SELECTOR_BYTES} bytes"
                    ));
                }
                if text.chars().count() > MAX_ANCHOR_ELEMENT_TEXT_CHARS {
                    return Err(format!(
                        "an element comment's text is at most {MAX_ANCHOR_ELEMENT_TEXT_CHARS} \
                         characters"
                    ));
                }
                if html.len() > MAX_ANCHOR_ELEMENT_HTML_BYTES {
                    return Err(format!(
                        "an element comment's html is at most {MAX_ANCHOR_ELEMENT_HTML_BYTES} \
                         bytes"
                    ));
                }
                if bounds
                    .as_ref()
                    .is_some_and(|b| ![b.x, b.y, b.w, b.h].into_iter().all(fraction))
                {
                    return Err("an element's box is given in fractions 0 to 1".to_owned());
                }
                Ok(())
            }
            Self::Whole => Ok(()),
            Self::Unknown => Err("the comment's anchor is of an unknown kind".to_owned()),
        }
    }
}

/// A box on a page, in fractions 0 to 1 of its width and height from its top-left corner.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ArtifactBox {
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Width.
    pub w: f64,
    /// Height.
    pub h: f64,
}

/// The agent's answer to one comment, with the version it published.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ArtifactCommentReply {
    /// The comment.
    pub comment_id: ArtifactCommentId,
    /// Whether this version changed the part the comment is about: the comment is
    /// `addressed` when it did, and stays `open` when it did not.
    pub changed: bool,
    /// What the agent did about it, or why it did nothing, in a sentence; at most
    /// [`MAX_ARTIFACT_COMMENT_NOTE_BYTES`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}
