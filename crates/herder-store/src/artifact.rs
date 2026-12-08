//! Hub-owned publication metadata and the compare-and-set for artifact heads.

use herder_protocol::{ArtifactId, ArtifactVersion, ArtifactVersionId, Timestamp};
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};

use crate::{Result, SqlTime, Store};

/// An immutable record of a successfully published version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredArtifactVersion {
    /// Stable artifact ID, version ID and expected prior head.
    pub version: ArtifactVersion,
    /// Opaque locator for the hub's durable file or private object. The caller must commit
    /// the bytes at this locator before publishing the version and preserve their identity.
    pub storage_ref: String,
    /// Publication time, assigned by the caller.
    pub published_at: Timestamp,
    /// Earliest time the hub's retention policy may reclaim the bytes. Absent for indefinite
    /// retention. The store preserves this metadata without scheduling any deletion.
    pub retain_until: Option<Timestamp>,
}

/// Result of comparing a publication to the stored timeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArtifactPublication {
    /// This version was inserted and became the head.
    Published,
    /// The same record already committed, possibly before later versions.
    AlreadyPublished,
    /// The expected base no longer matches. The timeline was left unchanged.
    HeadConflict {
        /// Head observed during the attempt, or none if the artifact does not exist.
        current_head: Option<ArtifactVersionId>,
    },
    /// The version ID is already bound to different metadata for this artifact.
    VersionConflict,
}

impl Store {
    /// Atomically records a new version and advances the head if its base matches.
    ///
    /// An exact retry must reuse every field of the original record. The retry check runs
    /// before the head check so a lost response can be recovered after later publications.
    pub fn publish_artifact_version(
        &mut self,
        record: &StoredArtifactVersion,
    ) -> Result<ArtifactPublication> {
        let version = &record.version;
        let artifact_id = version.artifact_id.as_str();
        let version_id = version.version_id.as_str();

        // Take the writer lock before reading so independent connections agree on the head.
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(existing) = read_version(&tx, &version.artifact_id, &version.version_id)? {
            return Ok(if existing == *record {
                ArtifactPublication::AlreadyPublished
            } else {
                ArtifactPublication::VersionConflict
            });
        }

        let current_head = tx
            .query_row(
                "SELECT version_id FROM artifact_heads WHERE artifact_id = ?1",
                [artifact_id],
                |row| row.get::<_, String>(0).map(ArtifactVersionId::new),
            )
            .optional()?;
        if !version.matches_head(current_head.as_ref()) {
            return Ok(ArtifactPublication::HeadConflict { current_head });
        }

        tx.execute(
            "INSERT INTO artifact_versions
                (artifact_id, version_id, base_version_id, storage_ref, published_at, retain_until)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                artifact_id,
                version_id,
                version
                    .base_version_id
                    .as_ref()
                    .map(ArtifactVersionId::as_str),
                record.storage_ref,
                SqlTime(record.published_at),
                record.retain_until.map(SqlTime),
            ],
        )?;
        tx.execute(
            "INSERT INTO artifact_heads (artifact_id, version_id) VALUES (?1, ?2)
             ON CONFLICT (artifact_id) DO UPDATE SET version_id = excluded.version_id",
            params![artifact_id, version_id],
        )?;
        tx.commit()?;
        Ok(ArtifactPublication::Published)
    }

    /// Reads the current version and its storage reference together in one snapshot.
    pub fn artifact_head(&self, artifact: &ArtifactId) -> Result<Option<StoredArtifactVersion>> {
        Ok(self
            .conn
            .query_row(
                "SELECT artifact_id, version_id, base_version_id, storage_ref, published_at, retain_until
                 FROM artifact_versions WHERE artifact_id = ?1 AND version_id =
                    (SELECT version_id FROM artifact_heads WHERE artifact_id = ?1)",
                [artifact.as_str()],
                read_record,
            )
            .optional()?)
    }

    /// Reads an exact historical version independently of the current head.
    pub fn artifact_version(
        &self,
        artifact: &ArtifactId,
        version: &ArtifactVersionId,
    ) -> Result<Option<StoredArtifactVersion>> {
        read_version(&self.conn, artifact, version)
    }

    /// Lists the timeline from newest to oldest in commit order.
    pub fn artifact_versions(&self, artifact: &ArtifactId) -> Result<Vec<StoredArtifactVersion>> {
        let mut stmt = self.conn.prepare(
            "SELECT artifact_id, version_id, base_version_id, storage_ref, published_at, retain_until
             FROM artifact_versions WHERE artifact_id = ?1 ORDER BY ordinal DESC",
        )?;
        let rows = stmt.query_map([artifact.as_str()], read_record)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Removes every version whose `retain_until` is at or before `now`, except each
    /// artifact's head, and returns them so the caller can then reclaim their bytes.
    ///
    /// A remaining version whose base was removed keeps no base, as the history before it is
    /// gone. An exact retry of such a version's publication then reports
    /// [`ArtifactPublication::VersionConflict`].
    pub fn expire_artifact_versions(
        &mut self,
        now: Timestamp,
    ) -> Result<Vec<StoredArtifactVersion>> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Timestamps are text with varying precision, so they are compared here, not in SQL.
        let expired: Vec<_> = {
            let mut stmt = tx.prepare(
                "SELECT v.artifact_id, v.version_id, v.base_version_id, v.storage_ref,
                        v.published_at, v.retain_until
                 FROM artifact_versions v
                 LEFT JOIN artifact_heads h
                    ON h.artifact_id = v.artifact_id AND h.version_id = v.version_id
                 WHERE v.retain_until IS NOT NULL AND h.version_id IS NULL
                 ORDER BY v.ordinal",
            )?;
            let rows = stmt
                .query_map([], read_record)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows.into_iter()
                .filter(|record| record.retain_until.is_some_and(|at| at <= now))
                .collect()
        };
        for record in &expired {
            let (artifact, version) = (
                record.version.artifact_id.as_str(),
                record.version.version_id.as_str(),
            );
            tx.execute(
                "UPDATE artifact_versions SET base_version_id = NULL
                 WHERE artifact_id = ?1 AND base_version_id = ?2",
                params![artifact, version],
            )?;
            tx.execute(
                "DELETE FROM artifact_versions WHERE artifact_id = ?1 AND version_id = ?2",
                params![artifact, version],
            )?;
        }
        tx.commit()?;
        Ok(expired)
    }

    /// Every artifact's head and how many versions of it are kept, the most recently
    /// published head first.
    pub fn artifact_heads(&self) -> Result<Vec<(StoredArtifactVersion, u32)>> {
        let mut stmt = self.conn.prepare(
            "SELECT v.artifact_id, v.version_id, v.base_version_id, v.storage_ref,
                    v.published_at, v.retain_until,
                    (SELECT count(*) FROM artifact_versions c WHERE c.artifact_id = v.artifact_id)
             FROM artifact_heads h
             JOIN artifact_versions v
                ON v.artifact_id = h.artifact_id AND v.version_id = h.version_id",
        )?;
        let mut heads = stmt
            .query_map([], |row| Ok((read_record(row)?, row.get::<_, u32>(6)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        // Timestamps are text with varying precision, so they are compared here, not in SQL.
        heads.sort_by_key(|(head, _)| std::cmp::Reverse(head.published_at));
        Ok(heads)
    }

    /// Removes an artifact's head and every version of it, and returns the versions, newest
    /// first, so the caller can then reclaim their bytes; none for an artifact with no versions.
    pub fn remove_artifact(&mut self, artifact: &ArtifactId) -> Result<Vec<StoredArtifactVersion>> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let removed = {
            let mut stmt = tx.prepare(
                "SELECT artifact_id, version_id, base_version_id, storage_ref, published_at, retain_until
                 FROM artifact_versions WHERE artifact_id = ?1 ORDER BY ordinal DESC",
            )?;
            stmt.query_map([artifact.as_str()], read_record)?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        tx.execute(
            "DELETE FROM artifact_heads WHERE artifact_id = ?1",
            [artifact.as_str()],
        )?;
        tx.execute(
            "DELETE FROM artifact_versions WHERE artifact_id = ?1",
            [artifact.as_str()],
        )?;
        tx.commit()?;
        Ok(removed)
    }
}

fn read_version(
    conn: &Connection,
    artifact: &ArtifactId,
    version: &ArtifactVersionId,
) -> Result<Option<StoredArtifactVersion>> {
    Ok(conn
        .query_row(
            "SELECT artifact_id, version_id, base_version_id, storage_ref, published_at, retain_until
             FROM artifact_versions WHERE artifact_id = ?1 AND version_id = ?2",
            params![artifact.as_str(), version.as_str()],
            read_record,
        )
        .optional()?)
}

fn read_record(row: &Row<'_>) -> rusqlite::Result<StoredArtifactVersion> {
    Ok(StoredArtifactVersion {
        version: ArtifactVersion {
            artifact_id: ArtifactId::new(row.get::<_, String>(0)?),
            version_id: ArtifactVersionId::new(row.get::<_, String>(1)?),
            base_version_id: row.get::<_, Option<String>>(2)?.map(ArtifactVersionId::new),
        },
        storage_ref: row.get(3)?,
        published_at: row.get::<_, SqlTime>(4)?.0,
        retain_until: row.get::<_, Option<SqlTime>>(5)?.map(|time| time.0),
    })
}
