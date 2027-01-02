use herder_protocol::{
    ArtifactAnchor, ArtifactCommentId, ArtifactId, ArtifactVersion, Attachment, AttachmentId, Item,
    ItemId, SessionId, TurnId,
};

use super::*;

fn event(seq: u64, by: Option<&str>, body: EventBody) -> Event {
    Event {
        session_id: SessionId::new("s1"),
        seq,
        at: Timestamp::UNIX_EPOCH,
        by: by.map(UserId::new),
        body,
    }
}

fn comment(id: &str, version: &str) -> ArtifactComment {
    ArtifactComment {
        comment_id: ArtifactCommentId::new(id),
        artifact_id: ArtifactId::new("a1"),
        version_id: ArtifactVersionId::new(version),
        anchor: ArtifactAnchor::Whole,
        body: "tighter".into(),
        crop: None,
    }
}

fn sent(seq: u64, comments: Vec<ArtifactComment>) -> Event {
    let item = Item {
        agent_message: None,
        follow_up: None,
        parent_call_id: None,
        id: ItemId::new(format!("p{seq}")),
        turn_id: TurnId::new("t1"),
        body: ItemBody::UserMessage {
            text: String::new(),
            attachments: Vec::new(),
            artifact_comments: comments,
        },
    };
    event(seq, Some("u1"), EventBody::ItemAdded { item })
}

fn published(
    seq: u64,
    by: Option<&str>,
    version: &str,
    replies: Vec<ArtifactCommentReply>,
) -> Event {
    let body = EventBody::ArtifactPublished {
        title: "Plan".into(),
        attachment: Attachment {
            attachment_id: AttachmentId::new(format!("f{seq}")),
            media_type: "application/octet-stream".into(),
            size: 1,
            name: Some("plan.md".into()),
        },
        version: Some(ArtifactVersion {
            artifact_id: ArtifactId::new("a1"),
            version_id: ArtifactVersionId::new(version),
            base_version_id: None,
        }),
        url: None,
        expires_at: None,
        comment_replies: replies,
    };
    event(seq, by, body)
}

fn reply(id: &str, changed: bool) -> ArtifactCommentReply {
    ArtifactCommentReply {
        comment_id: ArtifactCommentId::new(id),
        changed,
        note: "done".into(),
    }
}

fn statuses(events: &[Event]) -> Vec<ArtifactCommentStatus> {
    artifact_comment_states(events)
        .into_iter()
        .map(|state| state.status)
        .collect()
}

#[test]
fn a_comment_is_sent_until_a_version_answers_it() {
    use ArtifactCommentStatus::*;
    let mut events = vec![
        published(1, None, "v1", Vec::new()),
        sent(
            2,
            vec![
                comment("c1", "v1"),
                comment("c2", "v1"),
                comment("c3", "v1"),
            ],
        ),
    ];
    assert_eq!(statuses(&events), [Sent, Sent, Sent]);
    events.push(published(
        3,
        None,
        "v2",
        vec![reply("c1", true), reply("c2", false)],
    ));
    assert_eq!(statuses(&events), [Addressed, Open, Open]);
    let states = artifact_comment_states(&events);
    assert_eq!(states[0].replied_in, Some(ArtifactVersionId::new("v2")));
    assert_eq!(
        states[0].reply.as_ref().map(|reply| reply.note.as_str()),
        Some("done")
    );
    assert_eq!(states[2].reply, None);
}

#[test]
fn resolving_wins_until_reopened_and_a_persons_edit_resolves_nothing() {
    use ArtifactCommentStatus::*;
    let mut events = vec![
        published(1, None, "v1", Vec::new()),
        sent(2, vec![comment("c1", "v1")]),
        published(3, Some("u1"), "v2", Vec::new()),
    ];
    let states = artifact_comment_states(&events);
    assert_eq!(states[0].status, Sent);
    assert_eq!(states[0].edited_in, Some(ArtifactVersionId::new("v2")));
    let resolve = |seq, resolved| {
        event(
            seq,
            Some("u1"),
            EventBody::ArtifactCommentResolved {
                comment_id: ArtifactCommentId::new("c1"),
                artifact_id: ArtifactId::new("a1"),
                resolved,
            },
        )
    };
    events.push(resolve(4, true));
    assert_eq!(statuses(&events), [Resolved]);
    events.push(published(5, None, "v3", vec![reply("c1", true)]));
    assert_eq!(statuses(&events), [Resolved]);
    events.push(resolve(6, false));
    assert_eq!(statuses(&events), [Addressed]);
}

#[test]
fn a_comment_rerun_by_a_moved_session_is_listed_once() {
    let events = vec![
        published(1, None, "v1", Vec::new()),
        sent(2, vec![comment("c1", "v1")]),
        sent(3, vec![comment("c1", "v1"), comment("c2", "v1")]),
    ];
    let ids: Vec<_> = artifact_comment_states(&events)
        .into_iter()
        .map(|state| state.comment.comment_id)
        .collect();
    assert_eq!(
        ids,
        [ArtifactCommentId::new("c1"), ArtifactCommentId::new("c2")]
    );
}
