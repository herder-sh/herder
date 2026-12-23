//! Browser sign-in on the hub's web hostname. A browser asks and shows a code; a signed-in
//! person approves that code from an app or the TUI; then only the browser that asked, by
//! a claim secret it never shows, takes a session once.
//!
//! Only SHA-256 digests of claim and cookie secrets are kept, so neither the sessions file
//! nor memory holds a secret a browser could be impersonated with.

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use anyhow::{Context, Result};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use herder_protocol::{
    BrowserSession, BrowserSessionId, ErrorCode, ErrorInfo, PersonId, Timestamp,
};
use jiff::SignedDuration;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tracing::info;

use super::{conflict, internal, normalize, not_found, random_code};
use crate::data_dir::write_private;

/// How long a browser's request can be approved and claimed.
pub const REQUEST_TTL: SignedDuration = SignedDuration::from_mins(10);

/// How long a claimed browser session lasts.
pub const SESSION_TTL: SignedDuration = SignedDuration::from_hours(30 * 24);

/// The most requests waiting at once. Anyone who reaches the web hostname can start one.
const MAX_PENDING: usize = 256;

/// Characters in a request's display code.
const CODE_LEN: usize = 8;

/// Random bytes in a claim or cookie secret.
const SECRET_BYTES: usize = 32;

const FILE: &str = "browser_sessions.json";

/// A browser's new request, answering its start.
#[derive(Debug)]
pub struct Started {
    /// The code the browser shows for a person to approve.
    pub code: String,
    /// The secret only the browser holds, with which it claims the session.
    pub claim: String,
    /// When the request can no longer be approved or claimed.
    pub expires_at: Timestamp,
}

/// A request as a person confirms it before approving.
#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    /// The web hostname the browser asked on.
    pub hostname: String,
    /// The browser, from its user agent.
    pub client: String,
    /// When the browser asked.
    pub started_at: Timestamp,
    /// When the request expires.
    pub expires_at: Timestamp,
}

/// A claim's answer while its request is open.
#[derive(Debug)]
pub enum Claim {
    /// Nobody has approved it yet; the browser keeps showing `code`.
    Waiting { code: String, expires_at: Timestamp },
    /// Approved; the browser keeps `cookie` and is signed in as the session.
    Signed {
        cookie: String,
        session: BrowserSession,
    },
}

struct Pending {
    /// The code as shown.
    code: String,
    claim: [u8; 32],
    hostname: String,
    client: String,
    started_at: Timestamp,
    expires_at: Timestamp,
    approved_by: Option<PersonId>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Stored {
    #[serde(flatten)]
    session: BrowserSession,
    /// The hex SHA-256 of the session's cookie.
    cookie: String,
}

#[derive(Default)]
struct State {
    /// Open requests by their normalized code.
    pending: HashMap<String, Pending>,
    sessions: Vec<Stored>,
}

/// The hub's browser requests and sessions.
pub struct BrowserLogins {
    dir: PathBuf,
    state: Mutex<State>,
}

impl BrowserLogins {
    /// Loads the sessions from `<dir>/browser_sessions.json`; a missing file means none.
    pub fn open(dir: &Path) -> Result<Self> {
        let path = dir.join(FILE);
        let sessions = match std::fs::read(&path) {
            Ok(json) => serde_json::from_slice(&json)
                .with_context(|| format!("reading {}", path.display()))?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(err) => return Err(err).with_context(|| format!("reading {}", path.display())),
        };
        Ok(Self {
            dir: dir.to_owned(),
            state: Mutex::new(State {
                pending: HashMap::new(),
                sessions,
            }),
        })
    }

    /// Opens a request from a browser on `hostname`, described by `client`.
    pub fn start(
        &self,
        hostname: &str,
        client: &str,
        now: Timestamp,
    ) -> Result<Started, ErrorInfo> {
        let expires_at = now.checked_add(REQUEST_TTL).map_err(|err| internal(&err))?;
        let claim = secret()?;
        let mut state = self.lock();
        state.pending.retain(|_, pending| pending.expires_at > now);
        if state.pending.len() >= MAX_PENDING {
            return Err(ErrorInfo {
                code: ErrorCode::Conflict,
                message: "too many browsers are waiting to sign in; try again in a few minutes"
                    .into(),
            });
        }
        // A short code drawn twice would let a second browser take the first's approval.
        let code = loop {
            let code = random_code(CODE_LEN, 4).map_err(|err| internal(&err))?;
            if !state.pending.contains_key(&normalize(&code)) {
                break code;
            }
        };
        state.pending.insert(
            normalize(&code),
            Pending {
                code: code.clone(),
                claim: digest(&claim),
                hostname: hostname.to_owned(),
                client: client.to_owned(),
                started_at: now,
                expires_at,
                approved_by: None,
            },
        );
        Ok(Started {
            code,
            claim,
            expires_at,
        })
    }

    /// The open, unapproved request showing `code`.
    pub fn inspect(&self, code: &str, now: Timestamp) -> Result<Request, ErrorInfo> {
        let state = self.lock();
        let pending = open(&state, code, now)?;
        Ok(Request {
            hostname: pending.hostname.clone(),
            client: pending.client.clone(),
            started_at: pending.started_at,
            expires_at: pending.expires_at,
        })
    }

    /// Approves the request showing `code` for `person_id`, who confirmed `hostname` and
    /// `expires_at` as `inspect` gave them. The caller has checked the person's assertion.
    pub fn approve(
        &self,
        code: &str,
        person_id: &PersonId,
        hostname: &str,
        expires_at: Timestamp,
        now: Timestamp,
    ) -> Result<(), ErrorInfo> {
        let mut state = self.lock();
        let pending = open(&state, code, now)?;
        if pending.hostname != hostname || pending.expires_at != expires_at {
            return Err(conflict(
                "that sign-in is not the one you confirmed; look at the browser again",
            ));
        }
        if let Some(pending) = state.pending.get_mut(&normalize(code)) {
            pending.approved_by = Some(person_id.clone());
        }
        info!(%person_id, "browser sign-in approved");
        Ok(())
    }

    /// Claims the request opened with the secret `claim`: once approved, the first claim
    /// takes the session and the request closes.
    pub fn claim(&self, claim: &str, now: Timestamp) -> Result<Claim, ErrorInfo> {
        let claim = digest(claim);
        let mut state = self.lock();
        state.pending.retain(|_, pending| pending.expires_at > now);
        let Some((key, pending)) = state
            .pending
            .iter()
            .find(|(_, pending)| pending.claim == claim)
        else {
            return Err(gone());
        };
        let Some(person_id) = pending.approved_by.clone() else {
            return Ok(Claim::Waiting {
                code: pending.code.clone(),
                expires_at: pending.expires_at,
            });
        };
        let (key, hostname, client) = (
            key.clone(),
            pending.hostname.clone(),
            pending.client.clone(),
        );
        let cookie = secret()?;
        let session = BrowserSession {
            session_id: BrowserSessionId::new(ulid::Ulid::generate().to_string()),
            person_id,
            hostname,
            client,
            created_at: now,
            expires_at: now.checked_add(SESSION_TTL).map_err(|err| internal(&err))?,
        };
        let mut sessions = live(&state.sessions, now);
        sessions.push(Stored {
            session: session.clone(),
            cookie: hex(&digest(&cookie)),
        });
        self.save(&sessions)?;
        state.sessions = sessions;
        state.pending.remove(&key);
        info!(session_id = %session.session_id, person_id = %session.person_id, "browser signed in");
        Ok(Claim::Signed { cookie, session })
    }

    /// The live session `cookie` names on `hostname`.
    pub fn session(&self, cookie: &str, hostname: &str, now: Timestamp) -> Option<BrowserSession> {
        let cookie = hex(&digest(cookie));
        self.lock()
            .sessions
            .iter()
            .find(|stored| {
                stored.cookie == cookie
                    && stored.session.hostname == hostname
                    && stored.session.expires_at > now
            })
            .map(|stored| stored.session.clone())
    }

    /// Ends the session `cookie` names, as its browser signs out. Ending none is fine.
    pub fn sign_out(&self, cookie: &str, now: Timestamp) -> Result<(), ErrorInfo> {
        let cookie = hex(&digest(cookie));
        self.remove(now, |stored| stored.cookie == cookie).map(drop)
    }

    /// The live sessions, all of them or only `person_id`'s.
    pub fn list(&self, person_id: Option<&PersonId>, now: Timestamp) -> Vec<BrowserSession> {
        live(&self.lock().sessions, now)
            .into_iter()
            .map(|stored| stored.session)
            .filter(|session| person_id.is_none_or(|person_id| &session.person_id == person_id))
            .collect()
    }

    /// Revokes the live session `session_id`, any or only one of `person_id`'s.
    pub fn revoke(
        &self,
        session_id: &BrowserSessionId,
        person_id: Option<&PersonId>,
        now: Timestamp,
    ) -> Result<(), ErrorInfo> {
        let removed = self.remove(now, |stored| {
            &stored.session.session_id == session_id
                && person_id.is_none_or(|person_id| &stored.session.person_id == person_id)
        })?;
        if !removed {
            return Err(not_found("no such browser session"));
        }
        info!(%session_id, "browser session revoked");
        Ok(())
    }

    /// Ends `person_id`'s sessions and closes the requests they approved, as they leave.
    pub fn revoke_person(&self, person_id: &PersonId, now: Timestamp) -> Result<(), ErrorInfo> {
        self.lock()
            .pending
            .retain(|_, pending| pending.approved_by.as_ref() != Some(person_id));
        self.remove(now, |stored| &stored.session.person_id == person_id)
            .map(drop)
    }

    /// Removes the sessions `matches` picks, and expired ones; whether it picked any live one.
    fn remove(&self, now: Timestamp, matches: impl Fn(&Stored) -> bool) -> Result<bool, ErrorInfo> {
        let mut state = self.lock();
        let live = live(&state.sessions, now);
        let kept: Vec<Stored> = live.iter().filter(|s| !matches(s)).cloned().collect();
        if kept.len() == state.sessions.len() {
            return Ok(false);
        }
        self.save(&kept)?;
        let removed = kept.len() < live.len();
        state.sessions = kept;
        Ok(removed)
    }

    fn save(&self, sessions: &[Stored]) -> Result<(), ErrorInfo> {
        let saved = serde_json::to_vec_pretty(sessions)
            .context("encoding the browser sessions file")
            .and_then(|json| write_private(&self.dir, FILE, &json))
            .and_then(|()| {
                File::open(&self.dir)
                    .and_then(|dir| dir.sync_all())
                    .with_context(|| format!("syncing {}", self.dir.display()))
            });
        saved.map_err(|err| internal(&format!("cannot save the browser sessions: {err:#}")))
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // Every update swaps in a fully built value, so a poisoned state is still consistent.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The open request showing `code` that nobody has approved yet.
fn open<'a>(state: &'a State, code: &str, now: Timestamp) -> Result<&'a Pending, ErrorInfo> {
    state
        .pending
        .get(&normalize(code))
        .filter(|pending| pending.expires_at > now && pending.approved_by.is_none())
        .ok_or_else(|| not_found("no browser is waiting to sign in with that code"))
}

fn live(sessions: &[Stored], now: Timestamp) -> Vec<Stored> {
    sessions
        .iter()
        .filter(|stored| stored.session.expires_at > now)
        .cloned()
        .collect()
}

fn gone() -> ErrorInfo {
    not_found("this sign-in has ended; start again")
}

fn secret() -> Result<String, ErrorInfo> {
    let mut bytes = [0u8; SECRET_BYTES];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| internal(&"the system random number generator failed"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn digest(secret: &str) -> [u8; 32] {
    Sha256::digest(secret.as_bytes()).into()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    const HOST: &str = "hub.example.test";

    fn now() -> Timestamp {
        "2026-10-03T12:00:00Z".parse().unwrap()
    }

    fn at(minutes: i64) -> Timestamp {
        now()
            .checked_add(SignedDuration::from_mins(minutes))
            .unwrap()
    }

    fn alice() -> PersonId {
        PersonId::new("01J9ALICE")
    }

    fn bob() -> PersonId {
        PersonId::new("01J9BOB")
    }

    fn logins() -> (tempfile::TempDir, BrowserLogins) {
        let dir = tempfile::tempdir().unwrap();
        let logins = BrowserLogins::open(dir.path()).unwrap();
        (dir, logins)
    }

    fn approved(logins: &BrowserLogins, person: &PersonId) -> Started {
        let started = logins.start(HOST, "Safari on macOS", now()).unwrap();
        let request = logins.inspect(&started.code, now()).unwrap();
        logins
            .approve(
                &started.code,
                person,
                &request.hostname,
                request.expires_at,
                now(),
            )
            .unwrap();
        started
    }

    fn signed(logins: &BrowserLogins, person: &PersonId) -> (String, BrowserSession) {
        let started = approved(logins, person);
        match logins.claim(&started.claim, at(1)).unwrap() {
            Claim::Signed { cookie, session } => (cookie, session),
            Claim::Waiting { .. } => panic!("an approved request waits"),
        }
    }

    #[test]
    fn an_approved_request_signs_its_browser_in_once() {
        let (_dir, logins) = logins();
        let started = logins.start(HOST, "Safari on macOS", now()).unwrap();
        assert_eq!(
            logins.inspect(&started.code.to_lowercase(), now()).unwrap(),
            Request {
                hostname: HOST.into(),
                client: "Safari on macOS".into(),
                expires_at: at(10),
                started_at: now(),
            }
        );
        let Claim::Waiting { code, expires_at } = logins.claim(&started.claim, now()).unwrap()
        else {
            panic!("an unapproved request signed in");
        };
        assert_eq!((code.as_str(), expires_at), (started.code.as_str(), at(10)));
        logins
            .approve(&started.code, &alice(), HOST, at(10), now())
            .unwrap();
        let Claim::Signed { cookie, session } = logins.claim(&started.claim, at(1)).unwrap() else {
            panic!("an approved request waits");
        };
        assert_eq!(session.person_id, alice());
        assert_eq!(session.hostname, HOST);
        assert_eq!(session.created_at, at(1));
        assert_eq!(logins.session(&cookie, HOST, at(2)), Some(session));
        // Replayed, the claim finds nothing.
        let replay = logins.claim(&started.claim, at(2)).unwrap_err();
        assert_eq!(replay.code, ErrorCode::NotFound);
    }

    #[test]
    fn an_approved_code_cannot_be_inspected_or_approved_again() {
        let (_dir, logins) = logins();
        let started = approved(&logins, &alice());
        let inspect = logins.inspect(&started.code, now()).unwrap_err();
        assert_eq!(inspect.code, ErrorCode::NotFound);
        let again = logins
            .approve(&started.code, &bob(), HOST, at(10), now())
            .unwrap_err();
        assert_eq!(again.code, ErrorCode::NotFound);
        let Claim::Signed { session, .. } = logins.claim(&started.claim, now()).unwrap() else {
            panic!("an approved request waits");
        };
        assert_eq!(session.person_id, alice(), "the second approval took over");
    }

    #[test]
    fn approval_must_match_what_was_confirmed() {
        let (_dir, logins) = logins();
        let started = logins.start(HOST, "Firefox on Linux", now()).unwrap();
        let host = logins
            .approve(&started.code, &alice(), "evil.example.test", at(10), now())
            .unwrap_err();
        assert_eq!(host.code, ErrorCode::Conflict);
        let expiry = logins
            .approve(&started.code, &alice(), HOST, at(9), now())
            .unwrap_err();
        assert_eq!(expiry.code, ErrorCode::Conflict);
        assert!(matches!(
            logins.claim(&started.claim, now()),
            Ok(Claim::Waiting { .. })
        ));
    }

    #[test]
    fn the_code_alone_cannot_claim() {
        let (_dir, logins) = logins();
        let started = approved(&logins, &alice());
        for wrong in [started.code.as_str(), "", "not-the-secret"] {
            assert_eq!(
                logins.claim(wrong, now()).unwrap_err().code,
                ErrorCode::NotFound
            );
        }
        assert!(matches!(
            logins.claim(&started.claim, now()),
            Ok(Claim::Signed { .. })
        ));
    }

    #[test]
    fn a_request_expires() {
        let (_dir, logins) = logins();
        let started = logins.start(HOST, "Safari on macOS", now()).unwrap();
        let late = logins.inspect(&started.code, at(10)).unwrap_err();
        assert_eq!(late.code, ErrorCode::NotFound);
        let late = logins
            .approve(&started.code, &alice(), HOST, at(10), at(10))
            .unwrap_err();
        assert_eq!(late.code, ErrorCode::NotFound);

        let approved = approved(&logins, &alice());
        let late = logins.claim(&approved.claim, at(10)).unwrap_err();
        assert_eq!(late.code, ErrorCode::NotFound);
    }

    #[test]
    fn a_session_expires_and_holds_only_on_its_hostname() {
        let (_dir, logins) = logins();
        let (cookie, session) = signed(&logins, &alice());
        assert_eq!(logins.session(&cookie, "other.example.test", at(2)), None);
        assert_eq!(logins.session("forged", HOST, at(2)), None);
        let end = session.expires_at;
        let before = end.checked_sub(SignedDuration::from_secs(1)).unwrap();
        assert!(logins.session(&cookie, HOST, before).is_some());
        assert_eq!(logins.session(&cookie, HOST, end), None);
        assert!(logins.list(None, end).is_empty());
    }

    #[test]
    fn concurrent_claims_sign_in_once() {
        let (_dir, logins) = logins();
        let logins = Arc::new(logins);
        let started = approved(&logins, &alice());
        let claims: Vec<_> = (0..16)
            .map(|_| {
                let logins = Arc::clone(&logins);
                let claim = started.claim.clone();
                std::thread::spawn(move || logins.claim(&claim, at(1)))
            })
            .collect();
        let signed = claims
            .into_iter()
            .map(|claim| claim.join().unwrap())
            .filter(|claim| matches!(claim, Ok(Claim::Signed { .. })))
            .count();
        assert_eq!(signed, 1);
        assert_eq!(logins.list(None, at(1)).len(), 1);
    }

    #[test]
    fn members_list_and_revoke_only_their_own() {
        let (_dir, logins) = logins();
        let (alice_cookie, alice_session) = signed(&logins, &alice());
        let (bob_cookie, bob_session) = signed(&logins, &bob());
        assert_eq!(logins.list(Some(&bob()), at(2)), vec![bob_session.clone()]);
        assert_eq!(logins.list(None, at(2)).len(), 2);

        let theirs = logins
            .revoke(&alice_session.session_id, Some(&bob()), at(2))
            .unwrap_err();
        assert_eq!(theirs.code, ErrorCode::NotFound);
        assert!(logins.session(&alice_cookie, HOST, at(2)).is_some());

        logins
            .revoke(&bob_session.session_id, Some(&bob()), at(2))
            .unwrap();
        assert_eq!(logins.session(&bob_cookie, HOST, at(2)), None);
        // An owner revokes anyone's.
        logins
            .revoke(&alice_session.session_id, None, at(2))
            .unwrap();
        assert_eq!(logins.session(&alice_cookie, HOST, at(2)), None);
        let again = logins
            .revoke(&alice_session.session_id, None, at(2))
            .unwrap_err();
        assert_eq!(again.code, ErrorCode::NotFound);
    }

    #[test]
    fn signing_out_ends_only_that_session() {
        let (_dir, logins) = logins();
        let (first, _) = signed(&logins, &alice());
        let (second, _) = signed(&logins, &alice());
        logins.sign_out(&first, at(2)).unwrap();
        logins.sign_out(&first, at(2)).unwrap();
        assert_eq!(logins.session(&first, HOST, at(2)), None);
        assert!(logins.session(&second, HOST, at(2)).is_some());
    }

    #[test]
    fn removing_a_person_ends_their_sessions_and_approvals() {
        let (_dir, logins) = logins();
        let (cookie, _) = signed(&logins, &alice());
        let (bob_cookie, _) = signed(&logins, &bob());
        let waiting = approved(&logins, &alice());
        logins.revoke_person(&alice(), at(2)).unwrap();
        assert_eq!(logins.session(&cookie, HOST, at(2)), None);
        assert!(logins.session(&bob_cookie, HOST, at(2)).is_some());
        let claim = logins.claim(&waiting.claim, at(2)).unwrap_err();
        assert_eq!(claim.code, ErrorCode::NotFound);
    }

    #[test]
    fn sessions_survive_a_restart_without_their_secrets_on_disk() {
        let (dir, logins) = logins();
        let (cookie, session) = signed(&logins, &alice());
        drop(logins);
        let file = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(!file.contains(&cookie));
        let logins = BrowserLogins::open(dir.path()).unwrap();
        assert_eq!(logins.session(&cookie, HOST, at(2)), Some(session));
    }

    #[test]
    fn waiting_requests_are_capped() {
        let (_dir, logins) = logins();
        for _ in 0..MAX_PENDING {
            logins.start(HOST, "curl", now()).unwrap();
        }
        let full = logins.start(HOST, "curl", now()).unwrap_err();
        assert_eq!(full.code, ErrorCode::Conflict);
        // Expired ones make room.
        logins.start(HOST, "curl", at(10)).unwrap();
    }
}
