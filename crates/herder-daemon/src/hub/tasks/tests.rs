use herder_protocol::Tracker;

use super::tracker::{Details, basecamp_project};
use super::{fill, prompt, pull_request_in};

fn details() -> Details {
    Details {
        title: "Fix the login redirect".into(),
        url: "https://3.basecamp.com/1/buckets/2/todos/3".into(),
        description: "It drops {url} and next.".into(),
        comments: vec!["Alex: Still broken.".into(), "Sam: Seen on Safari.".into()],
        attachments: vec![("shot.png".into(), "https://example.com/shot.png".into())],
    }
}

#[test]
fn a_template_is_filled_in_as_plain_text_in_one_pass() {
    let filled = prompt(
        Some("{tracker} {title} at {url}\n{description}\n{comments}\n{attachments}\n{other} {"),
        Tracker::Basecamp,
        &details(),
    );
    assert_eq!(
        filled,
        "Basecamp Fix the login redirect at https://3.basecamp.com/1/buckets/2/todos/3\n\
         It drops {url} and next.\n\
         Alex: Still broken.\n\nSam: Seen on Safari.\n\
         - shot.png: https://example.com/shot.png\n\
         {other} {",
        "a value's own braces are not replaced, and unknown ones stay"
    );
}

#[test]
fn the_default_template_names_the_task_and_says_none_for_what_it_lacks() {
    let bare = Details {
        title: "ENG-7 crash".into(),
        url: "https://example.atlassian.net/browse/ENG-7".into(),
        ..Details::default()
    };
    let filled = prompt(None, Tracker::Jira, &bare);
    assert!(filled.starts_with("This is a Jira task at https://example.atlassian.net/browse/ENG-7.\n\n# ENG-7 crash\n\nNone."));
    assert!(filled.contains("Comments:\nNone.\n\nAttachments:\nNone."));
    assert!(filled.ends_with("it is posted on the task."));
}

#[test]
fn fill_leaves_a_template_without_placeholders_alone() {
    assert_eq!(fill("Do the task.", &[("title", "x")]), "Do the task.");
    assert_eq!(fill("{title}{title}", &[("title", "ab")]), "abab");
}

#[test]
fn the_last_pull_request_address_in_a_message_is_found() {
    assert_eq!(
        pull_request_in(
            "Opened https://github.com/org/app/pull/7, then (https://github.com/org/app/pull/8)."
        ),
        Some("https://github.com/org/app/pull/8".into())
    );
    assert_eq!(
        pull_request_in("See https://github.com/org/app/pulls and pull/9"),
        None
    );
    assert_eq!(pull_request_in("Nothing to do."), None);
}

#[test]
fn a_basecamp_page_names_its_project() {
    assert_eq!(
        basecamp_project("https://3.basecamp.com/999/buckets/2085958499/todos/1069479520"),
        Some(2_085_958_499)
    );
    assert_eq!(basecamp_project("https://example.com/todos/1"), None);
}

#[test]
fn a_native_task_is_kept_only_while_nothing_else_completes_its_item() {
    use herder_protocol::{ErrorCode, TaskRef, Timestamp, UserId};

    use super::{keep_native_task, native_entry};
    use crate::hub::HubStore;

    let dir = tempfile::tempdir().unwrap();
    let mut store = HubStore::open(dir.path().join("hub.db")).unwrap();
    let item = TaskRef {
        tracker: Tracker::Basecamp,
        task_id: "45".into(),
        url: "https://3.basecamp.com/1/buckets/2/todos/45".into(),
    };
    let (ada, bob) = (UserId::new("ada"), UserId::new("bob"));
    let first = native_entry(&item, "Write the release notes", None, Timestamp::now());
    let kept = keep_native_task(&mut store, &ada, &first, Tracker::Basecamp, "45").unwrap();
    assert_eq!(kept, None);
    // A second Start, by anyone, finds it under way in the same call that would keep it.
    for user in [&ada, &bob] {
        let again = native_entry(&item, "Write the release notes", None, Timestamp::now());
        let refused = keep_native_task(&mut store, user, &again, Tracker::Basecamp, "45").unwrap();
        assert_eq!(refused, Some(ErrorCode::Conflict));
    }
    assert_eq!(store.ledger(&ada).unwrap().len(), 1);
    assert!(store.ledger(&bob).unwrap().is_empty());
}

mod board {
    use herder_protocol::{
        HostId, PermissionMode, PersonId, PrState, ProjectId, ProjectTaskSettings, PullRequest,
        RunFor, RunId, RunState, ScheduleRun, SessionId, SessionStatus, SessionSummary, TaskRef,
        TaskSource, TaskState, Timestamp, Tracker,
    };
    use std::collections::HashSet;

    use super::super::agent_tasks;
    use crate::hub::HubStore;
    use crate::hub::store::{PickedTask, TaskRunSpec};

    const PR: &str = "https://github.com/org/app/pull/7";

    fn project() -> ProjectId {
        ProjectId::new("github.com/org/app")
    }

    fn store(dir: &tempfile::TempDir) -> HubStore {
        let mut store = HubStore::open(dir.path().join("hub.db")).unwrap();
        store
            .set_tracker_integration(Tracker::Basecamp, Some(Timestamp::now()))
            .unwrap();
        store
    }

    /// Links Basecamp project `tracker_project` to the herder project as a source.
    fn link(store: &mut HubStore, tracker_project: &str) {
        let settings = ProjectTaskSettings {
            sources: vec![TaskSource {
                tracker: Tracker::Basecamp,
                tracker_project: tracker_project.into(),
                name: "Web app".into(),
                filter: None,
                filter_name: None,
            }],
            ..ProjectTaskSettings::new(project())
        };
        store.set_task_settings(&settings).unwrap();
    }

    /// Picks up to-do `id` of Basecamp project `tracker_project`, with a run in `state`
    /// whose session is `status` and that opened a pull request now `pr`.
    fn picked(
        store: &mut HubStore,
        tracker_project: &str,
        id: &str,
        state: RunState,
        status: SessionStatus,
        pr: Option<PrState>,
    ) {
        let url = format!("https://3.basecamp.com/1/buckets/{tracker_project}/todos/{id}");
        let now = Timestamp::now();
        store
            .pick_task(&PickedTask {
                tracker: Tracker::Basecamp,
                task_id: id.into(),
                tracker_project: tracker_project.into(),
                project_id: project(),
                url: url.clone(),
                title: format!("To-do {id}"),
                picked_up_at: now,
                place: Default::default(),
            })
            .unwrap();
        let (host, session, run_id) = (
            HostId::new("devbox"),
            SessionId::new(format!("session-{id}")),
            RunId::new(format!("run-{id}")),
        );
        store
            .put_run(&ScheduleRun {
                run_id: run_id.clone(),
                run_for: RunFor::Task(TaskRef {
                    tracker: Tracker::Basecamp,
                    task_id: id.into(),
                    url,
                }),
                fired_at: now,
                state,
                host_id: Some(host.clone()),
                session_id: Some(session.clone()),
                lease_until: None,
                ended_at: state.is_final().then_some(now),
                message: None,
            })
            .unwrap();
        store
            .put_task_run(&TaskRunSpec {
                run_id,
                project_id: project(),
                title: format!("To-do {id}"),
                prompt: "Do it.".into(),
                provider: None,
                model: None,
                account_id: None,
                permission: PermissionMode::FullAccess,
                person_id: PersonId::new("alice"),
                by_hand: false,
                retry_of: None,
                pr_url: pr.map(|_| PR.to_owned()),
            })
            .unwrap();
        let prs = pr
            .map(|state| PullRequest {
                number: 7,
                url: PR.into(),
                title: "Fix it".into(),
                head_branch: None,
                head_sha: None,
                unresolved_threads: None,
                state,
                ci: herder_protocol::CiStatus::Passing,
                review: herder_protocol::ReviewStatus::None,
                mergeable: herder_protocol::Mergeable::Clean,
            })
            .into_iter()
            .collect();
        store
            .put_summary(
                &host,
                &SessionSummary {
                    session_id: session,
                    project_id: project(),
                    chat: false,
                    repo: "/repo".into(),
                    branch: None,
                    status,
                    prs,
                    parent: None,
                    parent_host: None,
                    task: None,
                    title: None,
                    summary: None,
                    head_seq: 1,
                    updated_at: now,
                    origin: None,
                    personal_agent: None,
                    schedule_run: None,
                },
            )
            .unwrap();
    }

    #[test]
    fn a_pull_request_closed_unmerged_fails_its_task_for_good() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = store(&dir);
        link(&mut store, "48");
        let (done, running) = (RunState::Done, RunState::Running);
        let (idle, archived) = (SessionStatus::Idle, SessionStatus::Archived);
        picked(&mut store, "48", "1", done, archived, Some(PrState::Open));
        picked(&mut store, "48", "2", done, archived, Some(PrState::Closed));
        picked(&mut store, "48", "3", running, idle, None);
        let closed = "its pull request was closed without merging".to_owned();
        let listed = agent_tasks(&mut store, &HashSet::new()).unwrap();
        let states: Vec<_> = listed
            .iter()
            .map(|task| (task.task.task_id.as_str(), task.state, task.message.clone()))
            .collect();
        assert_eq!(
            states,
            [
                ("1", TaskState::PrOpen, None),
                ("2", TaskState::Failed, Some(closed.clone())),
                ("3", TaskState::Running, None),
            ]
        );
        assert_eq!(listed[0].pr_url.as_deref(), Some(PR));
        assert_eq!(
            listed[1].pr_url, None,
            "no app shows it as an open pull request"
        );

        // Once the hub prunes the session, the task still failed.
        let later: Timestamp = "2099-01-01T00:00:00Z".parse().unwrap();
        let pruned = store.prune(&[HostId::new("devbox")], later).unwrap();
        assert!(pruned.contains(&(HostId::new("devbox"), SessionId::new("session-2"))));
        let again = agent_tasks(&mut store, &HashSet::new()).unwrap();
        assert_eq!(
            (again[1].state, again[1].message.clone()),
            (TaskState::Failed, Some(closed))
        );
    }
}
