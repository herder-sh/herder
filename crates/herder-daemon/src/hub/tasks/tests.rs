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
