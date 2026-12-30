//! What signing in says: why a machine was not reached or refused what was pasted, when a
//! link stops working, and what to do on each kind of new device with the link. Kept apart
//! from signing in itself, which runs only in the browser, so it is tested natively.

use herder_client_core::Error;
use herder_protocol::{ErrorCode, SignInRefusal, Timestamp};

use crate::WEB_APP;
use crate::paste::WHERE_TO_GET;

/// Why a browser reaches no machine, in all it can know: a browser hears nothing of why a
/// WebSocket failed, so a hub that is off and one that refuses browsers (403 on the upgrade, as
/// hubs before herder v0.32.0 do) look the same to it.
pub const UNREACHABLE: &str = "Can't reach your hub or machine. Check that it's on and online, \
     then try again. herder older than v0.32.0 turns browsers away: update it first.";

/// What a hub that has as many streams open to a machine, or from this browser, as it allows
/// means.
pub const BUSY: &str = "Your hub is busy: too many connections are open through it. Try again \
     in a moment.";

/// What the hub saying `machine` isn't connected to it means, with what to do.
pub fn not_connected(machine: &str) -> String {
    format!("{machine}{NOT_CONNECTED}")
}

const NOT_CONNECTED: &str = " isn't connected to your hub. Wake it, or open herder on it, then \
     try again.";

/// How a hub turned away a stream to a machine it relays to, as the browser reached it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HubSaid {
    /// The machine isn't connected to the hub.
    HostOffline,
    /// The hub has as many streams open as it allows.
    Busy,
}

/// What the hub said in `message`, a failure to reach a machine: `herder-client-core`'s relay
/// puts a refusal's code in its words, `the hub … refused (host_offline): …`. One that names
/// the machine offline wins over the other routes' failures, which it explains.
fn hub_said(message: &str) -> Option<HubSaid> {
    if message.contains(" refused (host_offline)") {
        Some(HubSaid::HostOffline)
    } else if message.contains(" refused (busy)") {
        Some(HubSaid::Busy)
    } else {
        None
    }
}

/// Whether `said`, as [`describe`] and [`describe_link`] word a failure, is only that a
/// machine wasn't reached, which the page says calmly rather than as an error.
pub fn unreached(said: &str) -> bool {
    said == UNREACHABLE
        || said == BUSY
        || said.ends_with(NOT_CONNECTED)
        || said.starts_with(EXPIRED)
}

const EXPIRED: &str = "Can't reach your hub or machine, and this link's time ran out at ";

/// What a machine refusing a claim code means.
pub const CLAIM_REFUSED: &str = "The machine didn't take that claim code: it's wrong, expired or \
     used already. Run herder claim on the machine for a new one.";

/// What a machine whose certificate is not the one the link pins means: a mistyped
/// fingerprint, a machine set up again, or someone between the browser and the machine.
pub const NOT_THE_MACHINE: &str = "This isn't the machine the link names: its certificate doesn't \
     match. Check that you pasted the whole link from your own device. If it is, someone may be \
     between you and the machine: don't sign in, and make a new link.";

/// What a machine refusing an invite means.
pub const INVITE_REFUSED: &str = "The machine didn't take this invite: it's wrong, expired or used \
     already. Ask for a new one.";

/// `err`, saying `why` when the machine refused the code or invite that was pasted. Other
/// refusals, such as a passkey that does not verify, come with the same `forbidden` code, so
/// only the daemon's words about a code, a claim or an invite are taken to mean that; any other
/// refusal says the machine's own words.
pub fn refused(err: Error, why: &str) -> String {
    match err {
        Error::Rejected { info }
            if info.code == ErrorCode::Forbidden && about_the_code(&info.message) =>
        {
            why.to_owned()
        }
        Error::Rejected { info } => format!("The machine refused: {}.", info.message),
        other => describe(other),
    }
}

/// Whether a daemon's refusal is about a claim code or an invite (`herder-daemon` auth: "the
/// code is wrong or expired…", "the invite is invalid, expired or already used").
fn about_the_code(message: &str) -> bool {
    ["the code is", "the invite is"]
        .iter()
        .any(|words| message.contains(words))
}

/// Whether reaching a machine failed because its certificate is not the pinned one
/// (`herder-client-core` auth's fingerprint check), rather than because nothing answered.
fn not_the_machine(message: &str) -> bool {
    message.contains("certificate fingerprint is")
}

/// What went wrong, in words that say what to do.
pub fn describe(err: Error) -> String {
    describe_machine(err, None)
}

/// [`describe`], naming the machine signed in to `machine` when the hub says it isn't
/// connected; "This machine" with no name.
fn describe_machine(err: Error, machine: Option<&str>) -> String {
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
        Error::Unreachable { message } if not_the_machine(&message) => NOT_THE_MACHINE.to_owned(),
        Error::Unreachable { message } => match hub_said(&message) {
            Some(HubSaid::HostOffline) => not_connected(machine.unwrap_or("This machine")),
            Some(HubSaid::Busy) => BUSY.to_owned(),
            None => UNREACHABLE.to_owned(),
        },
        other => other.to_string(),
    }
}

/// [`describe`], for a sign-in from a pasted link to `machine`, named as the link names it,
/// whose hub pass ran out at `expires`, if it has one. Past then, reaching nothing may be the
/// pass having run out, or the hub being off: the browser can't tell, so it says both. A hub
/// that answered with why is no pass that ran out.
pub fn describe_link(
    err: Error,
    machine: Option<&str>,
    expires: Option<Timestamp>,
    now: Timestamp,
) -> String {
    match (&err, expires) {
        (Error::Unreachable { message }, Some(at))
            if at <= now && !not_the_machine(message) && hub_said(message).is_none() =>
        {
            format!("{EXPIRED}{}. Make a new one. {WHERE_TO_GET}", clock(at))
        }
        _ => describe_machine(err, machine),
    }
}

/// What the sign-in page says of a pasted fleet link: whose passkey it signs in with, and by
/// when to use it. The name is the link's, so a link can choose it; it is only ever shown as
/// text.
pub fn link_about(name: &str, expires: Option<Timestamp>, now: Timestamp) -> String {
    let until = match expires {
        Some(at) if at <= now => format!(
            " Its time ran out at {}: if signing in fails, make a new one.",
            clock(at)
        ),
        Some(at) => format!(" Use it by {}.", clock(at)),
        None => String::new(),
    };
    format!("Signs in as {name}, with their passkey.{until}")
}

/// `at` as a local time of day, as the link's expiry shows: within the quarter hour a pass
/// lasts, the day goes without saying.
pub fn clock(at: Timestamp) -> String {
    at.to_zoned_datetime(jiff::tz::TimeZone::system())
        .strftime("%H:%M")
        .to_string()
}

/// What a person adds on Hub › Add (P46, `docs/specs/add-device.md`), each with the one step
/// to take on it.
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
            Self::Phone => "Your iPhone or iPad",
            Self::Browser => "A web browser",
            Self::Computer => "A computer to run agents",
        }
    }

    /// What it is for, under its label.
    pub fn detail(self) -> String {
        match self {
            Self::Phone => "Use herder on your phone".to_owned(),
            Self::Browser => format!("Use herder at {WEB_APP} on any computer"),
            Self::Computer => "A Mac or Linux computer".to_owned(),
        }
    }

    /// The sheet's title once it is chosen.
    pub fn title(self) -> &'static str {
        match self {
            Self::Phone => "Add your iPhone or iPad",
            Self::Browser => "Add a web browser",
            Self::Computer => "Add a computer to run agents",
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

    /// The one step to take on the new device. A browser has no nearby pairing, so a phone
    /// scans the QR code at once, as on Linux.
    pub fn instruction(self) -> String {
        match self {
            Self::Phone => "On your phone, open herder, tap Use a QR code or link instead, then \
                            Scan."
                .to_owned(),
            Self::Browser => format!(
                "On that computer, open {WEB_APP} and click Sign in. Enter the code it shows:"
            ),
            Self::Computer => "On that computer, in a terminal or over SSH, run:".to_owned(),
        }
    }
}

/// The command that installs herder on a computer, which then prints its `herder://own` link.
pub const INSTALL_COMMAND: &str = "curl -fsSL https://herder.sh/install | sh";

/// Where to read how to install herder.
pub const INSTALL_URL: &str = "https://herder.sh/";

/// Which computers' browsers reach `hub` today: the machines of the fleet, which run herder
/// linked to it. `machines` are their names; none says only what to do elsewhere.
pub fn reach_words(hub: &str, machines: &[String]) -> String {
    const ELSEWHERE: &str = "On any other computer, install herder first.";
    match machines {
        [] => format!("A browser reaches {hub} through herder on its own computer. {ELSEWHERE}"),
        [one] => format!("Browsers on {one} reach {hub}: it runs herder. {ELSEWHERE}"),
        [first @ .., last] => format!(
            "Browsers on {} and {last} reach {hub}: they run herder. {ELSEWHERE}",
            first.join(", ")
        ),
    }
}

/// Add › A web browser › No herder on that computer?: why, for `hub`, and what to do.
pub fn no_herder_there(hub: &str) -> [String; 2] {
    [
        format!(
            "{hub} is on your home network only, so a browser reaches it only through herder on \
             its own computer."
        ),
        format!("Install herder on that computer and sign it in, then open {WEB_APP} there."),
    ]
}

/// What a code that no browser waits with on the hub means, with what to do.
pub const NO_SUCH_CODE: &str = "No browser is waiting with this code. Check it, or click Sign in \
     again in the browser for a new one.";

/// The welcome page's words (P46.3): signing in through herder on this computer, with a code
/// another device of the person approves.
pub mod welcome {
    use herder_protocol::Timestamp;

    pub const TITLE: &str = "Sign in to herder";
    pub const LEAD: &str = "This browser signs in through herder on this computer. A device you already use \
         approves it.";
    pub const LOOKING: &str = "Looking for herder on this computer…";
    pub const ASKING_CODE: &str = "Asking your hub for a code…";
    pub const APPROVE_TITLE: &str = "Approve this browser";
    pub const APPROVE_STEP: &str =
        "In herder on your Mac or iPhone: Hub › Add › A web browser. Enter this code, or scan it.";
    pub const APPROVE_HERE: &str = "Approve in herder on this computer";
    pub const SIGNED_IN: &str = "Signed in";
    pub const OPEN: &str = "Open herder";
    pub const EXPIRED_TITLE: &str = "The code expired";
    pub const NEW_CODE: &str = "Get a New Code";
    pub const NO_HERDER_TITLE: &str = "herder isn't running on this computer";
    pub const NO_HERDER: &str = "A browser reaches your hub through herder on the same computer. \
         Open herder here, or install it, then try again.";
    pub const BORROWED: &str = "On someone else's computer? On your Mac or iPhone, choose Hub › \
         Add › A web browser › No herder on that computer?";
    /// herder on this computer answered the probe but named nothing: older than P46.1.
    pub const TOO_OLD: &str = "herder on this computer is too old to sign this browser in. \
         Update it, then try again.";
    pub const FAILED_TITLE: &str = "Couldn't sign in";
    pub const TRY_AGAIN: &str = "Try Again";
    pub const INSTALL: &str = "Install herder";

    /// The line under the code while it waits: how long it has left, as `m:ss`.
    pub fn waiting(expires: Timestamp, now: Timestamp) -> String {
        let left = expires.duration_since(now).as_secs().max(0);
        format!("Waiting for approval · {}:{:02} left", left / 60, left % 60)
    }

    /// Why the code expired: nobody approved it in the `minutes` it lasted.
    pub fn expired(minutes: i64) -> String {
        match minutes {
            ..=1 => "Nobody approved it in time.".to_owned(),
            n => format!("Nobody approved it in {n} minutes."),
        }
    }

    /// The title and words when herder on this computer runs but doesn't reach its hub, named
    /// `hub` when the hub ever said its name.
    pub fn cant_reach(hub: Option<&str>) -> (String, String) {
        let (named, remote) = match hub {
            Some(hub) => (hub.to_owned(), hub.to_owned()),
            None => ("your hub".to_owned(), "your hub".to_owned()),
        };
        (
            format!("Can't reach {named}"),
            format!(
                "herder on this computer runs, but can't reach your hub. Join your home network, \
                 or turn on Remote access for {remote}, then try again."
            ),
        )
    }

    /// What signing in reached: the hub `hub` and how many machines behind it.
    pub fn signed_in(hub: &str, machines: usize) -> String {
        match machines {
            0 => format!("This browser is signed in to {hub}."),
            1 => format!("This browser is signed in to {hub} and its machine."),
            n => format!("This browser is signed in to {hub} and its {n} machines."),
        }
    }

    /// A sign-in link's page (`#join=`): its title and what it does, for `hub` with `machines`
    /// others.
    pub fn join(hub: &str, machines: usize) -> (String, String) {
        let reach = match machines {
            0 => hub.to_owned(),
            1 => format!("{hub} and its machine"),
            n => format!("{hub} and its {n} machines"),
        };
        (
            format!("Sign in to {hub}"),
            format!("From your sign-in link. Your passkey signs this browser in to {reach}."),
        )
    }
}

/// When a shared link stops working, as Add a device says it: only when it carries an expiry.
pub fn expiry_words(expires: Option<Timestamp>) -> Option<String> {
    expires.map(|at| format!("Use it by {}, or make a new one.", clock(at)))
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

    /// A failure to reach a machine through its hub, which refused with `code`, as
    /// `herder-client-core`'s relay words it, beside another route's failure.
    fn hub_refused(code: &str) -> Error {
        Error::Unreachable {
            message: format!(
                "wss://box.example.com: no answer in 10s; hub://h-hub: the hub vault refused \
                 ({code}): the host h-1 is not connected to this hub, or did not answer"
            ),
        }
    }

    #[test]
    fn a_machine_the_hub_says_isnt_connected_is_named_with_what_to_do() {
        let at = Timestamp::from_second(1_800_000_000).expect("a time");
        let later = Timestamp::from_second(1_800_000_060).expect("a time");
        assert_eq!(
            describe_link(hub_refused("host_offline"), Some("studio"), None, at),
            "studio isn't connected to your hub. Wake it, or open herder on it, then try again."
        );
        // The hub answered, so the link's time running out is not why.
        assert_eq!(
            describe_link(hub_refused("host_offline"), Some("studio"), Some(at), later),
            not_connected("studio")
        );
        // A link that names no machine, and the words outside sign-in.
        assert_eq!(
            describe(hub_refused("host_offline")),
            not_connected("This machine")
        );
        assert!(unreached(&not_connected("studio")));
    }

    #[test]
    fn a_busy_hub_says_so() {
        assert_eq!(describe(hub_refused("busy")), BUSY);
        assert_eq!(
            describe_link(hub_refused("busy"), Some("studio"), None, Timestamp::now()),
            BUSY
        );
        assert!(unreached(BUSY));
        // Any other refusal leaves the browser where it was: it can't tell why.
        assert_eq!(describe(hub_refused("unknown_host")), UNREACHABLE);
    }

    #[test]
    fn only_not_reaching_a_machine_is_said_calmly() {
        let at = Timestamp::from_second(1_800_000_000).expect("a time");
        let later = Timestamp::from_second(1_800_000_060).expect("a time");
        assert!(unreached(UNREACHABLE));
        assert!(unreached(&describe_link(
            unreachable(),
            None,
            Some(at),
            later
        )));
        assert!(!unreached(NOT_THE_MACHINE));
        assert!(!unreached(CLAIM_REFUSED));
        assert!(!unreached(
            "The machine refused: the passkey's signature does not verify."
        ));
    }

    #[test]
    fn a_link_past_its_expiry_says_it_expired_and_where_to_get_another() {
        let at = Timestamp::from_second(1_800_000_000).expect("a time");
        let later = Timestamp::from_second(1_800_000_060).expect("a time");
        let said = describe_link(unreachable(), None, Some(at), later);
        assert!(said.contains("this link's time ran out at "), "{said}");
        assert!(
            said.starts_with("Can't reach your hub or machine"),
            "{said}"
        );
        assert!(
            said.contains("A web browser › No herder on that computer?"),
            "{said}"
        );
        // Before it expires, or with no expiry, it is the hub that isn't there.
        assert_eq!(
            describe_link(unreachable(), None, Some(later), at),
            UNREACHABLE
        );
        assert_eq!(describe_link(unreachable(), None, None, later), UNREACHABLE);
        // Anything but reaching nothing says what it is, expired link or not.
        let refused = Error::SignInRefused {
            refusal: SignInRefusal::UnknownPerson {
                owners: vec!["Ada".to_owned()],
            },
            message: String::new(),
        };
        assert!(describe_link(refused, None, Some(at), later).contains("Ask Ada to invite you"));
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
        assert_eq!(refused(unreachable(), CLAIM_REFUSED), UNREACHABLE);
        assert_eq!(
            refused(
                forbidden(
                    "the code is wrong or expired, or this daemon has an owner already; run \
                     `herder claim` on it for a new code"
                ),
                CLAIM_REFUSED
            ),
            CLAIM_REFUSED
        );
    }

    #[test]
    fn a_passkey_that_does_not_verify_is_not_blamed_on_the_code() {
        let forbidden = |message: &str| Error::Rejected {
            info: ErrorInfo {
                code: ErrorCode::Forbidden,
                message: message.to_owned(),
            },
        };
        for (message, why) in [
            ("the passkey's signature does not verify", INVITE_REFUSED),
            ("the new passkey does not verify", CLAIM_REFUSED),
        ] {
            let said = refused(forbidden(message), why);
            assert_eq!(said, format!("The machine refused: {message}."));
        }
    }

    #[test]
    fn a_certificate_that_is_not_the_pinned_one_is_not_called_unreachable() {
        let mismatch = Error::Unreachable {
            message: "wss://hub.example.com: the daemon's certificate fingerprint is ab12, not \
                      the paired cd34; it may be an impostor"
                .to_owned(),
        };
        assert_eq!(describe(mismatch.clone()), NOT_THE_MACHINE);
        // Nor is it called an expired link once the link's time ran out.
        let at = Timestamp::from_second(1_800_000_000).expect("a time");
        let later = Timestamp::from_second(1_800_000_060).expect("a time");
        assert_eq!(
            describe_link(mismatch, None, Some(at), later),
            NOT_THE_MACHINE
        );
    }

    #[test]
    fn a_pasted_link_says_whose_passkey_and_by_when() {
        let at = Timestamp::from_second(1_800_000_000).expect("a time");
        let later = Timestamp::from_second(1_800_000_060).expect("a time");
        assert_eq!(
            link_about("Ada", None, at),
            "Signs in as Ada, with their passkey."
        );
        assert!(
            link_about("Ada", Some(later), at).ends_with(&format!(" Use it by {}.", clock(later)))
        );
        assert!(link_about("Ada", Some(at), later).contains("Its time ran out at "));
    }

    /// Texts name the web app as its address without the scheme and the last slash.
    #[test]
    fn the_web_apps_name_is_its_address_shown() {
        assert_eq!(format!("https://{WEB_APP}/"), crate::WEB_APP_URL);
        assert!(!WEB_APP.contains("://") && !WEB_APP.ends_with('/'));
    }

    #[test]
    fn each_new_device_says_the_one_step_to_take_on_it() {
        assert_eq!(
            NewDevice::Browser.instruction(),
            format!("On that computer, open {WEB_APP} and click Sign in. Enter the code it shows:")
        );
        assert!(NewDevice::Phone.instruction().contains("Scan"));
        assert!(NewDevice::Computer.instruction().contains("terminal"));
        assert_eq!(
            NewDevice::ALL.map(NewDevice::label),
            [
                "Your iPhone or iPad",
                "A web browser",
                "A computer to run agents"
            ]
        );
    }

    #[test]
    fn the_browsers_that_reach_the_hub_are_named() {
        let names = |n: &[&str]| n.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            reach_words("home-hub", &names(&["build-box", "studio-mac", "mini"])),
            "Browsers on build-box, studio-mac and mini reach home-hub: they run herder. On any \
             other computer, install herder first."
        );
        assert_eq!(
            reach_words("home-hub", &names(&["build-box"])),
            "Browsers on build-box reach home-hub: it runs herder. On any other computer, \
             install herder first."
        );
        assert!(reach_words("home-hub", &[]).starts_with("A browser reaches home-hub through"));
    }

    #[test]
    fn the_welcome_page_says_how_long_a_code_has_and_why_it_ended() {
        let now = Timestamp::from_second(1_800_000_000).expect("a time");
        let at = |secs: i64| Timestamp::from_second(1_800_000_000 + secs).expect("a time");
        assert_eq!(
            welcome::waiting(at(581), now),
            "Waiting for approval · 9:41 left"
        );
        assert_eq!(
            welcome::waiting(at(-5), now),
            "Waiting for approval · 0:00 left"
        );
        assert_eq!(welcome::expired(10), "Nobody approved it in 10 minutes.");
        assert_eq!(welcome::expired(0), "Nobody approved it in time.");
    }

    #[test]
    fn a_hub_herder_here_cant_reach_is_named_with_its_fix() {
        let (title, words) = welcome::cant_reach(Some("home-hub"));
        assert_eq!(title, "Can't reach home-hub");
        assert_eq!(
            words,
            "herder on this computer runs, but can't reach your hub. Join your home network, or \
             turn on Remote access for home-hub, then try again."
        );
        // A hub that never said its name.
        let (title, words) = welcome::cant_reach(None);
        assert_eq!(title, "Can't reach your hub");
        assert!(words.contains("Remote access for your hub"), "{words}");
    }

    #[test]
    fn signing_in_says_what_it_reached() {
        assert_eq!(
            welcome::signed_in("home-hub", 3),
            "This browser is signed in to home-hub and its 3 machines."
        );
        assert_eq!(
            welcome::signed_in("home-hub", 0),
            "This browser is signed in to home-hub."
        );
        let (title, words) = welcome::join("home-hub", 3);
        assert_eq!(title, "Sign in to home-hub");
        assert_eq!(
            words,
            "From your sign-in link. Your passkey signs this browser in to home-hub and its 3 \
             machines."
        );
    }

    #[test]
    fn a_link_with_no_expiry_says_none() {
        assert_eq!(expiry_words(None), None);
        let at = Timestamp::from_second(1_800_000_000).expect("a time");
        assert!(expiry_words(Some(at)).is_some_and(|words| words.starts_with("Use it by ")));
    }
}
