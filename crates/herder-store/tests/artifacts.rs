use std::sync::Barrier;
use std::thread;

use herder_protocol::{ArtifactId, ArtifactVersion, ArtifactVersionId, Timestamp};
use herder_store::{ArtifactPublication, Store, StoredArtifactVersion};
use rusqlite::Connection;

fn record(id: &str, base: Option<&str>) -> StoredArtifactVersion {
    StoredArtifactVersion {
        version: ArtifactVersion {
            artifact_id: ArtifactId::new("demo"),
            version_id: ArtifactVersionId::new(id),
            base_version_id: base.map(ArtifactVersionId::new),
        },
        storage_ref: format!("private/demo/{id}/index.html"),
        published_at: Timestamp::from_second(100).unwrap(),
        retain_until: None,
    }
}

#[test]
fn heads_and_history_survive_reopen_and_retries_preserve_versions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let mut store = Store::open(&path).unwrap();
    let first = record("z", None);
    let mut second = record("a", Some("z"));
    second.retain_until = Some(Timestamp::from_second(200).unwrap());
    let artifact = &first.version.artifact_id;

    assert_eq!(store.artifact_head(artifact).unwrap(), None);
    assert_eq!(
        store.publish_artifact_version(&second).unwrap(),
        ArtifactPublication::HeadConflict { current_head: None }
    );
    assert!(store.artifact_versions(artifact).unwrap().is_empty());
    assert_eq!(
        store.publish_artifact_version(&first).unwrap(),
        ArtifactPublication::Published
    );
    assert_eq!(
        store.publish_artifact_version(&second).unwrap(),
        ArtifactPublication::Published
    );
    drop(store);

    let mut store = Store::open(&path).unwrap();
    assert_eq!(
        store.publish_artifact_version(&first).unwrap(),
        ArtifactPublication::AlreadyPublished
    );
    assert_eq!(
        store.publish_artifact_version(&second).unwrap(),
        ArtifactPublication::AlreadyPublished
    );
    let mut rewritten = second.clone();
    rewritten.storage_ref = "different".into();
    assert_eq!(
        store.publish_artifact_version(&rewritten).unwrap(),
        ArtifactPublication::VersionConflict
    );

    assert_eq!(store.artifact_head(artifact).unwrap(), Some(second.clone()));
    assert_eq!(
        store
            .artifact_version(artifact, &first.version.version_id)
            .unwrap(),
        Some(first.clone())
    );
    assert_eq!(store.artifact_versions(artifact).unwrap(), [second, first]);
    assert_eq!(
        store
            .artifact_version(&ArtifactId::new("another"), &ArtifactVersionId::new("a"))
            .unwrap(),
        None
    );
}

#[test]
fn competing_connections_commit_only_one_edit_of_the_same_base() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let mut store = Store::open(&path).unwrap();
    let first = record("first", None);
    store.publish_artifact_version(&first).unwrap();
    let mut other = Store::open(&path).unwrap();
    let left = record("left", Some("first"));
    let right = record("right", Some("first"));

    let barrier = Barrier::new(2);
    let (a, b) = thread::scope(|scope| {
        let handle = scope.spawn(|| {
            barrier.wait();
            other.publish_artifact_version(&right).unwrap()
        });
        barrier.wait();
        let a = store.publish_artifact_version(&left).unwrap();
        (a, handle.join().unwrap())
    });
    let (winner, loser, conflict) = if a == ArtifactPublication::Published {
        (left, right, b)
    } else {
        assert_eq!(b, ArtifactPublication::Published);
        (right, left, a)
    };
    assert_eq!(
        conflict,
        ArtifactPublication::HeadConflict {
            current_head: Some(winner.version.version_id.clone())
        }
    );

    let artifact = &first.version.artifact_id;
    assert_eq!(store.artifact_head(artifact).unwrap(), Some(winner.clone()));
    assert_eq!(
        other.artifact_versions(artifact).unwrap(),
        [winner, first.clone()]
    );
    assert_eq!(
        store
            .artifact_version(artifact, &loser.version.version_id)
            .unwrap(),
        None
    );
    assert_eq!(
        other
            .publish_artifact_version(&record("new-root", None))
            .unwrap(),
        conflict
    );
}

#[test]
fn failure_to_advance_the_head_rolls_back_the_new_version() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let mut store = Store::open(&path).unwrap();
    let first = record("first", None);
    let edit = record("edit", Some("first"));
    let artifact = &first.version.artifact_id;
    store.publish_artifact_version(&first).unwrap();

    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER reject_head BEFORE UPDATE ON artifact_heads BEGIN
             SELECT RAISE(ABORT, 'head write failed');
         END;",
    )
    .unwrap();
    assert!(store.publish_artifact_version(&edit).is_err());
    assert_eq!(store.artifact_head(artifact).unwrap(), Some(first.clone()));
    assert_eq!(
        store.artifact_versions(artifact).unwrap(),
        std::slice::from_ref(&first)
    );

    conn.execute_batch("DROP TRIGGER reject_head").unwrap();
    assert_eq!(
        store.publish_artifact_version(&edit).unwrap(),
        ArtifactPublication::Published
    );
    assert_eq!(store.artifact_head(artifact).unwrap(), Some(edit));
}

#[test]
fn expiry_removes_past_versions_but_never_a_head_or_an_unexpiring_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let mut store = Store::open(&path).unwrap();
    let at = |second| Some(Timestamp::from_second(second).unwrap());
    let mut a = record("a", None);
    a.retain_until = at(150);
    let mut b = record("b", Some("a"));
    b.retain_until = at(300);
    let mut c = record("c", Some("b"));
    c.retain_until = at(200);
    let mut d = record("d", Some("c"));
    d.retain_until = at(100);
    let mut forever = record("forever", None);
    forever.version.artifact_id = ArtifactId::new("other");
    let mut other_head = record("other-head", Some("forever"));
    other_head.version.artifact_id = ArtifactId::new("other");
    for version in [&a, &b, &c, &d, &forever, &other_head] {
        assert_eq!(
            store.publish_artifact_version(version).unwrap(),
            ArtifactPublication::Published
        );
    }

    assert!(
        store
            .expire_artifact_versions(Timestamp::from_second(149).unwrap())
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store
            .expire_artifact_versions(Timestamp::from_second(200).unwrap())
            .unwrap(),
        [a.clone(), c.clone()]
    );
    drop(store);

    let mut store = Store::open(&path).unwrap();
    let artifact = &a.version.artifact_id;
    b.version.base_version_id = None;
    d.version.base_version_id = None;
    // The head stays even though its own time passed.
    assert_eq!(store.artifact_head(artifact).unwrap(), Some(d.clone()));
    assert_eq!(
        store.artifact_versions(artifact).unwrap(),
        [d.clone(), b.clone()]
    );
    assert_eq!(
        store
            .artifact_version(artifact, &a.version.version_id)
            .unwrap(),
        None
    );
    assert_eq!(
        store.artifact_versions(&ArtifactId::new("other")).unwrap(),
        [other_head, forever]
    );
    assert_eq!(
        store
            .expire_artifact_versions(Timestamp::from_second(1_000).unwrap())
            .unwrap(),
        [b]
    );
    assert_eq!(store.artifact_versions(artifact).unwrap(), [d]);
    let conn = Connection::open(&path).unwrap();
    let dangling: i64 = conn
        .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(dangling, 0);
}

#[test]
fn heads_list_newest_first_and_removing_an_artifact_drops_its_whole_timeline() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let mut store = Store::open(&path).unwrap();
    let first = record("a", None);
    let mut second = record("b", Some("a"));
    second.published_at = Timestamp::from_second(300).unwrap();
    let mut other = record("o", None);
    other.version.artifact_id = ArtifactId::new("other");
    other.published_at = Timestamp::from_second(200).unwrap();
    for version in [&first, &second, &other] {
        assert_eq!(
            store.publish_artifact_version(version).unwrap(),
            ArtifactPublication::Published
        );
    }
    assert_eq!(
        store.artifact_heads().unwrap(),
        [(second.clone(), 2), (other.clone(), 1)]
    );

    let artifact = &first.version.artifact_id;
    assert_eq!(
        store.remove_artifact(artifact).unwrap(),
        [second.clone(), first.clone()]
    );
    assert_eq!(store.artifact_head(artifact).unwrap(), None);
    assert!(store.artifact_versions(artifact).unwrap().is_empty());
    assert_eq!(store.artifact_heads().unwrap(), [(other, 1)]);
    assert!(store.remove_artifact(artifact).unwrap().is_empty());
    // A later version of the removed artifact cannot bring it back.
    assert_eq!(
        store
            .publish_artifact_version(&record("c", Some("b")))
            .unwrap(),
        ArtifactPublication::HeadConflict { current_head: None }
    );
    let conn = Connection::open(&path).unwrap();
    let dangling: i64 = conn
        .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(dangling, 0);
}
