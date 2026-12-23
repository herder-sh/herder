//! What signing in says: why a machine was not reached or refused what was pasted, when a
//! link stops working, and what to do on each kind of new device with the link. Kept apart
//! from signing in itself, which runs only in the browser, so it is tested natively.

use herder_client_core::Error;
use herder_protocol::{ErrorCode, SignInRefusal, Timestamp};

use crate::paste::WHERE_TO_GET;

/// Why a browser reaches no machine, in all it can know: a browser hears nothing of why a
/// WebSocket failed, so a hub that is off and one that refuses browsers (403 on the upgrade, as
/// hubs before herder v0.32.0 do) look the same to it.
pub const UNREACHABLE: &str = "Can't reach your hub or machine. Check that it's on and online, \
     then try again. If it runs herder older than v0.32.0, it turns browsers away: update it \
     first.";

/// What a machine refusing a claim code means.
pub const CLAIM_REFUSED: &str = "The machine didn't take that claim code: it's wrong, expired or \
     used already. Run herder claim on the machine for a new one.";

/// What a machine refusing an invite means.
pub const INVITE_REFUSED: &str = "The machine didn't take this invite: it's wrong, expired or used \
     already. Ask for a new one.";

/// `err`, saying `why` when the machine refused what was pasted (`forbidden`).
pub fn refused(err: Error, why: &str) -> String {
    match err {
        Error::Rejected { info } if info.code == ErrorCode::Forbidden => why.to_owned(),
        other => describe(other),
    }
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

/// What a person adds on Add a device, each with what to do on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewDevice {
    Phone,
    Browser,
    Computer,
}

impl NewDevice {
    pub const ALL: [Self; 3] = [Self::Phone, Self::Browser, Self::Computer];

    pub fn label(self) -> &'static str {
        match self {
            Self::Phone => "A phone",
            Self::Browser => "A browser",
            Self::Computer => "Another computer",
        }
    }

    /// Its `data-device`, for tests and the stylesheet.
    pub fn key(self) -> &'static str {
        match self {
            Self::Phone => "phone",
            Self::Browser => "browser",
            Self::Computer => "computer",
        }
    }

    /// What to do on the new device with the link or its code.
    pub fn instruction(self) -> &'static str {
        match self {
            Self::Phone => "Open herder on it and scan this code with its camera.",
            Self::Browser => concat!("Open ", web_app!(), " on it and paste this link."),
            Self::Computer => {
                concat!(
                    "Open herder on it and paste this link. No app there? Open ",
                    web_app!(),
                    " instead."
                )
            }
        }
    }
}

/// When a shared link stops working, as Add a device says it: only when it carries an expiry.
pub fn expiry_words(expires: Option<Timestamp>) -> Option<String> {
    expires.map(|at| format!("Works until {}. Make a new one after that.", clock(at)))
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

    #[test]
    fn each_new_device_says_what_to_do_on_it() {
        assert_eq!(
            NewDevice::Browser.instruction(),
            concat!("Open ", web_app!(), " on it and paste this link.")
        );
        assert!(NewDevice::Phone.instruction().contains("scan"));
        assert!(NewDevice::Computer.instruction().contains("paste"));
    }

    #[test]
    fn a_link_with_no_expiry_says_none() {
        assert_eq!(expiry_words(None), None);
        let at = Timestamp::from_second(1_800_000_000).expect("a time");
        assert!(expiry_words(Some(at)).is_some_and(|words| words.starts_with("Works until ")));
    }
}
