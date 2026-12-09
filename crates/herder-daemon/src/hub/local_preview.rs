//! `herder artifact preview`: a file shown on localhost by the hub's own web viewer, as a
//! published artifact is, in a throwaway artifact store. Each save of the file becomes a new
//! version, so a reload shows the latest.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, bail};
use herder_protocol::{
    ArtifactId, ArtifactVersion, ArtifactVersionId, Attachment, AttachmentData, AttachmentId,
    Bytes, FILE_MEDIA_TYPE, HostId, MAX_FILE_BYTES, SessionId,
};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tracing::warn;
use ulid::Ulid;

use super::artifacts::Artifacts;

/// How often the file is checked for a save.
const POLL: Duration = Duration::from_millis(250);

/// Serves `file` on `listener` until `shutdown`. Returns the page's link and the task that
/// serves it, which ends once `shutdown` is cancelled.
pub async fn preview(
    file: PathBuf,
    listener: TcpListener,
    shutdown: CancellationToken,
) -> Result<(String, JoinHandle<()>)> {
    let origin = url::Url::parse(&format!("http://{}", listener.local_addr()?))?;
    let store = tempfile::tempdir()?;
    std::fs::create_dir(store.path().join("db"))?;
    let id = ArtifactId::new(Ulid::generate().to_string());
    let url = origin.join(&format!("a/{id}"))?.to_string();
    let objects =
        super::artifact_storage::open(&crate::config::ArtifactStorage::Disk, store.path())?;
    let artifacts = Arc::new(Artifacts::open(store.path(), objects, origin, None)?);
    let mut watched = Watched {
        id,
        head: None,
        seen: None,
        file,
    };
    watched.publish(&artifacts).await?;
    let task = tokio::spawn(async move {
        let state = Arc::new(super::web::WebState::default());
        state.artifacts.send_replace(Some(Arc::clone(&artifacts)));
        let serve = tokio::spawn(super::web::serve(listener, state, shutdown.clone()));
        loop {
            tokio::select! {
                () = shutdown.cancelled() => break,
                () = tokio::time::sleep(POLL) => {}
            }
            if let Err(err) = watched.publish(&artifacts).await {
                warn!("cannot preview {}: {err:#}", watched.file.display());
            }
        }
        if let Err(err) = serve.await {
            warn!("artifact preview server stopped: {err}");
        }
        drop(store);
    });
    Ok((url, task))
}

struct Watched {
    file: PathBuf,
    id: ArtifactId,
    head: Option<ArtifactVersionId>,
    /// The modification time and length last published.
    seen: Option<(SystemTime, u64)>,
}

impl Watched {
    /// Publishes the file as a new version when it changed since the last.
    async fn publish(&mut self, artifacts: &Artifacts) -> Result<()> {
        let metadata = tokio::fs::metadata(&self.file)
            .await
            .with_context(|| format!("reading {}", self.file.display()))?;
        let stamp = (metadata.modified()?, metadata.len());
        if self.seen == Some(stamp) {
            return Ok(());
        }
        let data = tokio::fs::read(&self.file)
            .await
            .with_context(|| format!("reading {}", self.file.display()))?;
        let name = name(&self.file);
        let data = crate::artifact_web::prepare_file(&name, data)
            .map_err(|err| anyhow::anyhow!("{} {err}", self.file.display()))?;
        if data.len() > MAX_FILE_BYTES {
            bail!(
                "{} is {} bytes, over the {MAX_FILE_BYTES}-byte limit for an artifact",
                self.file.display(),
                data.len()
            );
        }
        let version = ArtifactVersion {
            artifact_id: self.id.clone(),
            version_id: ArtifactVersionId::new(Ulid::generate().to_string()),
            base_version_id: self.head.clone(),
        };
        let file = AttachmentData {
            session_id: SessionId::new("preview"),
            attachment: Attachment {
                attachment_id: AttachmentId::new(Ulid::generate().to_string()),
                media_type: FILE_MEDIA_TYPE.to_owned(),
                size: data.len() as u64,
                name: Some(name.clone()),
            },
            data: Bytes(data),
        };
        artifacts
            .publish(HostId::new("preview"), version.clone(), name, file, false)
            .await
            .map_err(|refusal| anyhow::anyhow!("the preview store refused it: {refusal:?}"))?;
        self.head = Some(version.version_id);
        self.seen = Some(stamp);
        Ok(())
    }
}

fn name(file: &Path) -> String {
    file.file_name().map_or_else(
        || "artifact".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    use super::*;

    async fn get(url: &str) -> String {
        let url = url::Url::parse(url).unwrap();
        let mut socket = TcpStream::connect(url.socket_addrs(|| None).unwrap()[0])
            .await
            .unwrap();
        let target = match url.query() {
            Some(query) => format!("{}?{query}", url.path()),
            None => url.path().to_owned(),
        };
        socket
            .write_all(format!("GET {target} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let mut response = String::new();
        socket.read_to_string(&mut response).await.unwrap();
        response
    }

    #[tokio::test]
    async fn serves_the_file_in_the_published_viewer_and_follows_saves() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("report.html");
        std::fs::write(
            &file,
            "<p class=\"p-4 text-sm\"><i data-lucide=check></i>First draft</p>",
        )
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let shutdown = CancellationToken::new();
        let (url, task) = preview(file.clone(), listener, shutdown.clone())
            .await
            .unwrap();

        let viewer = get(&url).await;
        assert!(viewer.starts_with("HTTP/1.1 200"), "{viewer}");
        assert!(viewer.contains("sandbox='allow-scripts'"));
        assert!(viewer.contains("report.html"));
        let page = get(&format!("{url}?view=preview")).await;
        assert!(page.contains("content-security-policy: sandbox allow-scripts"));
        assert!(page.contains(".p-4 {"));
        assert!(page.contains("lucide-check"));
        assert!(page.contains("First draft"));

        std::fs::write(&file, "<p>Second draft, longer</p>").unwrap();
        let mut latest = String::new();
        for _ in 0..40 {
            latest = get(&format!("{url}?view=preview")).await;
            if latest.contains("Second draft") {
                break;
            }
            tokio::time::sleep(POLL).await;
        }
        assert!(latest.contains("Second draft"), "{latest}");
        assert!(get(&url).await.contains("Version 2"));

        shutdown.cancel();
        task.await.unwrap();
    }
}
