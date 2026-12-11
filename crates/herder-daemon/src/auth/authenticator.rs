//! A software authenticator for tests, holding the recorded test passkeys of
//! `fixtures/passkeys.json`: it makes registrations and assertions over a daemon's live
//! challenges exactly as a platform authenticator encodes them, so tests never need a real one.
//!
//! Test support only: other crates' tests reach it through the `test-authenticator` feature,
//! which only dev-dependencies turn on, so no release build has it. It panics on bad fixtures,
//! as a test should.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use herder_protocol::{
    AssertionResponse, NewPerson, PASSKEY_RP_ID, PasskeyAssertion, PasskeyChallenge,
    PasskeyCreation, PasskeyKey, PasskeyRegistration, PersonId, PersonPasskey,
    RegistrationResponse, Role, SignIn,
};
use ring::digest::{SHA256, digest};
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair};

use herder_client_core::{Client, Error, Machine};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Auth, Binding};
use crate::ws::Identity;

const FIXTURES: &str = include_str!("fixtures/passkeys.json");

/// The daemon certificate fingerprint a test binds challenges to where it signs in on an
/// [`Auth`] directly, with no TLS connection.
pub const DAEMON: &str = "test-daemon";

/// The connection of the device with certificate `device` to a test's [`Auth`].
pub fn on(device: &str) -> Binding<'_> {
    Binding {
        daemon: DAEMON,
        device,
    }
}

/// User verified, in the authenticator data's flags.
const VERIFIED: u8 = 0x04;

/// User present, user verified, backup eligible and backed up: a synced passkey.
const FLAGS: u8 = 0x01 | VERIFIED | 0x08 | 0x10;

/// Attested credential data follows.
const ATTESTED: u8 = 0x40;

/// The AAGUID the authenticator's registrations carry, as a password manager's name it.
pub const AAGUID: &str = "f3809540-7f14-49c1-a8b3-8f813b225541";

/// One recorded passkey.
pub struct Authenticator {
    credential_id: Vec<u8>,
    pkcs8: Vec<u8>,
    key: EcdsaKeyPair,
    /// The person the passkey was created for, once registered.
    pub user_handle: Vec<u8>,
}

impl Authenticator {
    /// The recorded passkey `name` (`tomas`, `sam`, `kim`, `pat`, `alice`, `bob`, `carol` or
    /// `guest`), for the person `user_handle` names.
    pub fn new(name: &str, user_handle: &[u8]) -> Self {
        let fixtures: serde_json::Value = serde_json::from_str(FIXTURES).unwrap();
        let fixture = &fixtures[name];
        let decode = |field: &str| {
            URL_SAFE_NO_PAD
                .decode(fixture[field].as_str().unwrap())
                .unwrap()
        };
        let pkcs8 = decode("pkcs8");
        let key = EcdsaKeyPair::from_pkcs8(
            &ECDSA_P256_SHA256_ASN1_SIGNING,
            &pkcs8,
            &SystemRandom::new(),
        )
        .unwrap();
        Self {
            credential_id: decode("credential_id"),
            pkcs8,
            key,
            user_handle: user_handle.to_vec(),
        }
    }

    /// Creates the passkey from `creation`, for the person it names.
    pub fn register(name: &str, creation: &PasskeyCreation) -> (Self, PasskeyRegistration) {
        let handle = URL_SAFE_NO_PAD.decode(&creation.user_handle).unwrap();
        let authenticator = Self::new(name, &handle);
        let client_data = client_data("webauthn.create", &creation.challenge);
        let mut auth_data = authenticator.auth_data(FLAGS | ATTESTED);
        auth_data.extend(Uuid::parse_str(AAGUID).unwrap().as_bytes());
        let id_len = u16::try_from(authenticator.credential_id.len()).unwrap();
        auth_data.extend(id_len.to_be_bytes());
        auth_data.extend(&authenticator.credential_id);
        auth_data.extend(authenticator.cose_key());
        let mut attestation = head(5, 3);
        attestation.extend(text("fmt"));
        attestation.extend(text("none"));
        attestation.extend(text("attStmt"));
        attestation.extend(head(5, 0));
        attestation.extend(text("authData"));
        attestation.extend(bytes(&auth_data));
        let id = URL_SAFE_NO_PAD.encode(&authenticator.credential_id);
        let registration = PasskeyRegistration {
            id: id.clone(),
            raw_id: id,
            response: RegistrationResponse {
                client_data_json: URL_SAFE_NO_PAD.encode(client_data),
                attestation_object: URL_SAFE_NO_PAD.encode(attestation),
            },
            kind: "public-key".to_owned(),
        };
        (authenticator, registration)
    }

    /// The recorded passkey `name` of `auth`'s person `name`, once they are there.
    pub fn of(auth: &Auth, name: &str) -> Option<Self> {
        let person = auth
            .people()
            .into_iter()
            .find(|person| person.name == name)?;
        let handle = Uuid::parse_str(person.person_id.as_str()).unwrap();
        Some(Self::new(name, handle.as_bytes()))
    }

    /// Signs the device with certificate `fingerprint` in to `auth` as this passkey's person,
    /// with a fresh assertion.
    pub fn sign_in(&self, auth: &Auth, fingerprint: &str) -> Identity {
        let assertion = self.fresh(auth, fingerprint);
        auth.sign_in(
            on(fingerprint),
            "test",
            SignIn::Passkey { assertion },
            &CancellationToken::new(),
        )
        .unwrap()
    }

    /// The recorded passkey `name` of the one person every daemon [`enroll_known`] puts it on
    /// knows, by a person id that follows from the name: as a person's passkey, synced to all
    /// their devices, names them on every machine.
    pub fn known(name: &str) -> Self {
        Self::new(name, known_person(name).as_bytes())
    }

    /// The passkey's public key, as `list_people` lists it on another daemon.
    pub fn key(&self) -> PasskeyKey {
        PasskeyKey {
            credential_id: URL_SAFE_NO_PAD.encode(&self.credential_id),
            public_key: URL_SAFE_NO_PAD.encode(self.cose_key()),
            aaguid: None,
            added_at: None,
        }
    }

    /// The passkey as `<credential id>.<PKCS#8 private key>.<user handle>`, each base64url, for
    /// an app under test to sign with in place of Face ID.
    pub fn export(&self) -> String {
        format!(
            "{}.{}.{}",
            URL_SAFE_NO_PAD.encode(&self.credential_id),
            URL_SAFE_NO_PAD.encode(&self.pkcs8),
            URL_SAFE_NO_PAD.encode(&self.user_handle)
        )
    }

    /// Signs a fresh challenge of `auth` for the device with certificate `device`, bound to
    /// its connection as `herder-client-core` binds it.
    pub fn fresh(&self, auth: &Auth, device: &str) -> PasskeyAssertion {
        self.assert_on(&auth.challenge(on(device)).unwrap(), on(device))
    }

    /// Signs `challenge`, a daemon's own, bound to `binding`'s connection.
    pub fn assert_on(
        &self,
        challenge: &PasskeyChallenge,
        binding: Binding<'_>,
    ) -> PasskeyAssertion {
        let bound = PasskeyChallenge {
            challenge: binding.bind(&challenge.challenge),
            ..challenge.clone()
        };
        self.assert(&bound)
    }

    /// Signs `challenge` as it is: one `herder-client-core` bound already.
    pub fn assert(&self, challenge: &PasskeyChallenge) -> PasskeyAssertion {
        assert!(
            self.allowed(challenge),
            "the challenge allows only {:?}",
            challenge.allow_credentials
        );
        self.assert_raw(&challenge.challenge, "https://herder.sh")
    }

    /// Signs `challenge` without user verification, as a password manager that is unlocked
    /// may when not asked to verify.
    pub fn assert_unverified(&self, challenge: &PasskeyChallenge) -> PasskeyAssertion {
        self.sign(&challenge.challenge, "https://herder.sh", FLAGS & !VERIFIED)
    }

    /// Whether a platform would offer this passkey for `challenge`: its `allow_credentials`
    /// are empty or name it.
    pub fn allowed(&self, challenge: &PasskeyChallenge) -> bool {
        let id = URL_SAFE_NO_PAD.encode(&self.credential_id);
        challenge.allow_credentials.is_empty() || challenge.allow_credentials.contains(&id)
    }

    /// Signs the base64url `challenge` as if for `origin`.
    pub fn assert_raw(&self, challenge: &str, origin: &str) -> PasskeyAssertion {
        self.sign(challenge, origin, FLAGS)
    }

    fn sign(&self, challenge: &str, origin: &str, flags: u8) -> PasskeyAssertion {
        let client_data = serde_json::to_vec(&serde_json::json!({
            "type": "webauthn.get",
            "challenge": challenge,
            "origin": origin,
            "crossOrigin": false,
        }))
        .unwrap();
        let auth_data = self.auth_data(flags);
        let mut signed = auth_data.clone();
        signed.extend(digest(&SHA256, &client_data).as_ref());
        let signature = self.key.sign(&SystemRandom::new(), &signed).unwrap();
        let id = URL_SAFE_NO_PAD.encode(&self.credential_id);
        PasskeyAssertion {
            id: id.clone(),
            raw_id: id,
            response: AssertionResponse {
                client_data_json: URL_SAFE_NO_PAD.encode(client_data),
                authenticator_data: URL_SAFE_NO_PAD.encode(auth_data),
                signature: URL_SAFE_NO_PAD.encode(signature.as_ref()),
                user_handle: Some(URL_SAFE_NO_PAD.encode(&self.user_handle)),
            },
            kind: "public-key".to_owned(),
        }
    }

    /// The RP id hash, `flags` and a zero signature counter, as synced passkeys keep it.
    fn auth_data(&self, flags: u8) -> Vec<u8> {
        let mut data = digest(&SHA256, PASSKEY_RP_ID.as_bytes()).as_ref().to_vec();
        data.push(flags);
        data.extend([0; 4]);
        data
    }

    /// The public key as a COSE_Key: EC2, ES256, P-256, x, y.
    pub fn cose_key(&self) -> Vec<u8> {
        // An uncompressed point: 0x04, x, y.
        let point = self.key.public_key().as_ref();
        let mut key = head(5, 5);
        key.extend([0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21]);
        key.extend(bytes(&point[1..33]));
        key.push(0x22);
        key.extend(bytes(&point[33..65]));
        key
    }
}

/// A way in for a new person: the first owner's claim of a daemon with no owner, or an invite
/// to one that has an owner.
pub struct Join {
    code: String,
    claim: bool,
}

impl Join {
    /// Opens the way in to `auth` for a person with `role`. Open it before the device asks for
    /// its sign-in challenge, so the challenge offers a passkey to create.
    pub fn open(auth: &Auth, role: Role) -> Self {
        if role == Role::Owner && auth.owner().is_none() {
            return Self::claim(auth.open_claim().unwrap().0);
        }
        Self::invite(auth.invite(role).unwrap().0)
    }

    /// The claim of a daemon with no owner, by the code `herder service install` showed.
    pub fn claim(code: String) -> Self {
        Self { code, claim: true }
    }

    /// An invite, by its code.
    pub fn invite(code: String) -> Self {
        Self { code, claim: false }
    }

    /// Signs `client` in to the daemon at `hosts` with certificate `fingerprint` as the new
    /// person `name`, with the recorded passkey `name`: what a test does where a device paired
    /// with a code.
    pub async fn join(
        self,
        client: &Client,
        hosts: Vec<String>,
        fingerprint: &str,
        name: &str,
    ) -> (Authenticator, Machine) {
        let pending = client
            .sign_in(hosts, fingerprint.to_owned(), Vec::new())
            .await
            .unwrap();
        let (passkey, sign_in) = self.sign_in(name, &pending.registration().unwrap());
        (passkey, pending.finish(sign_in).await.unwrap())
    }

    /// How the device signs in: creating the recorded passkey `name` from `creation`, for the
    /// person `name`.
    pub fn sign_in(self, name: &str, creation: &PasskeyCreation) -> (Authenticator, SignIn) {
        let (passkey, registration) = Authenticator::register(name, creation);
        let person = NewPerson {
            name: name.to_owned(),
            passkey: PersonPasskey::Register { registration },
        };
        let sign_in = match self.claim {
            true => SignIn::ClaimOwnership {
                devices: Vec::new(),
                code: self.code,
                person,
            },
            false => SignIn::AcceptInvite {
                invite: self.code,
                person,
            },
        };
        (passkey, sign_in)
    }
}

/// Signs `client` in to the daemon of `auth` at `hosts`, with certificate `fingerprint`, as the
/// person `name`: with their recorded passkey when they are there, else as a new person, the
/// owner of a daemon with none and a member after, as pairing with a code made them.
pub async fn sign_in(
    auth: &Auth,
    client: &Client,
    hosts: Vec<String>,
    fingerprint: &str,
    name: &str,
) -> Result<Machine, Error> {
    if let Some(passkey) = Authenticator::of(auth, name) {
        let pending = client
            .sign_in(hosts, fingerprint.to_owned(), Vec::new())
            .await?;
        let assertion = passkey.assert(&pending.challenge());
        return pending.finish(SignIn::Passkey { assertion }).await;
    }
    let role = match auth.owner() {
        None => Role::Owner,
        Some(_) => Role::Member,
    };
    let join = Join::open(auth, role);
    let pending = client
        .sign_in(hosts, fingerprint.to_owned(), Vec::new())
        .await?;
    let (_, sign_in) = join.sign_in(name, &pending.registration().unwrap());
    pending.finish(sign_in).await
}

/// Signs the device with certificate `fingerprint` in to `auth` as the new person `name`, with
/// `role` and the recorded passkey `name`: how a test puts someone on a daemon without a client.
pub fn enroll(auth: &Auth, name: &str, role: Role, fingerprint: &str) -> (Authenticator, Identity) {
    let join = Join::open(auth, role);
    let (_, creation) = auth.sign_in_challenge(on(fingerprint)).unwrap();
    let (passkey, sign_in) = join.sign_in(name, &creation.unwrap());
    let identity = auth
        .sign_in(on(fingerprint), "test", sign_in, &CancellationToken::new())
        .unwrap();
    (passkey, identity)
}

/// Puts the person of [`Authenticator::known`] `name` on `auth` with `role`, signing in the
/// device with certificate `fingerprint` as them: the same person, by the same passkey, on every
/// daemon that enrolls them so, as an app introduces you to a new machine.
pub fn enroll_known(
    auth: &Auth,
    name: &str,
    role: Role,
    fingerprint: &str,
) -> (Authenticator, Identity) {
    let passkey = Authenticator::known(name);
    let join = Join::open(auth, role);
    let (challenge, _) = auth.sign_in_challenge(on(fingerprint)).unwrap();
    let person = NewPerson {
        name: name.to_owned(),
        passkey: PersonPasskey::Existing {
            person_id: PersonId::new(known_person(name).to_string()),
            key: passkey.key(),
            assertion: passkey.assert_on(&challenge, on(fingerprint)),
        },
    };
    let sign_in = match join.claim {
        true => SignIn::ClaimOwnership {
            devices: Vec::new(),
            code: join.code,
            person,
        },
        false => SignIn::AcceptInvite {
            invite: join.code,
            person,
        },
    };
    let identity = auth
        .sign_in(on(fingerprint), "test", sign_in, &CancellationToken::new())
        .unwrap();
    (passkey, identity)
}

/// The person id of [`Authenticator::known`] `name`: the first half of the name's SHA-256.
fn known_person(name: &str) -> Uuid {
    Uuid::from_slice(&digest(&SHA256, name.as_bytes()).as_ref()[..16]).unwrap()
}

fn client_data(kind: &str, challenge: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "type": kind,
        "challenge": challenge,
        "origin": "https://herder.sh",
        "crossOrigin": false,
    }))
    .unwrap()
}

/// A CBOR head of `major` type with argument `len`.
fn head(major: u8, len: usize) -> Vec<u8> {
    match u8::try_from(len) {
        Ok(len) if len < 24 => vec![major << 5 | len],
        Ok(len) => vec![major << 5 | 24, len],
        Err(_) => {
            let mut head = vec![major << 5 | 25];
            head.extend(u16::try_from(len).unwrap().to_be_bytes());
            head
        }
    }
}

fn bytes(value: &[u8]) -> Vec<u8> {
    let mut encoded = head(2, value.len());
    encoded.extend(value);
    encoded
}

fn text(value: &str) -> Vec<u8> {
    let mut encoded = head(3, value.len());
    encoded.extend(value.as_bytes());
    encoded
}
