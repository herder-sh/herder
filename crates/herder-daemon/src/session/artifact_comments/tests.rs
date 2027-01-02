use std::sync::{Arc, Mutex};
use std::time::Duration;

use herder_protocol::{
    AccountId, ArtifactPublishRefusal, Bytes, CommandBody, Item, ItemId, PermissionMode, Provider,
    Timestamp, TurnId,
};
use herder_store::{NewEvent, Store};
use tokio_util::sync::CancellationToken;

use super::*;

const PLAN_V1: &str = "# Plan\nShip it in under a second.\nThen rest.\n";
const PLAN_V2: &str = "# Plan\nShip it in about a second.\nThen rest.\n";

fn event(seq: u64, by: Option<&str>, body: EventBody) -> Event {
    Event {
        session_id: SessionId::new("s1"),
        seq,
        at: Timestamp::UNIX_EPOCH,
        by: by.map(UserId::new),
        body,
    }
}

fn attachment(id: &str, name: &str, size: usize) -> Attachment {
    Attachment {
        attachment_id: AttachmentId::new(id),
        media_type: FILE_MEDIA_TYPE.into(),
        size: size as u64,
        name: Some(name.into()),
    }
}

fn published_body(version: &str, base: Option<&str>, file: Attachment) -> EventBody {
    EventBody::ArtifactPublished {
        title: "Plan".into(),
        attachment: file,
        version: Some(ArtifactVersion {
            artifact_id: ArtifactId::new("a1"),
            version_id: ArtifactVersionId::new(version),
            base_version_id: base.map(ArtifactVersionId::new),
        }),
        url: Some("https://web.example.com/a/a1".into()),
        expires_at: None,
        comment_replies: Vec::new(),
    }
}

fn comment(id: &str, version: &str, anchor: ArtifactAnchor, crop: Option<u8>) -> ArtifactComment {
    ArtifactComment {
        comment_id: ArtifactCommentId::new(id),
        artifact_id: ArtifactId::new("a1"),
        version_id: ArtifactVersionId::new(version),
        anchor,
        body: format!("about {id}\nsecond line"),
        crop,
    }
}

fn text_anchor(quote: &str, start: Option<u64>) -> ArtifactAnchor {
    ArtifactAnchor::Text {
        quote: quote.into(),
        prefix: String::new(),
        suffix: String::new(),
        start,
        end: None,
    }
}

fn prompt_with(seq: u64, id: &str, comments: Vec<ArtifactComment>) -> Event {
    let item = Item {
        agent_message: None,
        follow_up: None,
        parent_call_id: None,
        id: ItemId::new(id),
        turn_id: TurnId::new("t"),
        body: ItemBody::UserMessage {
            text: "go".into(),
            attachments: Vec::new(),
            artifact_comments: comments,
        },
    };
    event(seq, Some("u1"), EventBody::ItemAdded { item })
}

fn journal() -> Vec<Event> {
    vec![
        event(
            1,
            None,
            published_body("v1", None, attachment("f1", "plan.md", 9)),
        ),
        event(
            2,
            None,
            published_body("v2", Some("v1"), attachment("f2", "shot.png", 9)),
        ),
    ]
}

#[test]
fn comments_render_as_one_block_per_artifact_with_numbered_anchors() {
    let events = journal();
    let comments = vec![
        comment(
            "k1",
            "v1",
            text_anchor("in under\na second", Some(14)),
            None,
        ),
        comment(
            "k2",
            "v2",
            ArtifactAnchor::Region {
                x: 0.06,
                y: 0.41,
                w: 0.4,
                h: 0.11,
                t: None,
            },
            Some(0),
        ),
        comment(
            "k3",
            "v2",
            ArtifactAnchor::Element {
                selector: "main > div.hero > h1".into(),
                text: "Plans that grow".into(),
                html: String::new(),
                bounds: None,
                viewport_width: None,
            },
            None,
        ),
        comment("k4", "v2", ArtifactAnchor::Whole, None),
    ];
    let mut sources = Sources::new();
    sources.insert(AttachmentId::new("f1"), PLAN_V1.as_bytes().to_vec());
    assert_eq!(
        render(&events, &comments, &sources),
        "4 comments on the artifact “Plan” (a1, version 2).\n\
         Revise those parts, then publish the next version with `artifact` and, in\n\
         `comments`, say for each id whether you changed it and how.\n\
         \n[c1] text: “in under a second” (line 2) (on version 1)\n     about k1\n     second line\n\
         \n[c2] region 40% × 11% at 6%, 41% of shot.png (crop attached as image 1)\n     about k2\n     second line\n\
         \n[c3] element main › div.hero › h1, “Plans that grow”\n     about k3\n     second line\n\
         \n[c4] the whole artifact\n     about k4\n     second line\n"
    );
}

#[test]
fn comments_are_refused_off_the_sessions_versions_or_sharing_an_id() {
    let events = journal();
    let ok = comment("k1", "v1", ArtifactAnchor::Whole, None);
    assert_eq!(check(&events, std::slice::from_ref(&ok), 0), Ok(()));
    let elsewhere = comment("k2", "v9", ArtifactAnchor::Whole, None);
    assert_eq!(
        check(&events, &[elsewhere], 0).unwrap_err().code,
        ErrorCode::BadRequest
    );
    assert_eq!(
        check(&events, &[ok.clone(), ok], 0).unwrap_err().code,
        ErrorCode::BadRequest
    );
    let cropped = comment("k3", "v2", ArtifactAnchor::Whole, Some(1));
    assert!(check(&events, std::slice::from_ref(&cropped), 1).is_err());
    assert_eq!(check(&events, &[cropped], 2), Ok(()));
}

#[test]
fn replies_name_comments_by_label_or_id_and_drop_the_rest() {
    let mut events = journal();
    events.push(prompt_with(
        3,
        "p1",
        vec![comment("old", "v1", ArtifactAnchor::Whole, None)],
    ));
    events.push(prompt_with(
        4,
        "p2",
        vec![
            comment("k1", "v2", ArtifactAnchor::Whole, None),
            comment("k2", "v2", ArtifactAnchor::Whole, None),
        ],
    ));
    let answer = |id: &str, changed| PublishComment {
        id: id.into(),
        changed,
        note: format!(" {id} "),
    };
    let replies = replies(
        &events,
        &ArtifactId::new("a1"),
        vec![
            answer("c2", false),
            answer("old", true),
            answer("c9", true),
            answer("nobody", true),
            answer("c2", true),
        ],
    );
    let got: Vec<_> = replies
        .iter()
        .map(|reply| {
            (
                reply.comment_id.as_str(),
                reply.changed,
                reply.note.as_str(),
            )
        })
        .collect();
    assert_eq!(got, [("old", true, "old"), ("k2", true, "c2")]);
    // Comments on another artifact are not this one's.
    assert!(replies_for_other(&events).is_empty());
}

fn replies_for_other(events: &[Event]) -> Vec<ArtifactCommentReply> {
    let answer = PublishComment {
        id: "c1".into(),
        changed: true,
        note: String::new(),
    };
    replies(events, &ArtifactId::new("other"), vec![answer])
}

#[test]
fn a_persons_edits_since_the_last_prompt_are_diffed_and_cut_at_16_kb() {
    let mut events = journal();
    events.push(prompt_with(3, "p1", Vec::new()));
    events.push(event(
        4,
        Some("u1"),
        published_body("v3", Some("v1"), attachment("f3", "plan.md", 9)),
    ));
    // Told after the last prompt: to the next one, and to its retry.
    assert_eq!(last_prompt(&events, &PromptId::new("p2")), 3);
    let told = edits(&events, last_prompt(&events, &PromptId::new("p2")));
    assert_eq!(told.len(), 1);
    events.push(prompt_with(5, "p2", Vec::new()));
    assert_eq!(
        edits(&events, last_prompt(&events, &PromptId::new("p2"))).len(),
        1
    );
    assert!(edits(&events, last_prompt(&events, &PromptId::new("p3"))).is_empty());
    assert!(edits(&events, 4).is_empty());

    let mut sources = Sources::new();
    sources.insert(AttachmentId::new("f1"), PLAN_V1.as_bytes().to_vec());
    sources.insert(AttachmentId::new("f3"), PLAN_V2.as_bytes().to_vec());
    let said = render_edits(&events, &told, &sources);
    assert!(
        said.starts_with("You edited “Plan”: version 1 → 3\n```diff\n--- plan.md (version 1)\n"),
        "{said}"
    );
    assert!(said.contains("-Ship it in under a second.\n+Ship it in about a second.\n"));
    assert!(!said.contains("cut"));

    let long: String = (0..4000).map(|line| format!("line {line}\n")).collect();
    sources.insert(AttachmentId::new("f3"), long.into_bytes());
    let said = render_edits(&events, &told, &sources);
    assert!(said.len() < MAX_EDIT_DIFF_BYTES + 512, "{}", said.len());
    assert!(said.contains("(The diff is cut at 16 KB;"));
    assert!(said.contains("\n```\n"));
}

/// An adapter that records each prompt's text and ends its turn at once.
struct Recording(Arc<Mutex<Vec<String>>>);

impl herder_adapters::Adapter for Recording {
    fn start(&self, _: herder_adapters::StartRequest) -> herder_adapters::StartFuture {
        use herder_adapters::{AdapterCommand, AdapterEvent};
        let prompts = Arc::clone(&self.0);
        Box::pin(async move {
            let (commands, mut received) = tokio::sync::mpsc::unbounded_channel();
            let (events, out) = tokio::sync::mpsc::channel(16);
            tokio::spawn(async move {
                while let Some(command) = received.recv().await {
                    match command {
                        AdapterCommand::SendPrompt { turn_id, text, .. } => {
                            prompts.lock().unwrap().push(text);
                            let _ = events
                                .send(AdapterEvent::TurnStarted {
                                    turn_id: turn_id.clone(),
                                })
                                .await;
                            let _ = events
                                .send(AdapterEvent::TurnCompleted {
                                    turn_id,
                                    usage: None,
                                })
                                .await;
                        }
                        AdapterCommand::Shutdown => break,
                        _ => {}
                    }
                }
                let _ = events.send(AdapterEvent::Exited { error: None }).await;
            });
            Ok(herder_adapters::AdapterSession {
                capabilities: herder_adapters::Capabilities {
                    native_model_switch: true,
                    native_permission_mode_switch: true,
                    reports_usage: false,
                    native_resume: true,
                },
                commands,
                events: out,
            })
        })
    }
}

struct Harness {
    sessions: SessionManager,
    prompts: Arc<Mutex<Vec<String>>>,
    session_id: SessionId,
    _stop: tokio_util::sync::DropGuard,
    _dir: tempfile::TempDir,
}

/// A session that published version `v1` of the artifact `a1`, `plan.md`.
async fn harness() -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let session_id = SessionId::new("s1");
    let mut store = Store::open(root.join("host.db")).unwrap();
    let new = |by: Option<&str>, body| NewEvent {
        session_id: session_id.clone(),
        at: Timestamp::now(),
        by: by.map(UserId::new),
        body,
    };
    store
        .append(new(
            None,
            EventBody::SessionCreated {
                repo: root.display().to_string(),
                worktree: root.display().to_string(),
                branch: None,
                provider: Provider::Claude,
                account_id: AccountId::new("fake"),
                model: "fake".into(),
                permission_mode: PermissionMode::FullAccess,
                parent: None,
                parent_host: None,
                task: None,
                failover_pin: None,
                chat: false,
                origin: None,
                personal_agent: None,
                schedule_run: None,
            },
        ))
        .unwrap();
    let v1 = attachment("01JF1", "plan.md", PLAN_V1.len());
    store
        .append(new(None, published_body("v1", None, v1.clone())))
        .unwrap();
    let prompts = Arc::new(Mutex::new(Vec::new()));
    let mut adapters = crate::session::Adapters::new();
    adapters.register(Provider::Claude, Arc::new(Recording(Arc::clone(&prompts))));
    let mut accounts = crate::session::Accounts::new();
    accounts.insert(
        AccountId::new("fake"),
        crate::session::AccountConfig {
            provider: Provider::Claude,
            label: "fake".into(),
            config_dir: None,
            fallback: false,
            endpoint: None,
        },
    );
    let stop = CancellationToken::new();
    let sessions = SessionManager::open(
        crate::session::Setup {
            store,
            adapters,
            accounts,
            sink: Arc::new(crate::Fanout::default()),
            turn_ids: Box::new(|| TurnId::new(ulid::Ulid::generate().to_string())),
            worktrees: crate::worktree::Worktrees::new(root.join("worktrees")),
            attachments: root.join("attachments"),
            chats: root.join("chats"),
        },
        stop.clone(),
    )
    .await
    .unwrap();
    attachments::keep(
        &root.join("attachments"),
        &session_id,
        vec![(v1, Bytes(PLAN_V1.as_bytes().to_vec()))],
    )
    .await
    .unwrap();
    Harness {
        sessions,
        prompts,
        session_id,
        _stop: stop.drop_guard(),
        _dir: dir,
    }
}

impl Harness {
    async fn session(&self) -> herder_store::Session {
        self.sessions
            .inner
            .journal
            .session(self.session_id.clone())
            .await
            .unwrap()
            .unwrap()
    }

    async fn events(&self) -> Vec<Event> {
        self.sessions
            .read_since(&self.session_id, 0, 1000)
            .await
            .unwrap()
    }

    /// Sends a prompt and waits for the agent to get it; what it got.
    async fn prompt(&self, text: &str, comments: Vec<ArtifactComment>) -> String {
        let before = self.prompts.lock().unwrap().len();
        self.sessions
            .handle(
                UserId::new("u1"),
                CommandBody::SendPrompt {
                    session_id: self.session_id.clone(),
                    text: text.into(),
                    images: Vec::new(),
                    files: Vec::new(),
                    artifact_comments: comments,
                },
            )
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Some(text) = self.prompts.lock().unwrap().get(before) {
                    return text.clone();
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the agent got no prompt")
    }
}

#[tokio::test]
async fn the_agent_reads_a_prompts_comments_and_the_journal_keeps_them() {
    let harness = harness().await;
    let comments = vec![comment(
        "k1",
        "v1",
        text_anchor("in under a second", Some(14)),
        None,
    )];
    let got = harness.prompt("And shorter.", comments.clone()).await;
    assert!(
        got.starts_with("1 comment on the artifact “Plan” (a1, version 1).\n"),
        "{got}"
    );
    assert!(got.contains("\n[c1] text: “in under a second” (line 2)\n     about k1\n"));
    assert!(got.ends_with("\n\nAnd shorter."), "{got}");
    let journaled = harness
        .events()
        .await
        .into_iter()
        .find_map(|event| match event.body {
            EventBody::ItemAdded { item } => match item.body {
                ItemBody::UserMessage {
                    text,
                    artifact_comments,
                    ..
                } => Some((text, artifact_comments)),
                _ => None,
            },
            _ => None,
        });
    assert_eq!(journaled, Some(("And shorter.".into(), comments)));

    // A comment on a version the session never published is refused.
    let refused = harness
        .sessions
        .handle(
            UserId::new("u1"),
            CommandBody::SendPrompt {
                session_id: harness.session_id.clone(),
                text: String::new(),
                images: Vec::new(),
                files: Vec::new(),
                artifact_comments: vec![comment("k2", "v9", ArtifactAnchor::Whole, None)],
            },
        )
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::BadRequest);
}

#[tokio::test]
async fn a_person_resolves_and_reopens_a_sent_comment() {
    let harness = harness().await;
    harness
        .prompt("", vec![comment("k1", "v1", ArtifactAnchor::Whole, None)])
        .await;
    let resolve = |id: &str, resolved| CommandBody::ResolveArtifactComment {
        session_id: harness.session_id.clone(),
        comment_id: ArtifactCommentId::new(id),
        resolved,
    };
    let by = || UserId::new("u1");
    for resolved in [true, false] {
        let answer = harness.sessions.handle(by(), resolve("k1", resolved)).await;
        assert_eq!(answer, Ok(CommandResult::Applied));
    }
    let resolutions: Vec<_> = harness
        .events()
        .await
        .into_iter()
        .filter_map(|event| match event.body {
            EventBody::ArtifactCommentResolved {
                comment_id,
                artifact_id,
                resolved,
            } => Some((event.by, comment_id, artifact_id, resolved)),
            _ => None,
        })
        .collect();
    let row = |resolved| {
        (
            Some(by()),
            ArtifactCommentId::new("k1"),
            ArtifactId::new("a1"),
            resolved,
        )
    };
    assert_eq!(resolutions, [row(true), row(false)]);
    let unknown = harness.sessions.handle(by(), resolve("k9", true)).await;
    assert_eq!(unknown.unwrap_err().code, ErrorCode::NotFound);
}

#[tokio::test]
async fn a_persons_edit_is_the_next_version_and_the_agent_gets_its_diff_next() {
    let harness = harness().await;
    let mut uploads = harness.sessions.hub_publications().connect();
    let hub = tokio::spawn(async move {
        let mut asked = Vec::new();
        while let Some(upload) = uploads.recv().await {
            let head = asked.last().cloned();
            let version = upload.version().clone();
            asked.push(version.version_id.clone());
            // The hub's head check: the second upload below races a version that landed.
            if asked.len() == 2 && head.is_some() {
                upload.settle(Err(ArtifactPublishRefusal::Conflict));
            } else {
                upload.settle(Ok("https://web.example.com/a/a1".into()));
            }
        }
    });
    let edit = |base: &str, text: &str| CommandBody::PublishArtifactVersion {
        session_id: harness.session_id.clone(),
        artifact_id: ArtifactId::new("a1"),
        base_version_id: ArtifactVersionId::new(base),
        file: PromptFile {
            name: "plan.md".into(),
            data: Bytes(text.as_bytes().to_vec()),
        },
    };
    let by = || UserId::new("u1");
    let published = harness.sessions.handle(by(), edit("v1", PLAN_V2)).await;
    let Ok(CommandResult::ArtifactVersionPublished { version, url }) = published else {
        panic!("not published: {published:?}");
    };
    assert_eq!(version.base_version_id, Some(ArtifactVersionId::new("v1")));
    assert_eq!(url, "https://web.example.com/a/a1");
    // On a stale base, here and when the hub's head moved, it is a conflict.
    let stale = harness.sessions.handle(by(), edit("v1", "# Other\n")).await;
    assert_eq!(stale.unwrap_err().code, ErrorCode::Conflict);
    let raced = harness
        .sessions
        .handle(by(), edit(version.version_id.as_str(), "# Raced\n"))
        .await;
    assert_eq!(raced.unwrap_err().code, ErrorCode::Conflict);
    let gone = harness
        .sessions
        .handle(
            by(),
            CommandBody::PublishArtifactVersion {
                session_id: harness.session_id.clone(),
                artifact_id: ArtifactId::new("nope"),
                base_version_id: ArtifactVersionId::new("v1"),
                file: PromptFile {
                    name: "plan.md".into(),
                    data: Bytes(Vec::new()),
                },
            },
        )
        .await;
    assert_eq!(gone.unwrap_err().code, ErrorCode::NotFound);
    let journaled = harness
        .events()
        .await
        .into_iter()
        .rev()
        .find_map(|event| match event.body {
            EventBody::ArtifactPublished {
                version: Some(version),
                title,
                ..
            } => Some((event.by, title, version)),
            _ => None,
        });
    assert_eq!(journaled, Some((Some(by()), "Plan".into(), version)));

    let got = harness.prompt("Carry on.", Vec::new()).await;
    assert!(
        got.starts_with("You edited “Plan”: version 1 → 2\n```diff\n"),
        "{got}"
    );
    assert!(got.contains("-Ship it in under a second.\n+Ship it in about a second.\n"));
    assert!(got.ends_with("```\n\nCarry on."), "{got:?}");
    // Told once.
    let again = harness.prompt("More.", Vec::new()).await;
    assert_eq!(again, "More.");
    hub.abort();
}

#[tokio::test]
async fn the_agents_answers_to_comments_land_on_its_next_version() {
    let harness = harness().await;
    harness
        .prompt(
            "",
            vec![
                comment("k1", "v1", ArtifactAnchor::Whole, None),
                comment("k2", "v1", ArtifactAnchor::Whole, None),
            ],
        )
        .await;
    // The session's project publishes its artifacts through the hub.
    let root = std::path::PathBuf::from(&harness.session().await.repo);
    assert!(
        std::process::Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(&root)
            .status()
            .unwrap()
            .success()
    );
    let host_id = herder_protocol::HostId::new("host");
    let config = crate::projects::ProjectsConfig {
        entries: vec![crate::projects::ProjectEntry {
            paths: vec![root.clone()],
            ..Default::default()
        }],
        ..Default::default()
    };
    let repo = crate::projects::Repo {
        path: root.clone(),
        origin: None,
    };
    let projects = crate::projects::resolve(&host_id, &[repo], &config.entries);
    harness
        .sessions
        .manage_projects(
            host_id,
            Arc::new(crate::projects::Overrides::new(
                root.join("daemon.toml"),
                root.join("icons"),
                config,
            )),
        )
        .unwrap();
    harness.sessions.set_projects(&projects).await;
    let mut uploads = harness.sessions.hub_publications().connect();
    let hub = tokio::spawn(async move {
        while let Some(upload) = uploads.recv().await {
            upload.settle(Ok("https://web.example.com/a/a1".into()));
        }
    });
    let answer = |id: &str, changed| PublishComment {
        id: id.into(),
        changed,
        note: format!("did {id}"),
    };
    harness
        .sessions
        .publish(
            harness.session_id.clone(),
            herder_tasktools::PublishInput {
                title: "Plan".into(),
                path: None,
                html: Some("<p>Plan</p>".into()),
                artifact: Some("a1".into()),
                comments: vec![answer("c1", true), answer("k2", false), answer("c7", true)],
            },
        )
        .await
        .unwrap();
    let replies = harness
        .events()
        .await
        .into_iter()
        .rev()
        .find_map(|event| match event.body {
            EventBody::ArtifactPublished {
                comment_replies, ..
            } => Some(comment_replies),
            _ => None,
        });
    let reply = |id: &str, changed, note: &str| ArtifactCommentReply {
        comment_id: ArtifactCommentId::new(id),
        changed,
        note: note.into(),
    };
    assert_eq!(
        replies,
        Some(vec![
            reply("k1", true, "did c1"),
            reply("k2", false, "did k2")
        ])
    );
    hub.abort();
}
