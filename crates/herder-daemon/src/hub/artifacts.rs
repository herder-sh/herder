//! Artifact bytes committed to disk before a public link is returned.

use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

use anyhow::{Context, Result};
use herder_protocol::{
    ArtifactId, ArtifactPublishRefusal as Refusal, ArtifactVersion, ArtifactVersionId,
    AttachmentData, HostId, MAX_FILE_BYTES, Timestamp,
};
use herder_store::{ArtifactPublication, Store, StoredArtifactVersion};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot, watch};
use ulid::Ulid;

pub(crate) struct Upload {
    pub(super) version: ArtifactVersion,
    pub(super) title: String,
    pub(super) file: AttachmentData,
    pub(super) answer: oneshot::Sender<Result<String, Refusal>>,
}

#[derive(Default)]
pub(crate) struct HostPublications {
    connection: watch::Sender<Option<mpsc::Sender<Upload>>>,
}

impl HostPublications {
    pub(super) fn connect(&self) -> mpsc::Receiver<Upload> {
        let (sender, receiver) = mpsc::channel(4);
        self.connection.send_replace(Some(sender));
        receiver
    }

    pub(crate) async fn publish(
        &self,
        version: ArtifactVersion,
        title: String,
        file: AttachmentData,
    ) -> Result<Option<String>, String> {
        let connection = self.connection.borrow().clone();
        let Some(connection) = connection.filter(|sender| !sender.is_closed()) else {
            return Ok(None);
        };
        let (answer, response) = oneshot::channel();
        connection
            .try_send(Upload {
                version,
                title,
                file,
                answer,
            })
            .map_err(|_| "the hub publication connection is busy or closed".to_owned())?;
        match tokio::time::timeout(Duration::from_secs(30), response).await {
            Ok(Ok(Ok(url))) => Ok(Some(url)),
            Ok(Ok(Err(reason))) => Err(refused(reason).to_owned()),
            _ => Err("the hub did not acknowledge the artifact".to_owned()),
        }
    }
}

/// What an agent should do about the hub refusing its artifact.
fn refused(reason: Refusal) -> &'static str {
    match reason {
        Refusal::Disabled => "the hub no longer publishes artifacts; it stays in this thread",
        Refusal::Forbidden => {
            "the hub refused: this artifact belongs to another host or session; publish a new \
             artifact instead"
        }
        Refusal::Invalid => "the hub refused the artifact as invalid: check its title and size",
        Refusal::Conflict => {
            "the artifact changed since this session last published it; publish a new \
             artifact, or ask the user which version to build on"
        }
        Refusal::Unavailable => "the hub's artifact storage is unavailable; retry later",
    }
}

#[derive(Serialize, Deserialize, PartialEq)]
pub(super) struct Content {
    host: HostId,
    pub(super) title: String,
    pub(super) file: AttachmentData,
}

pub(super) struct Artifacts {
    directory: PathBuf,
    origin: url::Url,
    store: Mutex<Store>,
}

impl Artifacts {
    pub(super) fn open(root: &Path, origin: url::Url) -> Result<Self> {
        let directory = root.join("artifacts");
        std::fs::create_dir_all(&directory)?;
        Ok(Self {
            directory,
            origin,
            store: Mutex::new(Store::open(root.join("db/artifacts.db"))?),
        })
    }

    pub(super) fn publish(
        &self,
        host: HostId,
        version: ArtifactVersion,
        title: String,
        file: AttachmentData,
    ) -> Result<String, Refusal> {
        if !valid_id(version.artifact_id.as_str())
            || !valid_id(version.version_id.as_str())
            || title.trim().is_empty()
            || title.len() > 1024
            || file.data.0.len() > MAX_FILE_BYTES
            || file.attachment.size != file.data.0.len() as u64
        {
            return Err(Refusal::Invalid);
        }

        let link = self
            .origin
            .join(&format!("a/{}", version.artifact_id))
            .map_err(|_| Refusal::Unavailable)?;
        let content = Content { host, title, file };
        let mut store = self.store.lock().map_err(|_| Refusal::Unavailable)?;
        let existing = store
            .artifact_version(&version.artifact_id, &version.version_id)
            .map_err(|_| Refusal::Unavailable)?;
        if let Some(record) = existing {
            let committed = self.read(&record).map_err(|_| Refusal::Unavailable)?;
            return if record.version == version && committed == content {
                Ok(link.to_string())
            } else {
                Err(Refusal::Conflict)
            };
        }
        let head = store
            .artifact_head(&version.artifact_id)
            .map_err(|_| Refusal::Unavailable)?;
        if !version.matches_head(head.as_ref().map(|head| &head.version.version_id)) {
            return Err(Refusal::Conflict);
        }
        if let Some(head) = head {
            let previous = self.read(&head).map_err(|_| Refusal::Unavailable)?;
            if previous.host != content.host || previous.file.session_id != content.file.session_id
            {
                return Err(Refusal::Forbidden);
            }
        }

        // Include both identifiers so another artifact cannot overwrite this version's bytes.
        let storage_ref = format!("{}-{}.json", version.artifact_id, version.version_id);
        let bytes = serde_json::to_vec(&content).map_err(|_| Refusal::Invalid)?;
        crate::data_dir::write_private(&self.directory, &storage_ref, &bytes)
            .map_err(|_| Refusal::Unavailable)?;
        std::fs::File::open(&self.directory)
            .and_then(|directory| directory.sync_all())
            .map_err(|_| Refusal::Unavailable)?;
        let record = StoredArtifactVersion {
            version,
            storage_ref,
            published_at: Timestamp::now(),
            retain_until: None,
        };
        match store
            .publish_artifact_version(&record)
            .map_err(|_| Refusal::Unavailable)?
        {
            ArtifactPublication::Published | ArtifactPublication::AlreadyPublished => {
                Ok(link.to_string())
            }
            _ => Err(Refusal::Conflict),
        }
    }

    pub(super) fn get(
        &self,
        artifact: &str,
        version: Option<&str>,
    ) -> Result<Option<(Content, Vec<StoredArtifactVersion>)>> {
        if !valid_id(artifact) || version.is_some_and(|id| !valid_id(id)) {
            return Ok(None);
        }
        let artifact = ArtifactId::new(artifact);
        let store = self
            .store
            .lock()
            .map_err(|_| anyhow::anyhow!("artifact store unavailable"))?;
        let record = match version {
            Some(id) => store.artifact_version(&artifact, &ArtifactVersionId::new(id))?,
            None => store.artifact_head(&artifact)?,
        };
        record
            .map(|record| {
                let content = self.read(&record)?;
                Ok((content, store.artifact_versions(&artifact)?))
            })
            .transpose()
    }

    fn read(&self, record: &StoredArtifactVersion) -> Result<Content> {
        let path = self.directory.join(&record.storage_ref);
        let bytes = std::fs::read(&path).context("reading artifact content")?;
        Ok(serde_json::from_slice(&bytes)?)
    }
}

fn valid_id(id: &str) -> bool {
    Ulid::from_string(id).is_ok_and(|ulid| ulid.to_string() == id)
}
