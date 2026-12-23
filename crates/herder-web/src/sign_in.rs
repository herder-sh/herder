//! Signing this browser in to machines: with a passkey, with a code another device approves,
//! by claiming a fresh daemon, or by accepting an invite, with the passkey the person's
//! machines know them by or a new one. Each saves the machines it signs in to in the browser's
//! profile, which the window then lists.

use herder_client_core::{Error, FleetMachine};
use herder_protocol::{
    CommandBody, CommandResult, ErrorCode, NewPerson, PasskeyChallenge, PersonInfo, PersonPasskey,
    SignIn, SignInRefusal, Timestamp,
};

use crate::app::Ctx;
use crate::paste::{InviteLink, WHERE_TO_GET};

/// Why a browser reaches no machine, in all it can know: a browser hears nothing of why a
/// WebSocket failed, so a hub that is off and one that refuses browsers (403 on the upgrade, as
/// hubs before herder v0.32.0 do) look the same to it.
pub const UNREACHABLE: &str = "Can't reach your hub or machine. Check that it's on and online, \
     then try again. If it runs herder older than v0.32.0, it turns browsers away: update it \
     first.";

/// Signs in to each of `targets` not signed in to yet with a passkey, one of `passkeys` when
/// a fleet link names them. A hub's assertion also signs the browser in to the hosts behind
/// it. Fails when none signs in, with the first reason; `expires` is when the link pasted
/// stops working, if it says.
pub async fn with_passkey(
    ctx: &Ctx,
    targets: Vec<FleetMachine>,
    passkeys: Vec<String>,
    expires: Option<Timestamp>,
) -> Result<(), String> {
    let describe = |err| describe_link(err, expires, Timestamp::now());
    let mut first_failure = None;
    let mut signed_in = false;
    for target in targets {
        if known(ctx, &target) {
            signed_in = true;
            continue;
        }
        let result = async {
            let pending = ctx
                .client
                .sign_in_shared(target, passkeys.clone())
                .await
                .map_err(describe)?;
            let assertion = ctx.passkeys.sign(pending.challenge_with_hosts()).await?;
            pending
                .finish(SignIn::Passkey { assertion })
                .await
                .map_err(describe)
        }
        .await;
        match result {
            Ok(_) => signed_in = true,
            Err(err) => {
                first_failure.get_or_insert(err);
            }
        }
    }
    match (signed_in, first_failure) {
        (false, Some(err)) => Err(err),
        _ => Ok(()),
    }
}

/// Signs in to `target` with a login code: `shown` gets the code and when it expires, to
/// show until another device of the person approves it. `expires` is when the link pasted
/// stops working, if it says.
pub async fn with_code(
    ctx: &Ctx,
    target: FleetMachine,
    expires: Option<Timestamp>,
    shown: impl FnOnce(String, Timestamp) + Send + 'static,
) -> Result<(), String> {
    ctx.client
        .log_in(target, move |code, at| shown(code.to_owned(), at))
        .await
        .map(drop)
        .map_err(|err| describe_link(err, expires, Timestamp::now()))
}

/// You as the machines this browser is signed in to know you, with your passkeys; none for a
/// browser that is on no machine yet, or that no machine knows by a passkey.
pub async fn known_me(ctx: &Ctx) -> Option<PersonInfo> {
    let machines = ctx.client.machines();
    let me = crate::people::me(&machines)?;
    let (people, _) = crate::fleet_people::list(ctx).await;
    crate::fleet_people::known(&people, Some(&me))
}

/// `me`, with the passkey your machines know you by signing `challenge`, as a machine takes an
/// owner or a member who has one: never a new person.
async fn existing(
    ctx: &Ctx,
    me: &PersonInfo,
    mut challenge: PasskeyChallenge,
) -> Result<NewPerson, String> {
    challenge.allow_credentials = me
        .passkeys
        .iter()
        .map(|key| key.credential_id.clone())
        .collect();
    let assertion = ctx.passkeys.sign(challenge).await?;
    let key = me
        .passkeys
        .iter()
        .find(|key| key.credential_id == assertion.id)
        .ok_or("That passkey is not the one your machines know you by.")?
        .clone();
    Ok(NewPerson {
        name: me.name.clone(),
        passkey: PersonPasskey::Existing {
            person_id: me.person_id.clone(),
            key,
            assertion,
        },
    })
}

/// Claims the fresh daemon at `target` with its `code`: as `me`, with the passkey your
/// machines know you by, when there is one; else as `name` with a new passkey.
pub async fn claim(
    ctx: &Ctx,
    target: FleetMachine,
    code: String,
    name: String,
    me: Option<PersonInfo>,
) -> Result<(), String> {
    let pending = ctx
        .client
        .sign_in(target.hosts, target.fingerprint, Vec::new())
        .await
        .map_err(describe)?;
    let person = match &me {
        Some(me) => existing(ctx, me, pending.challenge()).await?,
        None => {
            let creation = pending
                .registration()
                .ok_or("This machine has an owner already: sign in instead.")?;
            let registration = ctx.passkeys.create(creation, name.clone()).await?;
            NewPerson {
                name,
                passkey: PersonPasskey::Register { registration },
            }
        }
    };
    pending
        .finish(SignIn::ClaimOwnership {
            code,
            person,
            devices: Vec::new(),
        })
        .await
        .map(drop)
        .map_err(|err| refused(err, CLAIM_REFUSED))
}

/// What a machine refusing a claim code means.
const CLAIM_REFUSED: &str = "The machine didn't take that claim code: it's wrong, expired or \
     used already. Run herder claim on the machine for a new one.";

/// What a machine refusing an invite means.
const INVITE_REFUSED: &str = "The machine didn't take this invite: it's wrong, expired or used \
     already. Ask for a new one.";

/// `err`, saying `why` when the machine refused what was pasted (`forbidden`).
fn refused(err: Error, why: &str) -> String {
    match err {
        Error::Rejected { info } if info.code == ErrorCode::Forbidden => why.to_owned(),
        other => describe(other),
    }
}

/// Joins every machine of `invite`: as `known`, with the passkey your machines know you by,
/// when there is one; else as `name`, the first with a new passkey and the rest with that same
/// passkey, as the first machine lists it.
pub async fn join(
    ctx: &Ctx,
    invite: InviteLink,
    name: String,
    known: Option<PersonInfo>,
) -> Result<(), String> {
    let mut me: Option<(PersonInfo, herder_protocol::PasskeyKey)> = None;
    for machine in invite.machines {
        let pending = ctx
            .client
            .sign_in(machine.hosts, machine.fingerprint, Vec::new())
            .await
            .map_err(describe)?;
        if let Some(known) = &known {
            let person = existing(ctx, known, pending.challenge()).await?;
            pending
                .finish(SignIn::AcceptInvite {
                    invite: machine.invite,
                    person,
                })
                .await
                .map_err(|err| refused(err, INVITE_REFUSED))?;
            continue;
        }
        let person = match &me {
            None => {
                let creation = pending
                    .registration()
                    .ok_or("The machine did not offer to make a passkey.")?;
                let registration = ctx.passkeys.create(creation, name.clone()).await?;
                let id = registration.id.clone();
                let joined = pending
                    .finish(SignIn::AcceptInvite {
                        invite: machine.invite,
                        person: NewPerson {
                            name: name.clone(),
                            passkey: PersonPasskey::Register { registration },
                        },
                    })
                    .await
                    .map_err(|err| refused(err, INVITE_REFUSED))?;
                // The others take you by the new passkey's public key, as this one lists it.
                let people = ctx
                    .client
                    .send(joined.host_id, CommandBody::ListPeople)
                    .await
                    .map_err(describe)?;
                let CommandResult::People { people } = people else {
                    return Err("The machine did not list its people.".to_owned());
                };
                me = people.into_iter().find_map(|person| {
                    let key = person
                        .passkeys
                        .iter()
                        .find(|key| key.credential_id == id)?
                        .clone();
                    Some((person, key))
                });
                continue;
            }
            Some((person, key)) => {
                let assertion = ctx.passkeys.sign(pending.challenge()).await?;
                NewPerson {
                    name: person.name.clone(),
                    passkey: PersonPasskey::Existing {
                        person_id: person.person_id.clone(),
                        key: key.clone(),
                        assertion,
                    },
                }
            }
        };
        pending
            .finish(SignIn::AcceptInvite {
                invite: machine.invite,
                person,
            })
            .await
            .map_err(|err| refused(err, INVITE_REFUSED))?;
    }
    Ok(())
}

/// Whether the browser is signed in to `target` already, by its fingerprint.
fn known(ctx: &Ctx, target: &FleetMachine) -> bool {
    ctx.client
        .machines()
        .iter()
        .any(|machine| machine.fingerprint == target.fingerprint)
}

/// What went wrong, in words that say what to do.
pub fn describe(err: Error) -> String {
    match err {
        Error::SignInRefused { refusal, .. } => match refusal {
            SignInRefusal::OtherPasskey { passkeys } => {
                let labels: Vec<String> = passkeys.into_iter().map(|key| key.label).collect();
                format!(
                    "This machine knows you by another passkey ({}). Sign in with that one.",
                    labels.join(", ")
                )
            }
            SignInRefusal::UnknownPerson { owners } if !owners.is_empty() => format!(
                "This machine doesn't know you yet. Ask {} to invite you.",
                owners.join(" or ")
            ),
            SignInRefusal::UnknownPerson { .. } => {
                "This machine doesn't know you yet. Ask its owner to invite you.".to_owned()
            }
            SignInRefusal::UserNotVerified => "The passkey didn't verify you. Try again, and \
                 confirm with your fingerprint, face or PIN."
                .to_owned(),
        },
        Error::Unreachable { .. } => UNREACHABLE.to_owned(),
        other => other.to_string(),
    }
}

/// [`describe`], for a sign-in from a pasted link that stops working at `expires`, if it
/// says: past then, the browser reaching nothing is the link having expired.
pub fn describe_link(err: Error, expires: Option<Timestamp>, now: Timestamp) -> String {
    match (&err, expires) {
        (Error::Unreachable { .. }, Some(at)) if at <= now => {
            format!(
                "This link expired at {}. Make a new one. {WHERE_TO_GET}",
                clock(at)
            )
        }
        _ => describe(err),
    }
}

/// `at` as a local time of day, as the link's expiry shows: within the quarter hour a pass
/// lasts, the day goes without saying.
pub fn clock(at: Timestamp) -> String {
    at.to_zoned_datetime(jiff::tz::TimeZone::system())
        .strftime("%H:%M")
        .to_string()
}

#[cfg(test)]
mod tests {
    use herder_protocol::ErrorInfo;

    use super::*;

    fn unreachable() -> Error {
        Error::Unreachable {
            message: "wss://hub.example.com: the browser could not keep the WebSocket open"
                .to_owned(),
        }
    }

    #[test]
    fn an_unreachable_hub_may_be_off_or_too_old_and_says_both() {
        let said = describe(unreachable());
        assert!(said.contains("on and online"), "{said}");
        assert!(said.contains("v0.32.0"), "{said}");
        // The browser's own words say nothing more, so they are left out.
        assert!(!said.contains("WebSocket"), "{said}");
    }

    #[test]
    fn a_link_past_its_expiry_says_it_expired_and_where_to_get_another() {
        let at = Timestamp::from_second(1_800_000_000).expect("a time");
        let later = Timestamp::from_second(1_800_000_060).expect("a time");
        let said = describe_link(unreachable(), Some(at), later);
        assert!(said.starts_with("This link expired at "), "{said}");
        assert!(said.contains("A device of yours › Copy link"), "{said}");
        // Before it expires, or with no expiry, it is the hub that isn't there.
        assert_eq!(describe_link(unreachable(), Some(later), at), UNREACHABLE);
        assert_eq!(describe_link(unreachable(), None, later), UNREACHABLE);
        // Anything but reaching nothing says what it is, expired link or not.
        let refused = Error::SignInRefused {
            refusal: SignInRefusal::UnknownPerson {
                owners: vec!["Ada".to_owned()],
            },
            message: String::new(),
        };
        assert!(describe_link(refused, Some(at), later).contains("Ask Ada to invite you"));
    }

    #[test]
    fn a_refused_code_or_invite_says_to_get_a_new_one() {
        let forbidden = |message: &str| Error::Rejected {
            info: ErrorInfo {
                code: ErrorCode::Forbidden,
                message: message.to_owned(),
            },
        };
        assert_eq!(
            refused(
                forbidden("the invite is invalid, expired or already used"),
                INVITE_REFUSED
            ),
            INVITE_REFUSED
        );
        assert_eq!(
            refused(forbidden("wrong code"), CLAIM_REFUSED),
            CLAIM_REFUSED
        );
        assert_eq!(refused(unreachable(), CLAIM_REFUSED), UNREACHABLE);
    }
}
