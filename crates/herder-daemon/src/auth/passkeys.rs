//! Passkey ceremonies for [`PASSKEY_RP_ID`], verified offline by webauthn-rs against the public
//! keys the daemon stores.
//!
//! A key is kept, and travels, as WebAuthn defines it: the credential id and the COSE_Key from
//! the authenticator data ([`Key`]). webauthn-rs's own credential is rebuilt from it for each
//! verification, never stored.
//!
//! Every challenge is minted here, works once and expires after [`PASSKEY_CHALLENGE_SECS`]; an
//! assertion or registration names its challenge in its client data, which is how it finds its
//! ceremony. Challenges live in memory only, so a restart voids them.
//!
//! An assertion signs its challenge bound to the connection ([`bind_passkey_challenge`]): to
//! this daemon's certificate and the certificate of the device that asked for it. It is
//! accepted only from a connection with that device's certificate, so an assertion a fake
//! daemon relayed here, or one handed in by another device, verifies nowhere. Registrations
//! sign the creation challenge itself.
//!
//! A claim, a merge of a duplicate person, or trusting your devices may sign several daemons'
//! challenges at once ([`Passkeys::verify_batch`]): what lets one Face ID claim, merge or trust
//! on every machine. The
//! signed challenge is then the daemons' bound challenges, each [`CHALLENGE_LEN`] bytes, one
//! after the other. A daemon accepts it only when its own is among them, unexpired and unused,
//! and uses it up; every other check is the same. Any other assertion signs exactly one bound
//! challenge of this daemon's.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use herder_protocol::{
    ErrorCode, ErrorInfo, PASSKEY_CHALLENGE_SECS, PASSKEY_RP_ID, PasskeyAssertion,
    PasskeyChallenge, PasskeyCreation, PasskeyKey, PasskeyRegistration, PersonId, Timestamp,
    bind_passkey_challenge,
};
use serde::{Deserialize, Serialize};
use serde_cbor_2::Value;
use tracing::debug;
use url::Url;
use uuid::Uuid;
use webauthn_rs::Webauthn;
use webauthn_rs::prelude::{
    AttestationFormat, AuthenticationResult, COSEKey, COSEKeyType, Credential,
    DiscoverableAuthentication, DiscoverableKey, ParsedAttestation, Passkey,
    PasskeyRegistration as Registering, PublicKeyCredential, RegisterPublicKeyCredential,
};
use webauthn_rs_proto::{RegisteredExtensions, UserVerificationPolicy};

/// How long a challenge stays valid.
const TTL: Duration = Duration::from_secs(PASSKEY_CHALLENGE_SECS);

/// The origin the platform's passkey API reports for an app associated with [`PASSKEY_RP_ID`].
const ORIGIN: &str = "https://herder.sh";

/// The web app's origin, a subdomain of [`PASSKEY_RP_ID`], whose browser signs with the same
/// passkeys (spec: docs/specs/web-app.md). No other subdomain is accepted.
const WEB_APP_ORIGIN: &str = "https://app.herder.sh";

/// Backup eligible, in the authenticator data's flags.
const BACKUP_ELIGIBLE: u8 = 0x08;

/// Backed up, in the authenticator data's flags.
const BACKED_UP: u8 = 0x10;

/// The length of a bound challenge, a SHA-256, and so of each in a batch.
const CHALLENGE_LEN: usize = 32;

/// Offset of the flags in the authenticator data, after the RP id hash.
const FLAGS_AT: usize = 32;

/// User verified, in the authenticator data's flags.
const USER_VERIFIED: u8 = 0x04;

/// An assertion this daemon refused, with why when the passkey is the reason.
#[derive(Debug)]
pub struct Refused {
    /// The error to answer with.
    pub error: ErrorInfo,
    /// Why, when the passkey is the reason.
    pub reason: Option<Reason>,
}

/// Why a passkey's assertion was refused, where the passkey itself is the reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    /// No person the passkey could name is on this daemon.
    UnknownPerson,
    /// The person it names is on this daemon, by other passkeys.
    OtherPasskey(PersonId),
    /// It signed without user verification.
    UserNotVerified,
}

impl Refused {
    fn because(reason: Reason, message: &str) -> Self {
        Self {
            error: forbidden(message),
            reason: Some(reason),
        }
    }
}

impl From<ErrorInfo> for Refused {
    fn from(error: ErrorInfo) -> Self {
        Self {
            error,
            reason: None,
        }
    }
}

impl From<Refused> for ErrorInfo {
    fn from(refused: Refused) -> Self {
        refused.error
    }
}

/// A passkey's public key as this daemon keeps it: WebAuthn's credential id and COSE_Key, and
/// the signature counter it last showed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    /// The credential id, base64url.
    pub credential_id: String,
    /// The COSE_Key, base64url.
    pub public_key: String,
    /// Its signature counter at its last use; synced passkeys always show 0.
    #[serde(default)]
    pub counter: u32,
    /// The AAGUID of the authenticator that made it, hyphenated; none when it gave none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aaguid: Option<String>,
    /// When it was first added to a daemon; none for a key kept from before this was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_at: Option<Timestamp>,
}

impl Key {
    /// The key as the protocol carries it.
    pub fn wire(&self) -> PasskeyKey {
        PasskeyKey {
            credential_id: self.credential_id.clone(),
            public_key: self.public_key.clone(),
            aaguid: self.aaguid.clone(),
            added_at: self.added_at,
        }
    }

    /// The key `key` carries, once its id and COSE_Key decode; added now unless another
    /// daemon says when it was.
    pub fn from_wire(key: &PasskeyKey) -> Result<Self, ErrorInfo> {
        let parsed = Self {
            credential_id: key.credential_id.clone(),
            public_key: key.public_key.clone(),
            counter: 0,
            aaguid: key.aaguid.clone(),
            added_at: Some(key.added_at.unwrap_or_else(Timestamp::now)),
        };
        parsed.credential(false, false)?;
        Ok(parsed)
    }

    /// The key webauthn-rs registered, made by the authenticator `aaguid` names.
    fn registered(passkey: Passkey, aaguid: Option<Uuid>) -> Result<Self, ErrorInfo> {
        let credential = Credential::from(passkey);
        Ok(Self {
            credential_id: URL_SAFE_NO_PAD.encode(&credential.cred_id),
            public_key: URL_SAFE_NO_PAD.encode(cose_encode(&credential.cred)?),
            counter: credential.counter,
            aaguid: aaguid.map(|aaguid| aaguid.hyphenated().to_string()),
            added_at: Some(Timestamp::now()),
        })
    }

    /// Whether `result` is an assertion by this key.
    pub fn signed(&self, result: &AuthenticationResult) -> bool {
        URL_SAFE_NO_PAD.encode(result.cred_id()) == self.credential_id
    }

    /// Notes a verified use; whether the counter moved.
    pub fn note(&mut self, result: &AuthenticationResult) -> bool {
        if !self.signed(result) || result.counter() <= self.counter {
            return false;
        }
        self.counter = result.counter();
        true
    }

    /// webauthn-rs's credential for this key, as backed up as the assertion says: whether a
    /// passkey syncs is the authenticator's to say, and a key from another daemon does not
    /// carry it.
    fn credential(&self, backup_eligible: bool, backed_up: bool) -> Result<Credential, ErrorInfo> {
        let malformed = || bad_request("not a passkey's credential id and COSE public key");
        let cred_id = URL_SAFE_NO_PAD
            .decode(&self.credential_id)
            .map_err(|_| malformed())?;
        let bytes = URL_SAFE_NO_PAD
            .decode(&self.public_key)
            .map_err(|_| malformed())?;
        let value: Value = serde_cbor_2::from_slice(&bytes).map_err(|_| malformed())?;
        let cred = COSEKey::try_from(&value).map_err(|_| malformed())?;
        Ok(Credential {
            cred_id,
            cred,
            counter: self.counter,
            transports: None,
            user_verified: true,
            backup_eligible,
            backup_state: backed_up,
            registration_policy: UserVerificationPolicy::Required,
            extensions: RegisteredExtensions::none(),
            attestation: ParsedAttestation::default(),
            attestation_format: AttestationFormat::None,
        })
    }
}

/// `key` as a COSE_Key, the encoding the authenticator data carries.
fn cose_encode(key: &COSEKey) -> Result<Vec<u8>, ErrorInfo> {
    let int = |value: i64| Value::Integer(value.into());
    let alg = int(i64::from(key.type_ as i32));
    let entries = match &key.key {
        COSEKeyType::EC_EC2(ec2) => vec![
            (int(1), int(2)),
            (int(3), alg),
            (int(-1), int(ec2.curve.clone() as i64)),
            (int(-2), Value::Bytes(ec2.x.clone())),
            (int(-3), Value::Bytes(ec2.y.clone())),
        ],
        COSEKeyType::EC_OKP(okp) => vec![
            (int(1), int(1)),
            (int(3), alg),
            (int(-1), int(okp.curve.clone() as i64)),
            (int(-2), Value::Bytes(okp.x.clone())),
        ],
        COSEKeyType::RSA(rsa) => vec![
            (int(1), int(3)),
            (int(3), alg),
            (int(-1), Value::Bytes(rsa.n.clone())),
            (int(-2), Value::Bytes(rsa.e.to_vec())),
        ],
    };
    serde_cbor_2::to_vec(&Value::Map(entries.into_iter().collect())).map_err(internal)
}

/// The AAGUID in a registration's attestation object: the 16 bytes after the RP id hash,
/// flags and counter of its authenticator data. None when the authenticator gives none, as
/// all zeros.
fn aaguid_of(attestation_object: &[u8]) -> Option<Uuid> {
    const AT: usize = FLAGS_AT + 1 + 4;
    let Value::Map(object) = serde_cbor_2::from_slice(attestation_object).ok()? else {
        return None;
    };
    let Some(Value::Bytes(data)) = object.get(&Value::Text("authData".to_owned())) else {
        return None;
    };
    let bytes: [u8; 16] = data.get(AT..AT + 16)?.try_into().ok()?;
    Some(Uuid::from_bytes(bytes)).filter(|aaguid| !aaguid.is_nil())
}

/// The person a passkey identifies, from its user handle.
pub fn person_of(uuid: Uuid) -> PersonId {
    PersonId::new(uuid.hyphenated().to_string())
}

/// The connection an assertion is bound to: this daemon's certificate fingerprint and the
/// device's.
#[derive(Clone, Copy, Debug)]
pub struct Binding<'a> {
    /// This daemon's TLS certificate fingerprint.
    pub daemon: &'a str,
    /// The connection's device certificate fingerprint.
    pub device: &'a str,
}

impl Binding<'_> {
    /// What a passkey signs for `challenge` on this connection.
    pub fn bind(&self, challenge: &str) -> String {
        bind_passkey_challenge(challenge, self.daemon, self.device)
    }
}

/// A verified assertion: who made it, and how to note it on their stored passkeys.
pub struct Asserted {
    /// The person whose passkey signed.
    pub person_id: PersonId,
    /// Feed to [`Key::note`] on each of their keys.
    pub result: AuthenticationResult,
}

/// Ceremonies in progress, by their challenge's base64url form, with when each expires.
type Open<S> = Mutex<HashMap<String, (S, Instant)>>;

/// The daemon's passkey ceremonies in progress.
pub struct Passkeys {
    webauthn: Webauthn,
    /// How long a challenge stays valid.
    ttl: Duration,
    /// Assertion challenges, by their bound form, each with the challenge as minted.
    assertions: Open<(DiscoverableAuthentication, String)>,
    /// Registration challenges, with the person each is for.
    registrations: Open<(Registering, Uuid)>,
}

impl Passkeys {
    /// Ceremonies for [`PASSKEY_RP_ID`].
    pub fn new() -> Result<Self> {
        Self::with_ttl(TTL)
    }

    /// Ceremonies whose challenges stay valid for `ttl`.
    pub fn with_ttl(ttl: Duration) -> Result<Self> {
        let origin = Url::parse(ORIGIN).context("parsing the passkey origin")?;
        let web_app = Url::parse(WEB_APP_ORIGIN).context("parsing the web app's origin")?;
        let webauthn = webauthn_rs::WebauthnBuilder::new(PASSKEY_RP_ID, &origin)
            .and_then(|builder| {
                builder
                    .append_allowed_origin(&web_app)
                    .rp_name("herder")
                    .build()
            })
            .context("setting up passkeys")?;
        Ok(Self {
            webauthn,
            ttl,
            assertions: Mutex::default(),
            registrations: Mutex::default(),
        })
    }

    fn expires_at(&self) -> Result<Timestamp, ErrorInfo> {
        Timestamp::now().checked_add(self.ttl).map_err(internal)
    }

    /// A fresh challenge for any known passkey to sign, bound to `binding`'s connection.
    pub fn challenge(&self, binding: Binding<'_>) -> Result<PasskeyChallenge, ErrorInfo> {
        let (request, state) = self
            .webauthn
            .start_discoverable_authentication()
            .map_err(internal)?;
        let challenge = URL_SAFE_NO_PAD.encode(&request.public_key.challenge);
        let now = Instant::now();
        let mut open = lock(&self.assertions);
        open.retain(|_, (_, expires)| *expires > now);
        open.insert(
            binding.bind(&challenge),
            ((state, challenge.clone()), now + self.ttl),
        );
        Ok(PasskeyChallenge {
            rp_id: PASSKEY_RP_ID.to_owned(),
            challenge,
            expires_at: self.expires_at()?,
            allow_credentials: Vec::new(),
        })
    }

    /// A fresh challenge to create a passkey for a new person from.
    pub fn creation(&self) -> Result<PasskeyCreation, ErrorInfo> {
        self.creation_for(Uuid::now_v7())
    }

    /// A fresh challenge to create another passkey of `person_id` from: it carries their user
    /// handle, so the platform files it under the same account.
    pub fn creation_of(&self, person_id: &PersonId) -> Result<PasskeyCreation, ErrorInfo> {
        let uuid = Uuid::parse_str(person_id.as_str()).map_err(internal)?;
        self.creation_for(uuid)
    }

    fn creation_for(&self, uuid: Uuid) -> Result<PasskeyCreation, ErrorInfo> {
        let (request, state) = self
            .webauthn
            .start_passkey_registration(uuid, "herder", "herder", None)
            .map_err(internal)?;
        let challenge = URL_SAFE_NO_PAD.encode(&request.public_key.challenge);
        let now = Instant::now();
        let mut open = lock(&self.registrations);
        open.retain(|_, (_, expires)| *expires > now);
        open.insert(challenge.clone(), ((state, uuid), now + self.ttl));
        Ok(PasskeyCreation {
            rp_id: PASSKEY_RP_ID.to_owned(),
            challenge,
            person_id: person_of(uuid),
            user_handle: URL_SAFE_NO_PAD.encode(uuid.as_bytes()),
            expires_at: self.expires_at()?,
        })
    }

    /// Verifies `assertion`, handed in on `binding`'s connection, over one of this daemon's
    /// unexpired challenges bound to it, using it up, against the passkeys `keys` gives for the
    /// person it names.
    pub fn verify(
        &self,
        assertion: &PasskeyAssertion,
        binding: Binding<'_>,
        keys: impl FnOnce(&PersonId) -> Vec<Key>,
    ) -> Result<Asserted, Refused> {
        self.verify_signed(assertion, binding, keys, false)
    }

    /// [`Passkeys::verify`], for an assertion that may sign a batch of daemons' bound
    /// challenges, this daemon's among them: a claim, or a merge, on every machine at once.
    pub fn verify_batch(
        &self,
        assertion: &PasskeyAssertion,
        binding: Binding<'_>,
        keys: impl FnOnce(&PersonId) -> Vec<Key>,
    ) -> Result<Asserted, Refused> {
        self.verify_signed(assertion, binding, keys, true)
    }

    fn verify_signed(
        &self,
        assertion: &PasskeyAssertion,
        binding: Binding<'_>,
        keys: impl FnOnce(&PersonId) -> Vec<Key>,
        batch: bool,
    ) -> Result<Asserted, Refused> {
        let credential: PublicKeyCredential = convert(assertion)?;
        let signed = challenge_of(&credential.response.client_data_json)?;
        let state = match batch {
            true => self.take_batch(&signed, binding)?,
            false => self.take(&signed, &signed, binding)?,
        };
        self.finish(&credential, state, keys)
    }

    /// Verifies `credential` within the ceremony `state`, against the passkeys `keys` gives
    /// for the person it names. Refuses, saying why, an assertion by a person not on this
    /// daemon, by a passkey of theirs it does not know, or without user verification.
    fn finish(
        &self,
        credential: &PublicKeyCredential,
        state: DiscoverableAuthentication,
        keys: impl FnOnce(&PersonId) -> Vec<Key>,
    ) -> Result<Asserted, Refused> {
        let (uuid, _) = self
            .webauthn
            .identify_discoverable_authentication(credential)
            .map_err(|_| forbidden("the passkey gave no person"))?;
        let person_id = person_of(uuid);
        let flags = credential
            .response
            .authenticator_data
            .get(FLAGS_AT)
            .copied()
            .unwrap_or_default();
        let (eligible, backed_up) = (flags & BACKUP_ELIGIBLE != 0, flags & BACKED_UP != 0);
        let known = keys(&person_id);
        if known.is_empty() {
            return Err(Refused::because(
                Reason::UnknownPerson,
                "this passkey's person is not on this daemon",
            ));
        }
        let signed_by = URL_SAFE_NO_PAD.encode(&credential.raw_id[..]);
        if !known.iter().any(|key| key.credential_id == signed_by) {
            return Err(Refused::because(
                Reason::OtherPasskey(person_id),
                "this daemon knows you by another passkey",
            ));
        }
        // webauthn-rs refuses this too, but only after the signature, and with no way to tell.
        if flags & USER_VERIFIED == 0 {
            return Err(Refused::because(
                Reason::UserNotVerified,
                "the passkey signed without user verification; try again and verify",
            ));
        }
        let keys = known
            .iter()
            .map(|key| {
                let passkey = Passkey::from(key.credential(eligible, backed_up)?);
                Ok(DiscoverableKey::from(&passkey))
            })
            .collect::<Result<Vec<_>, ErrorInfo>>()?;
        let result = self
            .webauthn
            .finish_discoverable_authentication(credential, state, &keys)
            .map_err(|err| {
                debug!("passkey assertion refused: {err}");
                forbidden("the passkey's signature does not verify")
            })?;
        Ok(Asserted { person_id, result })
    }

    /// Verifies two assertions over the same one of this daemon's unexpired challenges, using
    /// it up. Each pair is an assertion and what gives the passkeys of the person it names.
    /// One proves who the caller is, the other that they hold another passkey.
    pub fn verify_both(
        &self,
        binding: Binding<'_>,
        first: (&PasskeyAssertion, impl FnOnce(&PersonId) -> Vec<Key>),
        second: (&PasskeyAssertion, impl FnOnce(&PersonId) -> Vec<Key>),
    ) -> Result<(Asserted, Asserted), ErrorInfo> {
        let parsed = |assertion: &PasskeyAssertion| {
            let credential: PublicKeyCredential = convert(assertion)?;
            let signed = challenge_of(&credential.response.client_data_json)?;
            Ok::<_, ErrorInfo>((credential, signed))
        };
        let (first_credential, signed) = parsed(first.0)?;
        let (second_credential, second_signed) = parsed(second.0)?;
        if signed != second_signed {
            return Err(bad_request("the two passkeys signed different challenges"));
        }
        let state = self.take(&signed, &signed, binding)?;
        Ok((
            self.finish(&first_credential, state.clone(), first.1)?,
            self.finish(&second_credential, state, second.1)?,
        ))
    }

    /// The ceremony of this daemon's bound challenge within `signed`, used up, as the ceremony
    /// of all of `signed`: the bound challenges an assertion signed, of this daemon and of
    /// others.
    fn take_batch(
        &self,
        signed: &str,
        binding: Binding<'_>,
    ) -> Result<DiscoverableAuthentication, ErrorInfo> {
        let bytes = URL_SAFE_NO_PAD
            .decode(signed)
            .map_err(|_| bad_request("the passkey's challenge is not base64url"))?;
        if bytes.is_empty() || bytes.len() % CHALLENGE_LEN != 0 {
            return Err(bad_request(
                "the passkey's challenge is no batch of challenges",
            ));
        }
        let ours = bytes
            .chunks(CHALLENGE_LEN)
            .map(|chunk| URL_SAFE_NO_PAD.encode(chunk))
            .find(|challenge| lock(&self.assertions).contains_key(challenge))
            .unwrap_or_default();
        self.take(&ours, signed, binding)
    }

    /// The ceremony of this daemon's bound challenge `ours`, used up, as the ceremony of
    /// `signed`, what the assertion signed: `ours`, or a batch with it. Refused unless `ours`
    /// is the challenge bound to `binding`, the connection the assertion came on.
    fn take(
        &self,
        ours: &str,
        signed: &str,
        binding: Binding<'_>,
    ) -> Result<DiscoverableAuthentication, ErrorInfo> {
        let mut open = lock(&self.assertions);
        let (state, challenge) = match open.remove(ours) {
            Some((ceremony, expires)) if expires > Instant::now() => ceremony,
            // An app from before bound challenges signs the challenge itself.
            _ if open.values().any(|((_, challenge), _)| challenge == signed) => {
                return Err(forbidden(
                    "this device signed the passkey challenge the old way; update herder on it",
                ));
            }
            _ => {
                return Err(forbidden(
                    "the passkey challenge is unknown, used or expired; ask for a new one",
                ));
            }
        };
        drop(open);
        if binding.bind(&challenge) != ours {
            return Err(forbidden(
                "this passkey signed for another device or another machine; sign in again on \
                 this device",
            ));
        }
        // webauthn-rs checks the client data's challenge against its state's, which is the
        // challenge as minted; the state is the same ceremony over what was signed.
        let mut value = serde_json::to_value(state).map_err(internal)?;
        value["ast"]["challenge"] = signed.into();
        serde_json::from_value(value).map_err(internal)
    }

    /// Verifies `registration` from one of this daemon's unexpired creation challenges, using
    /// it up; returns the person it was created for and the new passkey.
    pub fn register(
        &self,
        registration: &PasskeyRegistration,
    ) -> Result<(PersonId, Key), ErrorInfo> {
        let credential: RegisterPublicKeyCredential = convert(registration)?;
        let challenge = challenge_of(&credential.response.client_data_json)?;
        let (state, uuid) = take_registration(&self.registrations, &challenge)?;
        let passkey = self
            .webauthn
            .finish_passkey_registration(&credential, &state)
            .map_err(|err| {
                debug!("passkey registration refused: {err}");
                forbidden("the new passkey does not verify")
            })?;
        let aaguid = aaguid_of(&credential.response.attestation_object);
        Ok((person_of(uuid), Key::registered(passkey, aaguid)?))
    }
}

/// The challenge the client data of a ceremony names.
fn challenge_of(client_data_json: &[u8]) -> Result<String, ErrorInfo> {
    #[derive(Deserialize)]
    struct ClientData {
        challenge: String,
    }
    serde_json::from_slice::<ClientData>(client_data_json)
        .map(|data| data.challenge)
        .map_err(|_| bad_request("the passkey's client data names no challenge"))
}

/// The registration of `challenge`, used up; refused once expired or unknown.
fn take_registration<S>(open: &Open<S>, challenge: &str) -> Result<S, ErrorInfo> {
    match lock(open).remove(challenge) {
        Some((state, expires)) if expires > Instant::now() => Ok(state),
        _ => Err(forbidden(
            "the passkey challenge is unknown, used or expired; ask for a new one",
        )),
    }
}

/// A protocol message as the webauthn-rs type with the same WebAuthn JSON.
fn convert<T: serde::de::DeserializeOwned>(
    message: &impl serde::Serialize,
) -> Result<T, ErrorInfo> {
    serde_json::to_value(message)
        .and_then(serde_json::from_value)
        .map_err(|err| bad_request(&format!("not a WebAuthn credential: {err}")))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Each update is a single insert or remove, so a poisoned map is still consistent.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn forbidden(message: &str) -> ErrorInfo {
    ErrorInfo {
        code: ErrorCode::Forbidden,
        message: message.to_owned(),
    }
}

fn bad_request(message: &str) -> ErrorInfo {
    ErrorInfo {
        code: ErrorCode::BadRequest,
        message: message.to_owned(),
    }
}

fn internal(err: impl std::fmt::Display) -> ErrorInfo {
    tracing::error!("passkeys: {err}");
    ErrorInfo {
        code: ErrorCode::Internal,
        message: "passkeys failed on this daemon".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use herder_protocol::{PasskeyKey, PersonId};
    use serde_cbor_2::Value;

    use super::{Binding, Key, Passkeys};
    use crate::auth::authenticator::Authenticator;

    #[test]
    fn a_registered_key_is_webauthns_credential_id_and_cose_key() {
        let passkeys = Passkeys::new().unwrap();
        let (passkey, registration) =
            Authenticator::register("tomas", &passkeys.creation().unwrap());
        let (_, key) = passkeys.register(&registration).unwrap();
        assert_eq!(key.credential_id, registration.id);
        let decode = |bytes: &[u8]| serde_cbor_2::from_slice::<Value>(bytes).unwrap();
        let ours = decode(&URL_SAFE_NO_PAD.decode(&key.public_key).unwrap());
        assert_eq!(ours, decode(&passkey.cose_key()));

        // The wire carries exactly that, and reads back as the same key.
        let wire = key.wire();
        assert_eq!(Key::from_wire(&wire).unwrap(), Key { counter: 0, ..key });
        // The test authenticator names itself, as a password manager does.
        assert_eq!(
            wire.aaguid.as_deref(),
            Some(super::super::authenticator::AAGUID)
        );
        assert!(wire.added_at.is_some());
    }

    #[test]
    fn one_assertion_over_several_daemons_challenges_verifies_once_on_each() {
        let (here, there, elsewhere) = (
            Passkeys::new().unwrap(),
            Passkeys::new().unwrap(),
            Passkeys::new().unwrap(),
        );
        // Each daemon has its own certificate; the phone has one key for all of them here.
        let on = |daemon| Binding {
            daemon,
            device: "fp-phone",
        };
        let (on_here, on_there, on_elsewhere) = (on("fp-here"), on("fp-there"), on("fp-elsewhere"));
        let (passkey, registration) = Authenticator::register("tomas", &here.creation().unwrap());
        let (person_id, key) = here.register(&registration).unwrap();
        let keys = |id: &PersonId| {
            assert_eq!(id, &person_id);
            vec![key.clone()]
        };
        // A daemon's fresh challenge, bound as the phone signs it.
        let decode = |passkeys: &Passkeys, binding: Binding<'_>| {
            let challenge = passkeys.challenge(binding).unwrap().challenge;
            URL_SAFE_NO_PAD.decode(binding.bind(&challenge)).unwrap()
        };
        let batch = || {
            let both = [decode(&here, on_here), decode(&there, on_there)].concat();
            URL_SAFE_NO_PAD.encode(both)
        };
        let assertion = passkey.assert_raw(&batch(), "https://herder.sh");

        // Only a claim takes a batch.
        assert!(here.verify(&assertion, on_here, keys).is_err());
        let assertion = passkey.assert_raw(&batch(), "https://herder.sh");
        assert_eq!(
            here.verify_batch(&assertion, on_here, keys)
                .unwrap()
                .person_id,
            person_id
        );
        assert_eq!(
            there
                .verify_batch(&assertion, on_there, keys)
                .unwrap()
                .person_id,
            person_id
        );
        // Each daemon's challenge works once, and a daemon whose challenge is not among them
        // refuses it.
        assert!(here.verify_batch(&assertion, on_here, keys).is_err());
        assert!(there.verify_batch(&assertion, on_there, keys).is_err());
        decode(&elsewhere, on_elsewhere);
        assert!(
            elsewhere
                .verify_batch(&assertion, on_elsewhere, keys)
                .is_err()
        );

        // A batch handed in by another device than the one it was bound to is refused.
        let assertion = passkey.assert_raw(&batch(), "https://herder.sh");
        let laptop = Binding {
            daemon: "fp-here",
            device: "fp-laptop",
        };
        assert!(here.verify_batch(&assertion, laptop, keys).is_err());

        // A signature over another batch than the client data names is refused.
        let mut forged = passkey.assert_raw(&batch(), "https://herder.sh");
        forged.response.signature = passkey
            .assert_raw(
                &URL_SAFE_NO_PAD.encode(decode(&elsewhere, on_elsewhere)),
                "https://herder.sh",
            )
            .response
            .signature;
        assert!(here.verify_batch(&forged, on_here, keys).is_err());
    }

    /// The relay a fake fleet link sets up: a fake hub asks the real one for a challenge under
    /// the attacker's device key, has the victim's passkey sign it, and hands the assertion in
    /// on the attacker's own connection.
    #[test]
    fn an_assertion_works_only_for_the_device_and_daemon_it_was_bound_to() {
        let hub = Passkeys::new().unwrap();
        let (passkey, registration) = Authenticator::register("tomas", &hub.creation().unwrap());
        let (person_id, key) = hub.register(&registration).unwrap();
        let keys = |_: &PersonId| vec![key.clone()];
        let at = |daemon, device| Binding { daemon, device };
        let (victim, attacker) = (at("fp-hub", "fp-victim"), at("fp-hub", "fp-attacker"));
        // What the victim's device signs for a challenge `asked` got, bound to `signed`.
        let sign = |asked: Binding<'_>, signed: Binding<'_>| {
            let challenge = hub.challenge(asked).unwrap().challenge;
            passkey.assert_raw(&signed.bind(&challenge), "https://herder.sh")
        };

        // The victim pinned the fake hub's certificate, so its device binds the challenge to
        // that: refused on the attacker's connection.
        let relayed = sign(attacker, at("fp-fake-hub", "fp-victim"));
        assert!(hub.verify(&relayed, attacker, keys).is_err());
        // Bound to the real hub but the victim's device, as the attacker asked: refused too.
        let relayed = sign(attacker, victim);
        assert!(hub.verify(&relayed, attacker, keys).is_err());
        // The victim's own challenge, handed in by the attacker.
        let stolen = sign(victim, victim);
        let refused = hub.verify(&stolen, attacker, keys).err().unwrap();
        assert!(refused.error.message.contains("another device"));
        // The victim's device, but bound to another daemon's certificate.
        let elsewhere = sign(victim, at("fp-fake-hub", "fp-victim"));
        assert!(hub.verify(&elsewhere, victim, keys).is_err());

        // An app from before signs the challenge itself, and is told to update.
        let challenge = hub.challenge(victim).unwrap().challenge;
        let old = passkey.assert_raw(&challenge, "https://herder.sh");
        let refused = hub.verify(&old, victim, keys).err().unwrap();
        assert!(refused.error.message.contains("update herder"));

        // The device that asked, bound to the daemon it pinned, signs in.
        let signed = sign(victim, victim);
        assert_eq!(
            hub.verify(&signed, victim, keys).unwrap().person_id,
            person_id
        );
    }

    /// The apps sign as `herder.sh` and the web app's browser as `app.herder.sh`; a page of
    /// any other origin, even another subdomain of the relying party, is refused.
    #[test]
    fn only_the_apps_and_the_web_apps_origin_may_sign() {
        let hub = Passkeys::new().unwrap();
        let (passkey, registration) = Authenticator::register("tomas", &hub.creation().unwrap());
        let (person_id, key) = hub.register(&registration).unwrap();
        let keys = |_: &PersonId| vec![key.clone()];
        let device = Binding {
            daemon: "fp-hub",
            device: "fp-browser",
        };
        let sign = |origin| {
            let challenge = hub.challenge(device).unwrap().challenge;
            passkey.assert_raw(&device.bind(&challenge), origin)
        };
        for origin in ["https://herder.sh", "https://app.herder.sh"] {
            let signed = sign(origin);
            assert_eq!(
                hub.verify(&signed, device, keys).unwrap().person_id,
                person_id,
                "{origin}"
            );
        }
        for origin in [
            "https://evil.herder.sh",
            "https://www.herder.sh",
            "http://app.herder.sh",
            "https://app.herder.sh.evil.com",
            "https://evil.example",
        ] {
            assert!(hub.verify(&sign(origin), device, keys).is_err(), "{origin}");
        }
    }

    #[test]
    fn a_key_that_is_no_cose_key_is_refused() {
        let id = URL_SAFE_NO_PAD.encode([1; 16]);
        for public_key in ["not base64!", "AAAA", &URL_SAFE_NO_PAD.encode([0xa0])] {
            let key = PasskeyKey {
                credential_id: id.clone(),
                public_key: public_key.to_owned(),
                aaguid: None,
                added_at: None,
            };
            assert!(Key::from_wire(&key).is_err(), "{public_key}");
        }
    }
}
