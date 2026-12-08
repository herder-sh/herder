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
