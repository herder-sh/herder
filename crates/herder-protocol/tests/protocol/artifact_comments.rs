//! Fixtures and compatibility tests for comments on artifacts and people's own edits (P48.1).

use herder_protocol::*;
use serde_json::json;

fn session() -> SessionId {
    SessionId::new("01J9SESSION")
}

fn comment(id: &str, anchor: ArtifactAnchor, crop: Option<u8>) -> ArtifactComment {
    ArtifactComment {
        comment_id: ArtifactCommentId::new(id),
        artifact_id: ArtifactId::new("01J9ARTIFACT"),
        version_id: ArtifactVersionId::new("01J9VERSION2"),
        anchor,
        body: "Can we say “in about a second”?".into(),
        crop,
    }
}

/// A comment of every anchor kind, with every optional field set, and bare ones.
pub fn comments() -> Vec<ArtifactComment> {
    vec![
        comment(
            "01J9C1",
            ArtifactAnchor::Text {
                quote: "in under a second".into(),
                prefix: "loads ".into(),
                suffix: ".".into(),
                start: Some(120),
                end: Some(137),
            },
            None,
        ),
        comment(
            "01J9C1B",
            ArtifactAnchor::Text {
                quote: "in under a second".into(),
                prefix: String::new(),
                suffix: String::new(),
                start: None,
                end: None,
            },
            None,
        ),
        comment(
            "01J9C2",
            ArtifactAnchor::Region {
                x: 0.06,
                y: 0.41,
                w: 0.4,
                h: 0.11,
                t: Some(3.5),
            },
            Some(0),
        ),
        comment(
            "01J9C3",
            ArtifactAnchor::Element {
                selector: "main > div.hero > h1".into(),
                text: "Plans that grow with your team".into(),
                html: "<h1>Plans that grow with your team</h1>".into(),
                bounds: Some(ArtifactBox {
                    x: 0.1,
                    y: 0.05,
                    w: 0.8,
                    h: 0.08,
                }),
                viewport_width: Some(1280),
            },
            None,
        ),
        comment(
            "01J9C3B",
            ArtifactAnchor::Element {
                selector: "button.cta".into(),
                text: String::new(),
                html: String::new(),
                bounds: None,
                viewport_width: None,
            },
            None,
        ),
        comment("01J9C4", ArtifactAnchor::Whole, None),
    ]
}

pub fn commands() -> Vec<CommandBody> {
    vec![
        CommandBody::SendPrompt {
            session_id: session(),
            text: "And make the header calmer.".into(),
            images: vec![Image {
                media_type: "image/png".into(),
                data: Bytes(b"\x89PNG\r\n\x1a\n".to_vec()),
            }],
            files: Vec::new(),
            artifact_comments: comments(),
        },
        CommandBody::ResolveArtifactComment {
            session_id: session(),
            comment_id: ArtifactCommentId::new("01J9C1"),
            resolved: true,
        },
        CommandBody::ResolveArtifactComment {
            session_id: session(),
            comment_id: ArtifactCommentId::new("01J9C1"),
            resolved: false,
        },
        CommandBody::PublishArtifactVersion {
            session_id: session(),
            artifact_id: ArtifactId::new("01J9ARTIFACT"),
            base_version_id: ArtifactVersionId::new("01J9VERSION2"),
            file: PromptFile {
                name: "launch.md".into(),
                data: Bytes(b"# Launch\n".to_vec()),
            },
        },
    ]
}

pub fn results() -> Vec<CommandResult> {
    vec![CommandResult::ArtifactVersionPublished {
        version: ArtifactVersion {
            artifact_id: ArtifactId::new("01J9ARTIFACT"),
            version_id: ArtifactVersionId::new("01J9VERSION3"),
            base_version_id: Some(ArtifactVersionId::new("01J9VERSION2")),
        },
        url: "https://krowk.com/a/01J9ARTIFACT".into(),
    }]
}

pub fn events() -> Vec<EventBody> {
    vec![
        EventBody::ItemAdded {
            item: Item {
                agent_message: None,
                follow_up: None,
                parent_call_id: None,
                id: ItemId::new("01J9PROMPT"),
                turn_id: TurnId::new("01J9TURN"),
                body: ItemBody::UserMessage {
                    text: "And make the header calmer.".into(),
                    attachments: Vec::new(),
                    artifact_comments: comments(),
                },
            },
        },
        EventBody::ArtifactPublished {
            title: "Launch announcement".into(),
            attachment: Attachment {
                attachment_id: AttachmentId::new("01J9FILE"),
                media_type: FILE_MEDIA_TYPE.into(),
                size: 9,
                name: Some("launch.md".into()),
            },
            version: Some(ArtifactVersion {
                artifact_id: ArtifactId::new("01J9ARTIFACT"),
                version_id: ArtifactVersionId::new("01J9VERSION3"),
                base_version_id: Some(ArtifactVersionId::new("01J9VERSION2")),
            }),
            url: Some("https://krowk.com/a/01J9ARTIFACT".into()),
            expires_at: None,
            comment_replies: vec![
                ArtifactCommentReply {
                    comment_id: ArtifactCommentId::new("01J9C1"),
                    changed: true,
                    note: "Now says “in about a second”.".into(),
                },
                ArtifactCommentReply {
                    comment_id: ArtifactCommentId::new("01J9C4"),
                    changed: false,
                    note: String::new(),
                },
            ],
        },
        EventBody::ArtifactCommentResolved {
            comment_id: ArtifactCommentId::new("01J9C1"),
            artifact_id: ArtifactId::new("01J9ARTIFACT"),
            resolved: true,
        },
    ]
}

#[test]
fn a_prompt_an_event_and_a_publication_from_before_comments_still_decode() {
    let prompt: CommandBody = serde_json::from_value(json!({
        "type": "send_prompt",
        "session_id": "01J9SESSION",
        "text": "Fix the build",
    }))
    .unwrap();
    assert!(matches!(
        prompt,
        CommandBody::SendPrompt { artifact_comments, .. } if artifact_comments.is_empty()
    ));
    let message: ItemBody = serde_json::from_value(json!({
        "type": "user_message",
        "text": "Fix the build",
    }))
    .unwrap();
    assert!(matches!(
        message,
        ItemBody::UserMessage { artifact_comments, .. } if artifact_comments.is_empty()
    ));
    let published: EventBody = serde_json::from_value(json!({
        "type": "artifact_published",
        "title": "Settings",
        "attachment": {
            "attachment_id": "01J9FILE",
            "media_type": "application/octet-stream",
            "size": 3,
            "name": "a.png",
        },
    }))
    .unwrap();
    assert!(matches!(
        published,
        EventBody::ArtifactPublished { comment_replies, .. } if comment_replies.is_empty()
    ));
}

#[test]
fn empty_comments_and_replies_are_left_off_the_wire() {
    let prompt = CommandBody::SendPrompt {
        session_id: session(),
        text: "Fix the build".into(),
        images: Vec::new(),
        files: Vec::new(),
        artifact_comments: Vec::new(),
    };
    assert_eq!(
        serde_json::to_value(prompt).unwrap(),
        json!({"type": "send_prompt", "session_id": "01J9SESSION", "text": "Fix the build"})
    );
}

#[test]
fn anchors_are_tagged_by_kind_with_box_named_box() {
    let value = serde_json::to_value(&comments()[3]).unwrap();
    assert_eq!(value["anchor"]["kind"], "element");
    assert_eq!(value["anchor"]["box"]["w"], 0.8);
    assert_eq!(
        serde_json::to_value(&comments()[5]).unwrap()["anchor"],
        json!({"kind": "whole"})
    );
    // A kind newer than this build decodes, so the rest of its prompt still shows.
    let newer: ArtifactAnchor =
        serde_json::from_value(json!({"kind": "timeline", "from": 1})).unwrap();
    assert_eq!(newer, ArtifactAnchor::Unknown);
}

#[test]
fn comments_are_checked_against_their_limits() {
    for comment in comments() {
        assert_eq!(comment.check(1), Ok(()), "{comment:?}");
    }
    // A crop must name one of the prompt's images.
    assert!(comments()[2].check(0).is_err());
    let mut long = comments()[5].clone();
    long.body = "x".repeat(MAX_ARTIFACT_COMMENT_BYTES + 1);
    assert!(long.check(0).is_err());
    let text = |quote: String, prefix: String| ArtifactAnchor::Text {
        quote,
        prefix,
        suffix: String::new(),
        start: None,
        end: None,
    };
    assert!(text(String::new(), String::new()).check().is_err());
    assert!(
        text("x".repeat(MAX_ANCHOR_QUOTE_BYTES + 1), String::new())
            .check()
            .is_err()
    );
    assert!(
        text("x".into(), "é".repeat(MAX_ANCHOR_CONTEXT_CHARS))
            .check()
            .is_ok()
    );
    assert!(
        text("x".into(), "é".repeat(MAX_ANCHOR_CONTEXT_CHARS + 1))
            .check()
            .is_err()
    );
    let region = |x, w| ArtifactAnchor::Region {
        x,
        y: 0.0,
        w,
        h: 0.0,
        t: None,
    };
    assert!(region(0.5, 0.0).check().is_ok());
    assert!(region(0.8, 0.5).check().is_err());
    assert!(region(f64::NAN, 0.0).check().is_err());
    let element = |html: String| ArtifactAnchor::Element {
        selector: "h1".into(),
        text: String::new(),
        html,
        bounds: None,
        viewport_width: None,
    };
    assert!(
        element("x".repeat(MAX_ANCHOR_ELEMENT_HTML_BYTES))
            .check()
            .is_ok()
    );
    assert!(
        element("x".repeat(MAX_ANCHOR_ELEMENT_HTML_BYTES + 1))
            .check()
            .is_err()
    );
}
