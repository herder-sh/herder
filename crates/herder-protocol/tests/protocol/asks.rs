//! Fixtures for the person's pending asks and their answers (P45.1).

use herder_protocol::*;
use serde_json::json;

fn host() -> HostId {
    HostId::new("01J9HOST")
}

fn session() -> SessionId {
    SessionId::new("01J9SESSION")
}

/// An ask with every field set, of each request kind, and a bare one.
pub fn asks() -> Vec<PendingAsk> {
    let full = |request| PendingAsk {
        host_id: host(),
        session_id: session(),
        parent: Some(SessionId::new("01J9PRIMARY")),
        project_id: ProjectId::new("github.com/herder-sh/herder"),
        title: Some("Fix the padding on the session list".into()),
        entry_id: Some(LedgerEntryId::new("01J9ENTRY")),
        request,
        reason: Some(EscalationReason::Timeout),
        asked_at: "2027-01-15T01:00:00Z".parse().unwrap(),
    };
    vec![
        full(AskRequest::Approval {
            approval_id: ApprovalId::new("01J9APPROVAL"),
            summary: "Run `cargo publish`".into(),
            secret: None,
            secret_request: None,
        }),
        full(AskRequest::Approval {
            approval_id: ApprovalId::new("01J9APPROVAL"),
            summary: "Store a secret".into(),
            secret: Some(SecretStoreRequest {
                path: "~/Downloads/AuthKey_X.p8".into(),
                bytes: 257,
                fingerprint: "2bb80d53".into(),
                set: "personal".into(),
                name: "ASC_PRIVATE_KEY".into(),
                description: "App Store Connect API key".into(),
                delete_file_after: true,
            }),
            secret_request: None,
        }),
        full(AskRequest::Approval {
            approval_id: ApprovalId::new("01J9APPROVAL"),
            summary: "Supply a secret".into(),
            secret: None,
            secret_request: Some(SecretRequest {
                set: "ci".into(),
                name: "GITHUB_PAT".into(),
                description: "GitHub fine-grained PAT".into(),
                replaces: false,
            }),
        }),
        full(AskRequest::Question {
            question_id: QuestionId::new("01J9QUESTION"),
            text: "Which platforms?".into(),
            choices: vec!["Mac".into(), "Linux".into()],
            multi_select: true,
        }),
        PendingAsk {
            host_id: host(),
            session_id: session(),
            parent: None,
            project_id: ProjectId::new("github.com/herder-sh/herder"),
            title: None,
            entry_id: None,
            request: AskRequest::Question {
                question_id: QuestionId::new("01J9QUESTION"),
                text: "What should the release be called?".into(),
                choices: Vec::new(),
                multi_select: false,
            },
            reason: None,
            asked_at: "2027-01-15T01:00:00Z".parse().unwrap(),
        },
    ]
}

pub fn commands() -> Vec<CommandBody> {
    vec![
        CommandBody::AnswerAsk {
            host_id: host(),
            session_id: session(),
            answer: SessionAnswerBody::Approval {
                approval_id: ApprovalId::new("01J9APPROVAL"),
                decision: ApprovalDecision::Allow,
            },
        },
        CommandBody::AnswerAsk {
            host_id: host(),
            session_id: session(),
            answer: SessionAnswerBody::Question {
                question_id: QuestionId::new("01J9QUESTION"),
                answer: Answer::Choice { index: 0 },
            },
        },
    ]
}

pub fn server() -> Vec<ServerMessage> {
    vec![
        ServerMessage::PendingAsks { asks: Vec::new() },
        ServerMessage::PendingAsks { asks: asks() },
    ]
}

/// The wire shape the apps code against.
#[test]
fn a_pending_ask_has_its_wire_shape() {
    let bare = asks().pop().unwrap();
    assert_eq!(
        serde_json::to_value(ServerMessage::PendingAsks { asks: vec![bare] }).unwrap(),
        json!({
            "type": "pending_asks",
            "asks": [{
                "host_id": "01J9HOST",
                "session_id": "01J9SESSION",
                "project_id": "github.com/herder-sh/herder",
                "request": {
                    "type": "question",
                    "question_id": "01J9QUESTION",
                    "text": "What should the release be called?",
                    "choices": [],
                },
                "asked_at": "2027-01-15T01:00:00Z",
            }],
        })
    );
}
