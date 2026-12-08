//! Artifact edit requests: the hub routes a person's request to a host they own, queues it
//! while that host is away, and authorizes the versions its editing session publishes. The
//! hub runs no agent; the design is in herder-sh/herder#927.
//!
//! A host says whose edits it runs with `artifact_editors`, its owners. A request targets one
//! of the requester's hosts, and is sent to it whenever it is connected and lists them: once
//! per connection, so a reconnect brings every unfinished edit again and the host answers a
//! duplicate with its status. Until the host starts it, the requester may move it to another
//! host or cancel it. The editing session's publication names the edit; it is allowed only
//! from the session the target host started for it, as the next version after the edit's
//! base, so of two edits from one base only the first advances the head, and the other is
//! marked stale for the requester to retry on the latest version.
//!
//! Requests, their state and each host's editors are kept in one private file in the hub's
//! data directory, rewritten on every change, so a restart loses no queued request.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyhow::{Context, Result};
use herder_protocol::{
    ArtifactEdit, ArtifactEditId, ArtifactEditStatus, ArtifactEditVersion, ArtifactId,
    ArtifactPublishRefusal as Refusal, ArtifactVersion, ArtifactVersionId, HostId,
    MAX_ARTIFACT_EDIT_VERSIONS, PersonId, PromptFile, SessionId, Timestamp,
};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tracing::debug;

use super::artifacts::Artifacts;

/// File in the hub's data directory holding the requests and each host's editors.
const FILE: &str = "artifact-edits.json";

/// Most bytes of a request's text.
#[cfg_attr(not(test), expect(dead_code, reason = "the viewer's chat uses it"))]
pub(super) const MAX_REQUEST_BYTES: usize = 8 * 1024;

/// Most bytes of a host's reply or failure kept for an edit.
const MAX_REPLY_BYTES: usize = 16 * 1024;

/// Most requests kept; the oldest closed ones go first.
const KEPT: usize = 1000;

/// A person's edit request and where it stands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Edit {
    pub(super) edit_id: ArtifactEditId,
    pub(super) person_id: PersonId,
    pub(super) artifact_id: ArtifactId,
    /// The head when the person asked; the edit's first version must follow it.
    pub(super) base_version_id: ArtifactVersionId,
    /// The host that runs it.
    pub(super) host_id: HostId,
    pub(super) request: String,
    pub(super) requested_at: Timestamp,
    /// The editing session, once the host started it; from then on the edit stays there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) session_id: Option<SessionId>,
    /// The versions the edit published, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) published: Vec<ArtifactVersionId>,
    /// How it ended; `None` while queued or running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) outcome: Option<Outcome>,
}

impl Edit {
    /// Whether it is still to run or running.
    pub(super) fn open(&self) -> bool {
        self.outcome.is_none()
    }

    /// Whether it waits for its host: not started and not ended.
    #[cfg_attr(not(test), expect(dead_code, reason = "the viewer's chat uses it"))]
    pub(super) fn queued(&self) -> bool {
        self.open() && self.session_id.is_none()
    }
}

/// How an edit ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(super) enum Outcome {
    /// The editing session's turn ended.
    Finished {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reply: Option<String>,
    },
    /// Another version landed first: retry on the latest.
    Stale,
    /// The host did not run it, or it failed.
    Failed { message: String },
    /// The person cancelled it before it started.
    Cancelled,
}

/// Why a person's request was refused.
#[cfg_attr(not(test), expect(dead_code, reason = "the viewer's chat uses it"))]
#[derive(Debug, thiserror::Error)]
pub(super) enum Refused {
    #[error("no such artifact or edit")]
    NotFound,
    #[error("a newer version exists; edit the latest one")]
    Stale,
    #[error("none of your hosts runs artifact edits")]
    NoHost,
    #[error("the edit already started on its host")]
    Started,
    #[error("the request is empty or too long")]
    Invalid,
    #[error(transparent)]
    Unavailable(#[from] anyhow::Error),
}

/// A host a person may send edits to.
#[cfg_attr(not(test), expect(dead_code, reason = "the viewer's chat uses it"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct EligibleHost {
    pub(super) host_id: HostId,
    /// Whether it is connected now; requests to it wait until it is otherwise.
    pub(super) online: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    /// Each host's owners, as it last listed them.
    #[serde(default)]
    editors: BTreeMap<HostId, Vec<PersonId>>,
    /// The host each person sent their last request to, selected for the next.
    #[serde(default)]
    last_host: BTreeMap<PersonId, HostId>,
    /// Oldest first.
    #[serde(default)]
    edits: Vec<Edit>,
}

/// A connected host that takes edits.
struct Connection {
    id: u64,
    sender: mpsc::UnboundedSender<ArtifactEditId>,
    /// Edits sent on this connection.
    sent: HashSet<ArtifactEditId>,
}

struct State {
    saved: Saved,
    hosts: HashMap<HostId, Connection>,
    connections: u64,
}

/// The hub's edit requests.
pub(super) struct Edits {
    directory: PathBuf,
    /// The published artifacts, while publishing is on.
    artifacts: tokio::sync::watch::Receiver<Option<Arc<Artifacts>>>,
    state: Mutex<State>,
}

impl Edits {
    /// Opens the requests kept in `root`, for the artifacts `artifacts` holds as an owner's
    /// settings change.
    pub(super) fn open(
        root: &Path,
        artifacts: tokio::sync::watch::Receiver<Option<Arc<Artifacts>>>,
    ) -> Result<Self> {
        let saved = match std::fs::read(root.join(FILE)) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .with_context(|| format!("reading {}", root.join(FILE).display()))?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Saved::default(),
            Err(err) => return Err(err).context("reading the artifact edits"),
        };
        Ok(Self {
            directory: root.to_owned(),
            artifacts,
            state: Mutex::new(State {
                saved,
                hosts: HashMap::new(),
                connections: 0,
            }),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // Every change is saved whole before the lock is released, so a poisoned state is
        // the last one saved or a consistent newer one.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes `state` to disk, then sends every edit now due to a connected host.
    fn commit(&self, state: &mut State) -> Result<()> {
        let saved = &mut state.saved;
        if saved.edits.len() > KEPT {
            let mut excess = saved.edits.len() - KEPT;
            saved.edits.retain(|edit| {
                let drop = excess > 0 && !edit.open();
                excess -= usize::from(drop);
                !drop
            });
        }
        let bytes = serde_json::to_vec(saved)?;
        crate::data_dir::write_private(&self.directory, FILE, &bytes)?;
        dispatch(state);
        Ok(())
    }

    // The host connection's side.

    /// Takes `host`'s connection; returns its id and the edits to send on it as they are
    /// due, starting once the host lists its editors.
    pub(super) fn connect(&self, host: &HostId) -> (u64, mpsc::UnboundedReceiver<ArtifactEditId>) {
        let (sender, receiver) = mpsc::unbounded_channel();
        let mut state = self.lock();
        state.connections += 1;
        let id = state.connections;
        state.hosts.insert(
            host.clone(),
            Connection {
                id,
                sender,
                sent: HashSet::new(),
            },
        );
        (id, receiver)
    }

    /// `host`'s connection `id` closed.
    pub(super) fn disconnect(&self, host: &HostId, id: u64) {
        let mut state = self.lock();
        if state.hosts.get(host).is_some_and(|conn| conn.id == id) {
            state.hosts.remove(host);
        }
    }

    /// `host` runs edits for `people`, its owners.
    pub(super) fn set_editors(&self, host: &HostId, mut people: Vec<PersonId>) -> Result<()> {
        people.sort();
        people.dedup();
        let mut state = self.lock();
        if state.saved.editors.get(host) == Some(&people) {
            dispatch(&mut state);
            return Ok(());
        }
        state.saved.editors.insert(host.clone(), people);
        self.commit(&mut state)
    }

    /// The message that sends `edit_id` to its host; `None` once it is no longer open, or
    /// its base is gone. Reads the artifact.
    pub(super) async fn message(&self, edit_id: &ArtifactEditId) -> Result<Option<ArtifactEdit>> {
        let (edit, requests) = {
            let state = self.lock();
            let Some(edit) = state
                .saved
                .edits
                .iter()
                .find(|edit| &edit.edit_id == edit_id && edit.open())
                .cloned()
            else {
                return Ok(None);
            };
            // Only the same person's requests go with the versions they produced.
            let requests: HashMap<ArtifactVersionId, String> = state
                .saved
                .edits
                .iter()
                .filter(|other| {
                    other.person_id == edit.person_id && other.artifact_id == edit.artifact_id
                })
                .flat_map(|other| {
                    other
                        .published
                        .iter()
                        .map(|version| (version.clone(), other.request.clone()))
                })
                .collect();
            (edit, requests)
        };
        let Some(artifacts) = self.artifacts.borrow().clone() else {
            return Ok(None);
        };
        let Some((content, versions)) = artifacts
            .history(
                &edit.artifact_id,
                &edit.base_version_id,
                MAX_ARTIFACT_EDIT_VERSIONS,
            )
            .await?
        else {
            return Ok(None);
        };
        let name = content
            .file
            .attachment
            .name
            .clone()
            .unwrap_or_else(|| "artifact".to_owned());
        Ok(Some(ArtifactEdit {
            edit_id: edit.edit_id,
            person_id: edit.person_id,
            artifact_id: edit.artifact_id,
            base_version_id: edit.base_version_id,
            title: content.title,
            file: PromptFile {
                name,
                data: content.file.data,
            },
            versions: versions
                .into_iter()
                .map(|(record, title)| ArtifactEditVersion {
                    request: requests.get(&record.version.version_id).cloned(),
                    version_id: record.version.version_id,
                    title,
                    published_at: record.published_at,
                })
                .collect(),
            request: edit.request,
        }))
    }

    /// `host` reports `status` of `edit_id`; ignored unless the edit is open on that host.
    pub(super) fn status(
        &self,
        host: &HostId,
        edit_id: &ArtifactEditId,
        status: ArtifactEditStatus,
    ) -> Result<()> {
        let mut state = self.lock();
        let Some(edit) = state
            .saved
            .edits
            .iter_mut()
            .find(|edit| &edit.edit_id == edit_id && &edit.host_id == host && edit.open())
        else {
            debug!(%host, %edit_id, "ignoring the status of an edit not open on this host");
            return Ok(());
        };
        match status {
            ArtifactEditStatus::Started { session_id } => match &edit.session_id {
                None => edit.session_id = Some(session_id),
                Some(started) if *started == session_id => return Ok(()),
                Some(_) => {
                    debug!(%host, %edit_id, "ignoring a second session for an edit");
                    return Ok(());
                }
            },
            ArtifactEditStatus::Finished { reply } => {
                let reply = reply.map(clip);
                edit.outcome = Some(Outcome::Finished { reply });
            }
            ArtifactEditStatus::Failed { message } => {
                let message = clip(message);
                edit.outcome = Some(Outcome::Failed { message });
            }
        }
        self.commit(&mut state)
    }

    /// Whether `host`'s session `session_id` may publish `version` for `edit_id`: the edit is
    /// running there, in that session, on that artifact, and the version follows the edit's
    /// base or its last version, or is one it published already, retried.
    pub(super) fn authorize(
        &self,
        host: &HostId,
        edit_id: &ArtifactEditId,
        version: &ArtifactVersion,
        session_id: &SessionId,
    ) -> Result<(), Refusal> {
        let state = self.lock();
        let edit = state
            .saved
            .edits
            .iter()
            .find(|edit| &edit.edit_id == edit_id)
            .ok_or(Refusal::Forbidden)?;
        if &edit.host_id != host
            || edit.session_id.as_ref() != Some(session_id)
            || edit.artifact_id != version.artifact_id
        {
            return Err(Refusal::Forbidden);
        }
        if edit.published.contains(&version.version_id) {
            return Ok(());
        }
        if !edit.open() {
            return Err(Refusal::Forbidden);
        }
        let follows = edit.published.last().unwrap_or(&edit.base_version_id);
        if version.base_version_id.as_ref() != Some(follows) {
            return Err(Refusal::Conflict);
        }
        Ok(())
    }

    /// The hub answered `edit_id`'s publication of `version`, authorized by
    /// [`Self::authorize`], with `result`: a new version, or a lost race.
    pub(super) fn published(
        &self,
        edit_id: &ArtifactEditId,
        version: &ArtifactVersionId,
        result: Result<(), Refusal>,
    ) -> Result<()> {
        let mut state = self.lock();
        let Some(edit) = state
            .saved
            .edits
            .iter_mut()
            .find(|edit| &edit.edit_id == edit_id)
        else {
            return Ok(());
        };
        match result {
            Ok(()) if edit.published.contains(version) => return Ok(()),
            Ok(()) => edit.published.push(version.clone()),
            Err(Refusal::Conflict) if edit.open() => edit.outcome = Some(Outcome::Stale),
            Err(_) => return Ok(()),
        }
        self.commit(&mut state)
    }
}

// The requester's side, which the viewer's chat (herder-sh/herder#932) calls once browsers
// sign in; only the tests call it until then.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the viewer's chat calls these once browser sign-in lands"
    )
)]
impl Edits {
    /// The hosts `person` may send edits to, the one their next request goes to by default
    /// first.
    pub(super) fn hosts(&self, person: &PersonId) -> Vec<EligibleHost> {
        let state = self.lock();
        eligible(&state, person)
    }

    /// Asks for `request` on `artifact` from `base`, which must be its head, on `host`, or the
    /// person's default host.
    pub(super) async fn request(
        &self,
        person: &PersonId,
        artifact: &ArtifactId,
        base: &ArtifactVersionId,
        host: Option<&HostId>,
        request: &str,
    ) -> Result<Edit, Refused> {
        let request = request.trim();
        if request.is_empty() || request.len() > MAX_REQUEST_BYTES {
            return Err(Refused::Invalid);
        }
        let Some(artifacts) = self.artifacts.borrow().clone() else {
            return Err(Refused::NotFound);
        };
        match artifacts.head(artifact).await? {
            None => return Err(Refused::NotFound),
            Some(head) if &head != base => return Err(Refused::Stale),
            Some(_) => {}
        }
        let mut state = self.lock();
        let host_id = pick(&state, person, host)?;
        let edit = Edit {
            edit_id: ArtifactEditId::new(ulid::Ulid::generate().to_string()),
            person_id: person.clone(),
            artifact_id: artifact.clone(),
            base_version_id: base.clone(),
            host_id: host_id.clone(),
            request: request.to_owned(),
            requested_at: Timestamp::now(),
            session_id: None,
            published: Vec::new(),
            outcome: None,
        };
        state.saved.last_host.insert(person.clone(), host_id);
        state.saved.edits.push(edit.clone());
        self.commit(&mut state)?;
        Ok(edit)
    }

    /// Moves `person`'s queued edit `edit_id` to `host`.
    pub(super) fn switch(
        &self,
        person: &PersonId,
        edit_id: &ArtifactEditId,
        host: &HostId,
    ) -> Result<Edit, Refused> {
        let mut state = self.lock();
        let host_id = pick(&state, person, Some(host))?;
        let edit = own(&mut state, person, edit_id)?;
        if !edit.queued() {
            return Err(Refused::Started);
        }
        edit.host_id = host_id.clone();
        let edit = edit.clone();
        state.saved.last_host.insert(person.clone(), host_id);
        self.commit(&mut state)?;
        Ok(edit)
    }

    /// Cancels `person`'s queued edit `edit_id`.
    pub(super) fn cancel(
        &self,
        person: &PersonId,
        edit_id: &ArtifactEditId,
    ) -> Result<Edit, Refused> {
        let mut state = self.lock();
        let edit = own(&mut state, person, edit_id)?;
        if !edit.queued() {
            return Err(Refused::Started);
        }
        edit.outcome = Some(Outcome::Cancelled);
        let edit = edit.clone();
        self.commit(&mut state)?;
        Ok(edit)
    }

    /// `person`'s requests on `artifact`, oldest first; no one else's.
    pub(super) fn list(&self, person: &PersonId, artifact: &ArtifactId) -> Vec<Edit> {
        let state = self.lock();
        state
            .saved
            .edits
            .iter()
            .filter(|edit| &edit.person_id == person && &edit.artifact_id == artifact)
            .cloned()
            .collect()
    }
}

/// `text` cut to at most [`MAX_REPLY_BYTES`], on a character boundary: a host's words are
/// kept, so they must not grow the file without bound.
fn clip(mut text: String) -> String {
    if text.len() > MAX_REPLY_BYTES {
        let mut end = MAX_REPLY_BYTES;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push('…');
    }
    text
}

/// `person`'s edit `edit_id`; not found for anyone else's.
fn own<'a>(
    state: &'a mut State,
    person: &PersonId,
    edit_id: &ArtifactEditId,
) -> Result<&'a mut Edit, Refused> {
    state
        .saved
        .edits
        .iter_mut()
        .find(|edit| &edit.edit_id == edit_id && &edit.person_id == person)
        .ok_or(Refused::NotFound)
}

/// The hosts that list `person` as an editor: their last host first, then those online, by
/// id.
fn eligible(state: &State, person: &PersonId) -> Vec<EligibleHost> {
    let last = state.saved.last_host.get(person);
    let mut hosts: Vec<EligibleHost> = state
        .saved
        .editors
        .iter()
        .filter(|(_, people)| people.contains(person))
        .map(|(host_id, _)| EligibleHost {
            host_id: host_id.clone(),
            online: state.hosts.contains_key(host_id),
        })
        .collect();
    hosts.sort_by_key(|host| (Some(&host.host_id) != last, !host.online));
    hosts
}

/// `host` when it is one of `person`'s, or their default host.
fn pick(state: &State, person: &PersonId, host: Option<&HostId>) -> Result<HostId, Refused> {
    let hosts = eligible(state, person);
    match host {
        Some(host) => hosts
            .into_iter()
            .find(|eligible| &eligible.host_id == host)
            .map(|eligible| eligible.host_id),
        None => hosts.into_iter().next().map(|eligible| eligible.host_id),
    }
    .ok_or(Refused::NoHost)
}

/// Sends every open edit to its host when that host is connected, lists the edit's person,
/// and has not been sent it on this connection.
fn dispatch(state: &mut State) {
    let State { saved, hosts, .. } = state;
    for edit in saved.edits.iter().filter(|edit| edit.open()) {
        let Some(conn) = hosts.get_mut(&edit.host_id) else {
            continue;
        };
        let listed = saved
            .editors
            .get(&edit.host_id)
            .is_some_and(|people| people.contains(&edit.person_id));
        if listed && conn.sent.insert(edit.edit_id.clone()) {
            // A closed connection is replaced or removed on its own.
            let _ = conn.sender.send(edit.edit_id.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use herder_protocol::{Attachment, AttachmentData, AttachmentId, Bytes, FILE_MEDIA_TYPE};

    use super::*;

    struct Fixture {
        _tmp: tempfile::TempDir,
        root: PathBuf,
        artifacts: Arc<Artifacts>,
        edits: Edits,
        artifact: ArtifactId,
        first: ArtifactVersionId,
    }

    fn id() -> String {
        ulid::Ulid::generate().to_string()
    }

    /// `artifacts` as the hub's settings hold them.
    fn watch(artifacts: &Arc<Artifacts>) -> tokio::sync::watch::Receiver<Option<Arc<Artifacts>>> {
        tokio::sync::watch::channel(Some(Arc::clone(artifacts))).1
    }

    fn alice() -> PersonId {
        PersonId::new("alice")
    }

    fn bob() -> PersonId {
        PersonId::new("bob")
    }

    fn file(session: &SessionId, html: &str) -> AttachmentData {
        AttachmentData {
            session_id: session.clone(),
            attachment: Attachment {
                attachment_id: AttachmentId::new(id()),
                media_type: FILE_MEDIA_TYPE.to_owned(),
                size: html.len() as u64,
                name: Some("page.html".to_owned()),
            },
            data: Bytes(html.as_bytes().to_vec()),
        }
    }

    impl Fixture {
        /// An artifact with one version, published by another host's session.
        async fn new() -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path().to_owned();
            std::fs::create_dir_all(root.join("db")).unwrap();
            let artifacts = Arc::new(
                Artifacts::open(
                    &root,
                    Arc::new(object_store::memory::InMemory::new()),
                    url::Url::parse("https://web.example.com").unwrap(),
                    None,
                )
                .unwrap(),
            );
            let artifact = ArtifactId::new(id());
            let first = ArtifactVersionId::new(id());
            artifacts
                .publish(
                    HostId::new("author-host"),
                    ArtifactVersion {
                        artifact_id: artifact.clone(),
                        version_id: first.clone(),
                        base_version_id: None,
                    },
                    "Report".to_owned(),
                    file(&SessionId::new("author"), "<p>One</p>"),
                    false,
                )
                .await
                .unwrap();
            let edits = Edits::open(&root, watch(&artifacts)).unwrap();
            Self {
                _tmp: tmp,
                root,
                artifacts,
                edits,
                artifact,
                first,
            }
        }

        fn reopen(&mut self) {
            self.edits = Edits::open(&self.root, watch(&self.artifacts)).unwrap();
        }

        /// Publishes `html` for `edit` from `session` on `host`, as the connection does.
        async fn publish(
            &self,
            host: &HostId,
            edit: &ArtifactEditId,
            session: &SessionId,
            base: &ArtifactVersionId,
            html: &str,
        ) -> Result<ArtifactVersionId, Refusal> {
            let version = ArtifactVersion {
                artifact_id: self.artifact.clone(),
                version_id: ArtifactVersionId::new(id()),
                base_version_id: Some(base.clone()),
            };
            self.edits.authorize(host, edit, &version, session)?;
            let result = self
                .artifacts
                .publish(
                    host.clone(),
                    version.clone(),
                    "Report".to_owned(),
                    file(session, html),
                    true,
                )
                .await
                .map(|_| ());
            self.edits
                .published(edit, &version.version_id, result)
                .unwrap();
            result.map(|()| version.version_id)
        }
    }

    fn drain(receiver: &mut mpsc::UnboundedReceiver<ArtifactEditId>) -> Vec<ArtifactEditId> {
        let mut ids = Vec::new();
        while let Ok(id) = receiver.try_recv() {
            ids.push(id);
        }
        ids
    }

    #[tokio::test]
    async fn a_request_goes_only_to_a_host_that_lists_its_person() {
        let f = Fixture::new().await;
        let (laptop, desktop) = (HostId::new("laptop"), HostId::new("desktop"));
        let (_, mut to_laptop) = f.edits.connect(&laptop);
        let (_, mut to_desktop) = f.edits.connect(&desktop);
        f.edits.set_editors(&laptop, vec![alice()]).unwrap();
        f.edits.set_editors(&desktop, vec![bob()]).unwrap();

        // Alice has one host, which is her default; Bob's is not hers to pick.
        assert_eq!(
            f.edits.hosts(&alice()),
            vec![EligibleHost {
                host_id: laptop.clone(),
                online: true
            }]
        );
        assert!(matches!(
            f.edits
                .request(&alice(), &f.artifact, &f.first, Some(&desktop), "Darker")
                .await,
            Err(Refused::NoHost)
        ));
        let edit = f
            .edits
            .request(&alice(), &f.artifact, &f.first, None, "Darker")
            .await
            .unwrap();
        assert_eq!(edit.host_id, laptop);
        assert_eq!(drain(&mut to_laptop), vec![edit.edit_id.clone()]);
        assert!(drain(&mut to_desktop).is_empty());

        // The message carries the source and the timeline, and only Alice sees the request.
        let message = f.edits.message(&edit.edit_id).await.unwrap().unwrap();
        assert_eq!(message.file.name, "page.html");
        assert_eq!(message.file.data.0, b"<p>One</p>");
        assert_eq!(message.title, "Report");
        assert_eq!(message.versions.len(), 1);
        assert_eq!(message.versions[0].version_id, f.first);
        assert_eq!(message.versions[0].request, None);
        assert_eq!(message.request, "Darker");
        assert_eq!(f.edits.list(&alice(), &f.artifact).len(), 1);
        assert!(f.edits.list(&bob(), &f.artifact).is_empty());

        // A person with no host, and an empty request, are refused.
        assert!(matches!(
            f.edits
                .request(&PersonId::new("carol"), &f.artifact, &f.first, None, "x")
                .await,
            Err(Refused::NoHost)
        ));
        assert!(matches!(
            f.edits
                .request(&alice(), &f.artifact, &f.first, None, "  ")
                .await,
            Err(Refused::Invalid)
        ));
    }

    #[tokio::test]
    async fn a_request_waits_for_its_offline_host_and_survives_a_hub_restart() {
        let mut f = Fixture::new().await;
        let laptop = HostId::new("laptop");
        let (conn, _) = f.edits.connect(&laptop);
        f.edits.set_editors(&laptop, vec![alice()]).unwrap();
        f.edits.disconnect(&laptop, conn);
        assert_eq!(
            f.edits.hosts(&alice()),
            vec![EligibleHost {
                host_id: laptop.clone(),
                online: false
            }]
        );
        let edit = f
            .edits
            .request(&alice(), &f.artifact, &f.first, None, "Darker")
            .await
            .unwrap();
        assert!(edit.queued());

        f.reopen();
        // Nothing goes until the host lists its editors on its new connection.
        let (_, mut to_laptop) = f.edits.connect(&laptop);
        assert!(drain(&mut to_laptop).is_empty());
        f.edits.set_editors(&laptop, vec![alice()]).unwrap();
        assert_eq!(drain(&mut to_laptop), vec![edit.edit_id.clone()]);
        // Once per connection.
        f.edits.set_editors(&laptop, vec![alice()]).unwrap();
        assert!(drain(&mut to_laptop).is_empty());

        // Started, it is sent again on a reconnect; finished, it is not.
        f.edits
            .status(
                &laptop,
                &edit.edit_id,
                ArtifactEditStatus::Started {
                    session_id: SessionId::new("editing"),
                },
            )
            .unwrap();
        let (_, mut again) = f.edits.connect(&laptop);
        f.edits.set_editors(&laptop, vec![alice()]).unwrap();
        assert_eq!(drain(&mut again), vec![edit.edit_id.clone()]);
        f.edits
            .status(
                &laptop,
                &edit.edit_id,
                ArtifactEditStatus::Finished {
                    reply: Some("Done".into()),
                },
            )
            .unwrap();
        let (_, mut later) = f.edits.connect(&laptop);
        f.edits.set_editors(&laptop, vec![alice()]).unwrap();
        assert!(drain(&mut later).is_empty());
        assert_eq!(
            f.edits.list(&alice(), &f.artifact)[0].outcome,
            Some(Outcome::Finished {
                reply: Some("Done".into())
            })
        );
    }

    #[tokio::test]
    async fn a_queued_request_switches_hosts_and_a_started_one_stays() {
        let f = Fixture::new().await;
        let (laptop, desktop) = (HostId::new("laptop"), HostId::new("desktop"));
        let (conn, _) = f.edits.connect(&laptop);
        f.edits.set_editors(&laptop, vec![alice()]).unwrap();
        f.edits.disconnect(&laptop, conn);
        let (_, mut to_desktop) = f.edits.connect(&desktop);
        f.edits.set_editors(&desktop, vec![alice()]).unwrap();
        let edit = f
            .edits
            .request(&alice(), &f.artifact, &f.first, Some(&laptop), "Darker")
            .await
            .unwrap();
        assert!(drain(&mut to_desktop).is_empty());

        // Bob cannot move Alice's edit, nor Alice to a host that is not hers.
        assert!(matches!(
            f.edits.switch(&bob(), &edit.edit_id, &desktop),
            Err(Refused::NoHost | Refused::NotFound)
        ));
        assert!(matches!(
            f.edits
                .switch(&alice(), &edit.edit_id, &HostId::new("stranger")),
            Err(Refused::NoHost)
        ));
        let moved = f.edits.switch(&alice(), &edit.edit_id, &desktop).unwrap();
        assert_eq!(moved.host_id, desktop);
        assert_eq!(drain(&mut to_desktop), vec![edit.edit_id.clone()]);
        // The next request defaults to the host she switched to.
        assert_eq!(f.edits.hosts(&alice())[0].host_id, desktop);

        // The old host's word no longer counts.
        f.edits
            .status(
                &laptop,
                &edit.edit_id,
                ArtifactEditStatus::Started {
                    session_id: SessionId::new("stray"),
                },
            )
            .unwrap();
        assert!(f.edits.list(&alice(), &f.artifact)[0].queued());
        f.edits
            .status(
                &desktop,
                &edit.edit_id,
                ArtifactEditStatus::Started {
                    session_id: SessionId::new("editing"),
                },
            )
            .unwrap();
        assert!(matches!(
            f.edits.switch(&alice(), &edit.edit_id, &laptop),
            Err(Refused::Started)
        ));
        assert!(matches!(
            f.edits.cancel(&alice(), &edit.edit_id),
            Err(Refused::Started)
        ));
    }

    #[test]
    fn a_long_reply_is_clipped_on_a_character_boundary() {
        let clipped = clip("é".repeat(MAX_REPLY_BYTES));
        assert!(clipped.len() <= MAX_REPLY_BYTES + '…'.len_utf8());
        assert!(clipped.ends_with('…'));
        assert_eq!(clip("short".into()), "short");
    }

    #[tokio::test]
    async fn a_cancelled_request_is_never_sent() {
        let f = Fixture::new().await;
        let laptop = HostId::new("laptop");
        let (conn, _) = f.edits.connect(&laptop);
        f.edits.set_editors(&laptop, vec![alice()]).unwrap();
        f.edits.disconnect(&laptop, conn);
        let edit = f
            .edits
            .request(&alice(), &f.artifact, &f.first, None, "Darker")
            .await
            .unwrap();
        assert!(matches!(
            f.edits.cancel(&bob(), &edit.edit_id),
            Err(Refused::NotFound)
        ));
        f.edits.cancel(&alice(), &edit.edit_id).unwrap();
        let (_, mut to_laptop) = f.edits.connect(&laptop);
        f.edits.set_editors(&laptop, vec![alice()]).unwrap();
        assert!(drain(&mut to_laptop).is_empty());
        assert!(f.edits.message(&edit.edit_id).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn of_two_edits_from_one_base_only_the_first_advances_the_head() {
        let f = Fixture::new().await;
        let laptop = HostId::new("laptop");
        let (_, _to_laptop) = f.edits.connect(&laptop);
        f.edits.set_editors(&laptop, vec![alice(), bob()]).unwrap();
        let first = f
            .edits
            .request(&alice(), &f.artifact, &f.first, None, "Darker")
            .await
            .unwrap();
        let second = f
            .edits
            .request(&bob(), &f.artifact, &f.first, None, "Lighter")
            .await
            .unwrap();
        let (one, two) = (SessionId::new("one"), SessionId::new("two"));
        for (edit, session) in [(&first, &one), (&second, &two)] {
            f.edits
                .status(
                    &laptop,
                    &edit.edit_id,
                    ArtifactEditStatus::Started {
                        session_id: session.clone(),
                    },
                )
                .unwrap();
        }

        // A session may publish only for its own edit, from another host not at all.
        let stray = ArtifactVersion {
            artifact_id: f.artifact.clone(),
            version_id: ArtifactVersionId::new(id()),
            base_version_id: Some(f.first.clone()),
        };
        assert_eq!(
            f.edits.authorize(&laptop, &first.edit_id, &stray, &two),
            Err(Refusal::Forbidden)
        );
        assert_eq!(
            f.edits
                .authorize(&HostId::new("desktop"), &first.edit_id, &stray, &one),
            Err(Refusal::Forbidden)
        );

        let won = f
            .publish(&laptop, &first.edit_id, &one, &f.first, "<p>Dark</p>")
            .await
            .unwrap();
        assert_eq!(
            f.publish(&laptop, &second.edit_id, &two, &f.first, "<p>Light</p>")
                .await,
            Err(Refusal::Conflict)
        );
        assert_eq!(
            f.artifacts.head(&f.artifact).await.unwrap(),
            Some(won.clone())
        );
        assert_eq!(
            f.edits.list(&bob(), &f.artifact)[0].outcome,
            Some(Outcome::Stale)
        );
        // The winner may go on from its own version, not from the old base.
        assert_eq!(
            f.publish(&laptop, &first.edit_id, &one, &f.first, "<p>Again</p>")
                .await,
            Err(Refusal::Conflict)
        );
        f.publish(&laptop, &first.edit_id, &one, &won, "<p>Darker</p>")
            .await
            .unwrap();

        // A stale base is refused up front; a retry on the latest goes through, and carries
        // the person's own earlier request with the version it produced, no one else's.
        assert!(matches!(
            f.edits
                .request(&bob(), &f.artifact, &f.first, None, "Lighter")
                .await,
            Err(Refused::Stale)
        ));
        let head = f.artifacts.head(&f.artifact).await.unwrap().unwrap();
        let retry = f
            .edits
            .request(&bob(), &f.artifact, &head, None, "Lighter")
            .await
            .unwrap();
        let message = f.edits.message(&retry.edit_id).await.unwrap().unwrap();
        assert_eq!(message.versions.len(), 3);
        assert!(
            message
                .versions
                .iter()
                .all(|version| version.request.is_none())
        );
        let mine = f
            .edits
            .request(&alice(), &f.artifact, &head, None, "Bolder")
            .await
            .unwrap();
        let message = f.edits.message(&mine.edit_id).await.unwrap().unwrap();
        assert_eq!(message.versions[0].request.as_deref(), Some("Darker"));
        assert_eq!(message.versions[1].request.as_deref(), Some("Darker"));
        assert_eq!(message.versions[2].request, None);
    }
}
