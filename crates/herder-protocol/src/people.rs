//! People: who uses a daemon, identified by WebAuthn passkeys for [`PASSKEY_RP_ID`].
//!
//! A person is one identity across every daemon that knows them. A daemon keeps each person's
//! passkey public keys and their role on it; the private keys never leave the person's devices.
//! A device the daemon does not know signs in by setting [`crate::ClientHello::sign_in`]: the
//! daemon answers `sign_in_challenge`, and the device answers with a [`SignIn`]. Owner-only
//! people commands, opening or attaching a terminal and every change to secrets carry an
//! assertion over a fresh `passkey_challenge` when the caller is a person.
//!
//! Passkey messages follow WebAuthn's JSON encoding (`PublicKeyCredential.toJSON()`): camelCase
//! names, and binary values as base64url without padding.
//!
//! A passkey never signs a daemon's challenge itself: it signs the challenge bound to the
//! connection ([`bind_passkey_challenge`]), so an assertion only ever works for the device that
//! asked for it, on the daemon whose certificate that device pinned. A relying party's origin
//! cannot do that here, as every herder passkey's is `https://herder.sh`.
//!
//! A login's code is bound the same way ([`login_code`]): the device commits to a nonce before
//! the daemon sends its seed, and shows a code made from both and the two certificates. So a
//! code a fake daemon relayed is not the code the real daemon waits for under the relaying
//! device's key, and the fake daemon cannot pick a seed to make it so.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{HostId, PersonId, Role, Timestamp, UserDevice};

/// The WebAuthn relying party every herder passkey belongs to.
pub const PASSKEY_RP_ID: &str = "herder.sh";

/// Seconds an assertion over a `passkey_challenge` stays acceptable.
pub const PASSKEY_CHALLENGE_SECS: u64 = 60;

/// What [`bind_passkey_challenge`] hashes first, so its hash is never another's.
const BOUND_CHALLENGE_LABEL: &[u8] = b"herder passkey challenge v1";

/// What [`login_commitment`] hashes first.
const LOGIN_COMMITMENT_LABEL: &[u8] = b"herder login commitment v1";

/// What [`login_code`] hashes first.
const LOGIN_CODE_LABEL: &[u8] = b"herder login code v1";

/// The characters of the codes a person reads and types: Crockford's base32, with no I, L, O or
/// U to misread. 256 is a multiple of its length, so a random byte maps onto it without bias.
pub const CODE_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// SHA-256 over `label` then each of `fields`, prefixed by its length as eight big-endian
/// bytes.
fn labelled_hash(label: &[u8], fields: &[&str]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(label);
    for field in fields {
        hash.update((field.len() as u64).to_be_bytes());
        hash.update(field.as_bytes());
    }
    hash.finalize().into()
}

/// What a device's passkey signs for `challenge`, a daemon's [`PasskeyChallenge::challenge`]:
/// SHA-256 over a fixed label then, each prefixed by its length as eight big-endian bytes, the
/// challenge as the daemon sent it, `daemon`, the certificate fingerprint the device pinned for
/// that daemon, and `device`, the fingerprint of the device's own certificate, as base64url.
/// Fingerprints are SHA-256 as hex, compared in lowercase.
///
/// The daemon computes the same from its own certificate and the certificate of the connection
/// that hands the assertion in, and refuses any other. So an assertion a fake daemon had signed
/// signs it in nowhere, and nor does one handed in by another device than the one that asked.
pub fn bind_passkey_challenge(challenge: &str, daemon: &str, device: &str) -> String {
    let daemon = daemon.to_ascii_lowercase();
    let device = device.to_ascii_lowercase();
    URL_SAFE_NO_PAD.encode(labelled_hash(
        BOUND_CHALLENGE_LABEL,
        &[challenge, &daemon, &device],
    ))
}

/// What a device sends in [`SignIn::StartLogin`] for `nonce`, the random text it reveals in
/// [`SignIn::RevealLogin`]: SHA-256 over a fixed label then the nonce, prefixed by its length
/// as eight big-endian bytes, as base64url.
pub fn login_commitment(nonce: &str) -> String {
    URL_SAFE_NO_PAD.encode(labelled_hash(LOGIN_COMMITMENT_LABEL, &[nonce]))
}

/// The code a device signing in without a passkey shows, `XXX-XXX`, and that an app of the
/// person approves: SHA-256 over a fixed label then, each prefixed by its length as eight
/// big-endian bytes, `seed` (the daemon's `login_seed`), `nonce` (the device's
/// [`SignIn::RevealLogin`]), `daemon`, the certificate fingerprint the device pinned, and
/// `device`, its own certificate's, in lowercase hex; its first six bytes, five bits each, as
/// [`CODE_ALPHABET`].
///
/// The daemon computes it from its own certificate and the connection's, and waits for that
/// code. A fake daemon that relays a login gets the real daemon's seed only after it committed
/// to a nonce, and the device's nonce only after it sent its own seed, so it cannot make the
/// code the device shows the one the real daemon waits for under the fake daemon's key.
pub fn login_code(seed: &str, nonce: &str, daemon: &str, device: &str) -> String {
    let daemon = daemon.to_ascii_lowercase();
    let device = device.to_ascii_lowercase();
    let hash = labelled_hash(LOGIN_CODE_LABEL, &[seed, nonce, &daemon, &device]);
    let mut code: String = hash[..6]
        .iter()
        .map(|byte| char::from(CODE_ALPHABET[usize::from(byte & 31)]))
        .collect();
    code.insert(3, '-');
    code
}

/// How a device the daemon does not know signs in, answering `sign_in_challenge`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "method", rename_all = "snake_case")]
pub enum SignIn {
    /// As a person the daemon knows, with an assertion over the challenge by one of their
    /// passkeys. The device is listed under that person from then on.
    Passkey {
        /// The assertion.
        assertion: PasskeyAssertion,
    },
    /// Become the first owner of a daemon that has none, with the code `herder install`
    /// printed; the window closes after ten minutes or once it has an owner. Refused with
    /// `forbidden` for a wrong or expired code.
    ClaimOwnership {
        /// The code, as the terminal shows it; case and separators do not matter.
        code: String,
        /// Who claims it.
        person: NewPerson,
        /// The claimer's other devices, as their hub lists them: the daemon trusts each as
        /// one of the claimer's devices, so they connect with no sign-in of their own. The
        /// claimer's passkey approves them with the claim; `herder-client-core` fills them in
        /// (`docs/remote-access.md`, A new machine joins every device of yours). At most
        /// [`MAX_DEVICE_CARDS`]; empty from a client that does not send them.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        devices: Vec<DeviceCard>,
    },
    /// Join with an invite an owner minted, as the role it names.
    AcceptInvite {
        /// The invite token.
        invite: String,
        /// Who joins.
        person: NewPerson,
    },
    /// Sign in a device that holds no passkey, such as a terminal: the daemon answers
    /// `login_seed`, the device reveals its nonce (`reveal_login`), the daemon answers
    /// `login_request`, and the device shows the code they make ([`login_code`]) and waits,
    /// for up to ten minutes, until an app of the person approves it with `approve_login`.
    StartLogin {
        /// [`login_commitment`] of the nonce the device reveals next.
        commitment: String,
    },
    /// The nonce of a `start_login`, sent once its `login_seed` came. Refused with
    /// `bad_request` when it is not what the device committed to.
    RevealLogin {
        /// Random text, 16 bytes' worth or more, so the commitment does not give it away.
        nonce: String,
    },
}

/// Why a daemon refused a sign-in by passkey, so the device can say what to do. It comes
/// with the `forbidden` error of the refused sign-in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum SignInRefusal {
    /// The daemon knows the person the passkey names, by other passkeys than this one: sign
    /// in with one of those.
    OtherPasskey {
        /// The passkeys it knows them by, oldest first; at least one.
        passkeys: Vec<RefusedPasskey>,
    },
    /// The daemon knows no person by this passkey: one of its owners has to add them.
    UnknownPerson {
        /// The names of the daemon's owners, to ask.
        owners: Vec<String>,
    },
    /// The passkey signed without user verification (Face ID, Touch ID or a PIN), which the
    /// daemon requires: try again, and verify.
    UserNotVerified,
}

/// A passkey a daemon knows a person by, as a [`SignInRefusal::OtherPasskey`] names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RefusedPasskey {
    /// Its label: the name of the person it belongs to, as the password manager shows it.
    pub label: String,
    /// The AAGUID of the authenticator that made it, hyphenated, naming the password manager
    /// it lives in; absent when unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aaguid: Option<String>,
}

/// A person introduced to a daemon by a sign-in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NewPerson {
    /// How others see them; 1 to 64 printable characters. A person the daemon already knows
    /// keeps the name it has.
    pub name: String,
    /// Their passkey.
    pub passkey: PersonPasskey,
}

/// The passkey a [`NewPerson`] proves they hold.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PersonPasskey {
    /// A passkey created just now from the challenge's `registration`; the person is the one
    /// it names.
    Register {
        /// The new credential.
        registration: PasskeyRegistration,
    },
    /// A passkey the person created before, as another daemon lists it, with an assertion by
    /// it over the challenge.
    Existing {
        /// The person.
        person_id: PersonId,
        /// Its public key, as `list_people` gave it.
        key: PasskeyKey,
        /// The assertion.
        assertion: PasskeyAssertion,
    },
}

/// What a passkey signs: the arguments of the platform's assertion request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PasskeyChallenge {
    /// Relying party; always [`PASSKEY_RP_ID`].
    pub rp_id: String,
    /// The challenge, base64url. A passkey signs it bound to the connection
    /// ([`bind_passkey_challenge`]): `herder-client-core` hands apps that instead.
    pub challenge: String,
    /// When the daemon stops accepting an assertion over it.
    #[schemars(with = "crate::TimestampSchema")]
    pub expires_at: Timestamp,
    /// The passkeys the assertion may come from, as credential ids, base64url: the
    /// platform's `allowCredentials`. Empty for any passkey for [`PASSKEY_RP_ID`]. A daemon
    /// sends it empty; a client signing in from a shared fleet link fills it with the sharing
    /// person's passkeys, so the device offers only theirs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allow_credentials: Vec<String>,
}

/// A sign-in challenge of a host a hub relays, which the hub carries in its own
/// `sign_in_challenge` so one passkey assertion signs a new device in to the hub and to every
/// host behind it at once (`docs/remote-access.md`, One Face ID for the hub and its machines).
///
/// The host minted it for the certificate of the device asking the hub, as its own
/// `sign_in_challenge` would have, and checks the assertion itself, as any sign-in: the hub
/// only carries it. The device binds it ([`bind_passkey_challenge`]) to `fingerprint` and its
/// own certificate, signs it in one batch with the hub's, and hands the same assertion to the
/// host through the hub, on a connection with that certificate, once the hub has let it in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HostChallenge {
    /// The host.
    pub host_id: HostId,
    /// SHA-256 of the host's TLS certificate, lowercase hex, as its replication hello said.
    pub fingerprint: String,
    /// The host's challenge.
    pub challenge: PasskeyChallenge,
}

/// What a new passkey is created from: the arguments of the platform's registration request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PasskeyCreation {
    /// Relying party; always [`PASSKEY_RP_ID`].
    pub rp_id: String,
    /// The challenge, base64url.
    pub challenge: String,
    /// The person the passkey will identify, picked by the daemon.
    pub person_id: PersonId,
    /// The WebAuthn user handle for `person_id`, base64url: the UUID's 16 bytes.
    pub user_handle: String,
    /// When the daemon stops accepting a registration from it.
    #[schemars(with = "crate::TimestampSchema")]
    pub expires_at: Timestamp,
}

/// A WebAuthn assertion, as `PublicKeyCredential.toJSON()` encodes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PasskeyAssertion {
    /// The credential id, base64url.
    pub id: String,
    /// The same, base64url.
    pub raw_id: String,
    /// What the authenticator signed.
    pub response: AssertionResponse,
    /// Always `public-key`.
    #[serde(rename = "type")]
    pub kind: String,
}

/// The authenticator's part of a [`PasskeyAssertion`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AssertionResponse {
    /// The client data, base64url.
    #[serde(rename = "clientDataJSON")]
    pub client_data_json: String,
    /// The authenticator data, base64url.
    pub authenticator_data: String,
    /// The signature, base64url.
    pub signature: String,
    /// The user handle, base64url; a passkey always gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_handle: Option<String>,
}

/// A new WebAuthn credential, as `PublicKeyCredential.toJSON()` encodes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PasskeyRegistration {
    /// The credential id, base64url.
    pub id: String,
    /// The same, base64url.
    pub raw_id: String,
    /// What the authenticator made.
    pub response: RegistrationResponse,
    /// Always `public-key`.
    #[serde(rename = "type")]
    pub kind: String,
}

/// The authenticator's part of a [`PasskeyRegistration`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RegistrationResponse {
    /// The client data, base64url.
    #[serde(rename = "clientDataJSON")]
    pub client_data_json: String,
    /// The attestation object, base64url.
    pub attestation_object: String,
}

/// A passkey's public key, as WebAuthn defines it, to introduce its person to another daemon.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PasskeyKey {
    /// The credential id, base64url.
    pub credential_id: String,
    /// The credential public key, a COSE_Key as the authenticator data carries it, base64url.
    pub public_key: String,
    /// The AAGUID of the authenticator that made it, as a hyphenated UUID, naming the password
    /// manager it lives in; absent when it gave none (all zeros) or for a passkey added
    /// before daemons kept it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aaguid: Option<String>,
    /// When it was first added to a daemon; absent for a passkey added before daemons kept it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<crate::TimestampSchema>")]
    pub added_at: Option<Timestamp>,
}

/// Most devices a claim trusts ([`SignIn::ClaimOwnership::devices`]).
pub const MAX_DEVICE_CARDS: usize = 64;

/// A device of a person, as their hub lists it, for another daemon to trust as theirs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceCard {
    /// SHA-256 of its certificate, lowercase hex ([`UserDevice::fingerprint`]).
    pub fingerprint: String,
    /// The client it last connected with, which names it ([`UserDevice::client`]).
    pub client: String,
}

/// A person to add to a daemon that does not know them yet, as another daemon lists them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PersonCard {
    /// How others see them.
    pub name: String,
    /// Their passkeys' public keys; at least one.
    pub passkeys: Vec<PasskeyKey>,
}

/// A person on a daemon, answering `list_people`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PersonInfo {
    /// The person.
    pub person_id: PersonId,
    /// How others see them.
    pub name: String,
    /// Their role on this daemon.
    pub role: Role,
    /// Their passkeys' public keys.
    pub passkeys: Vec<PasskeyKey>,
    /// Their devices on this daemon, oldest first.
    pub devices: Vec<UserDevice>,
}

/// What becomes of a user `claimed` left over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LeftoverDecision {
    /// They are the caller: their history reads as the caller's person.
    ItsMe,
    /// They are removed, with their devices.
    Remove,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_code_is_bound_to_both_certificates_and_both_parts() {
        let code = login_code("seed", "nonce", "AA11", "bb22");
        assert_eq!(code.len(), 7);
        assert_eq!(code.as_bytes()[3], b'-');
        assert!(
            code.bytes()
                .filter(|byte| *byte != b'-')
                .all(|byte| CODE_ALPHABET.contains(&byte))
        );
        // Fingerprints compare in lowercase.
        assert_eq!(code, login_code("seed", "nonce", "aa11", "BB22"));
        for other in [
            login_code("seed2", "nonce", "aa11", "bb22"),
            login_code("seed", "nonce2", "aa11", "bb22"),
            login_code("seed", "nonce", "aa12", "bb22"),
            login_code("seed", "nonce", "aa11", "bb23"),
            // Fields cannot run into each other.
            login_code("seedn", "once", "aa11", "bb22"),
        ] {
            assert_ne!(code, other);
        }
        assert_ne!(login_commitment("nonce"), login_commitment("nonce2"));
    }
}
