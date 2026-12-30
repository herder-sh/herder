//! What an approval shows of the login it approves: which device waits, from where and since
//! when, as its machine recorded them, before the passkey signs. And finding the hub a browser
//! waits on.

use std::pin::pin;
use std::time::Duration;

use futures_util::future::{Either, select};
use herder_client_core::Error;
use herder_protocol::{CommandResult, ErrorCode, HostId, LoginRoute, Timestamp};
use jiff::tz::TimeZone;

use crate::hub::ago;
use crate::people;

/// Time a machine gets to say what waits with a code.
pub const LOOK_UP_TIMEOUT: Duration = Duration::from_secs(15);

/// What every approval of a sign-in advises.
pub const ADVICE: &str = "Approve only a login you started just now.";

/// What a machine with no login waiting for a code means.
pub const NOTHING_WAITS: &str = "Nothing waits to sign in with that code on that machine. Check \
     the code, or start the login again.";

/// A waiting login, as its machine tells of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Waiting {
    Known {
        /// What the device calls itself.
        client: String,
        address: Option<String>,
        route: LoginRoute,
        started_at: Timestamp,
        /// The waiting device's certificate fingerprint, which approving names so that no
        /// other device is approved in its place; `None` from a machine that doesn't tell.
        device: Option<String>,
    },
    /// The machine's herder is from before it tells.
    Untold,
}

impl Waiting {
    /// Reads a machine's `answer` to `inspect_login`. Any failure but a machine too old to
    /// know the command is an error: then there is nothing to approve.
    pub fn read(answer: Result<CommandResult, Error>) -> Result<Self, Error> {
        let local = |message: &str| Error::Local {
            message: message.to_owned(),
        };
        match answer {
            Ok(CommandResult::WaitingLogin {
                client,
                address,
                route,
                started_at,
                device,
                ..
            }) => Ok(Self::Known {
                client,
                address,
                route,
                started_at,
                device,
            }),
            Ok(_) => Err(local("The machine answered something else.")),
            Err(Error::Rejected { info })
                if info.code == ErrorCode::BadRequest
                    && info.message.contains("unknown variant `") =>
            {
                Ok(Self::Untold)
            }
            Err(Error::Rejected { info }) if info.code == ErrorCode::NotFound => {
                Err(local(NOTHING_WAITS))
            }
            Err(err) => Err(err),
        }
    }

    /// Whether the device that waits is a browser, the web app, as it names itself.
    pub fn browser(&self) -> bool {
        matches!(self, Self::Known { client, .. } if client.starts_with(crate::people::THIS_CLIENT))
    }

    /// The device the machine said waits, for approving to name.
    pub fn device(&self) -> Option<String> {
        match self {
            Self::Known { device, .. } => device.clone(),
            Self::Untold => None,
        }
    }

    /// The facts to show, each with its name; none from a machine that tells nothing.
    pub fn facts(&self, now: Timestamp, tz: &TimeZone) -> Vec<(&'static str, String)> {
        let Self::Known {
            client,
            address,
            route,
            started_at,
            ..
        } = self
        else {
            return Vec::new();
        };
        let client = if client.is_empty() {
            "No name given".to_owned()
        } else {
            client.clone()
        };
        vec![
            ("Calls itself", client),
            ("Address", from(address.as_deref(), *route)),
            ("Started", started(*started_at, now, tz)),
        ]
    }
}

/// Where a login comes from: its address and whose word that is, or why none is known.
fn from(address: Option<&str>, route: LoginRoute) -> String {
    match (address, route) {
        (Some(address), LoginRoute::Tunnel) => format!("{address}, as the tunnel reports it"),
        (Some(address), _) => format!("{address}, or a router or proxy on the way"),
        (None, LoginRoute::Hub) => "Not known: it comes through your hub".to_owned(),
        (None, LoginRoute::Tunnel) => "Not known: it comes through a tunnel".to_owned(),
        (None, _) => "Not known".to_owned(),
    }
}

/// "14:02 (3 min ago)".
pub fn started(at: Timestamp, now: Timestamp, tz: &TimeZone) -> String {
    let age = match ago(at, now).as_str() {
        "now" => "just now".to_owned(),
        age => age.to_owned(),
    };
    let clock = at.to_zoned_datetime(tz.clone()).strftime("%H:%M");
    format!("{clock} ({age})")
}

/// `answer`, or why there is none once `limit` is over.
pub async fn in_time(
    answer: impl Future<Output = Result<CommandResult, Error>>,
    limit: impl Future<Output = ()>,
) -> Result<CommandResult, Error> {
    match select(pin!(answer), pin!(limit)).await {
        Either::Left((answer, _)) => answer,
        Either::Right(_) => Err(Error::Local {
            message: "The machine didn't answer in time. Check that it's on and connected, then \
                      try again."
                .to_owned(),
        }),
    }
}

/// A browser waiting to sign in to a hub's web hostname, as the hub describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserRequest {
    pub host: HostId,
    pub hostname: String,
    /// "Safari on macOS".
    pub client: String,
    pub code: String,
    /// When it asked; none from a hub too old to tell.
    pub started_at: Option<Timestamp>,
    pub expires_at: Timestamp,
}

/// The browser waiting with `code` on one of `hosts`, on `hostname` when given, by what
/// `inspect` hears from each in turn.
pub async fn find_browser<F>(
    hosts: impl IntoIterator<Item = HostId>,
    code: &str,
    hostname: Option<&str>,
    inspect: impl Fn(HostId) -> F,
) -> Result<BrowserRequest, String>
where
    F: Future<Output = Result<CommandResult, Error>>,
{
    let mut untold = None;
    for host in hosts {
        match inspect(host.clone()).await {
            Ok(CommandResult::BrowserLoginRequest {
                hostname: name,
                client,
                started_at,
                expires_at,
            }) if hostname.is_none_or(|h| h == name) => {
                return Ok(BrowserRequest {
                    host,
                    hostname: name,
                    client,
                    code: code.to_owned(),
                    started_at,
                    expires_at,
                });
            }
            // It didn't say whether it knows the code: too many wrong ones, so it says to
            // wait, or no answer in time. Another hub may still know it.
            Err(Error::Rejected { info }) if info.code == ErrorCode::Conflict => {
                untold.get_or_insert(info.message);
            }
            Err(Error::Local { message }) => {
                untold.get_or_insert(message);
            }
            _ => {}
        }
    }
    Err(untold.unwrap_or_else(|| {
        format!(
            "No hub of yours has a browser waiting with {}. Check the code, or start again in \
             the browser.",
            people::halves(code)
        )
    }))
}

#[cfg(test)]
mod tests {
    use std::future::{pending, ready};

    use futures_util::FutureExt;
    use herder_protocol::ErrorInfo;

    use super::*;

    const LOCKED: &str = "too many wrong codes; wait";

    /// Looks `MNPAQRRW` up on hubs that answer as they are called: "locked" that too many
    /// wrong codes came, "knows" with the browser, any other that nothing waits.
    fn find(hubs: &[&str], hostname: Option<&str>) -> Result<BrowserRequest, String> {
        let hubs = hubs.iter().map(|hub| HostId::new(*hub));
        let refusal = |code, message: &str| {
            Err(Error::Rejected {
                info: ErrorInfo {
                    code,
                    message: message.into(),
                },
            })
        };
        find_browser(hubs, "MNPAQRRW", hostname, |host| {
            ready(match host.as_str() {
                "locked" => refusal(ErrorCode::Conflict, LOCKED),
                "knows" => Ok(CommandResult::BrowserLoginRequest {
                    hostname: "hub.example.test".into(),
                    client: "Safari on macOS".into(),
                    started_at: None,
                    expires_at: at("12:10:00"),
                }),
                _ => refusal(ErrorCode::NotFound, "no browser waits"),
            })
        })
        .now_or_never()
        .unwrap()
    }

    #[test]
    fn a_locked_out_hub_does_not_hide_the_one_that_knows_the_code() {
        let found = find(&["locked", "other", "knows"], None).unwrap();
        assert_eq!(found.host, HostId::new("knows"));
        assert_eq!(found.hostname, "hub.example.test");
        // Its word to wait counts only when no other knows the code.
        assert_eq!(find(&["locked", "other"], None).unwrap_err(), LOCKED);
        assert_eq!(
            find(&["locked", "knows"], Some("else.example.test")).unwrap_err(),
            LOCKED
        );
        let none = find(&["other"], None).unwrap_err();
        assert!(none.starts_with("No hub of yours"), "{none}");
    }

    #[test]
    fn a_look_up_ends_when_the_machine_does_not_answer() {
        let away = in_time(pending(), ready(())).now_or_never().unwrap();
        let why = away.unwrap_err().to_string();
        assert!(why.contains("didn't answer in time"), "{why}");
        let answered = in_time(ready(Ok(CommandResult::Applied)), pending());
        assert!(answered.now_or_never().unwrap().is_ok());
    }

    fn at(time: &str) -> Timestamp {
        format!("2026-10-03T{time}Z").parse().unwrap()
    }

    fn login(client: &str, address: Option<&str>, route: LoginRoute) -> Waiting {
        Waiting::read(Ok(CommandResult::WaitingLogin {
            client: client.into(),
            address: address.map(Into::into),
            route,
            started_at: at("12:00:00"),
            device: None,
            peer: None,
        }))
        .unwrap()
    }

    fn rejected(code: ErrorCode, message: &str) -> Result<Waiting, Error> {
        Waiting::read(Err(Error::Rejected {
            info: ErrorInfo {
                code,
                message: message.into(),
            },
        }))
    }

    #[test]
    fn a_waiting_login_says_which_device_from_where_and_when() {
        let facts = |login: Waiting| {
            login
                .facts(at("12:03:10"), &TimeZone::UTC)
                .into_iter()
                .map(|(_, value)| value)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            facts(login(
                "herder-tui/0.33.0",
                Some("203.0.113.7"),
                LoginRoute::Direct
            )),
            [
                "herder-tui/0.33.0",
                "203.0.113.7, or a router or proxy on the way",
                "12:00 (3 min ago)"
            ]
        );
        assert_eq!(
            facts(login("", None, LoginRoute::Hub))[..2],
            ["No name given", "Not known: it comes through your hub"]
        );
        assert_eq!(
            facts(login("x", Some("203.0.113.7"), LoginRoute::Tunnel))[1],
            "203.0.113.7, as the tunnel reports it"
        );
        assert_eq!(
            facts(login("x", None, LoginRoute::Tunnel))[1],
            "Not known: it comes through a tunnel"
        );
        assert_eq!(
            started(at("12:00:00"), at("12:00:20"), &TimeZone::UTC),
            "12:00 (just now)"
        );
    }

    #[test]
    fn approving_names_the_device_the_machine_said_waits() {
        let told = Waiting::read(Ok(CommandResult::WaitingLogin {
            client: "herder-web".into(),
            address: None,
            route: LoginRoute::Direct,
            started_at: at("12:00:00"),
            device: Some("ab".repeat(32)),
            peer: Some("192.0.2.4:51234".into()),
        }))
        .unwrap();
        assert_eq!(told.device(), Some("ab".repeat(32)));
        assert_eq!(login("x", None, LoginRoute::Direct).device(), None);
        assert_eq!(Waiting::Untold.device(), None);
    }

    #[test]
    fn only_a_machine_too_old_to_tell_is_approved_without_details() {
        let old = rejected(
            ErrorCode::BadRequest,
            "invalid message: unknown variant `inspect_login`, expected one of `send_prompt`",
        );
        assert_eq!(old.unwrap(), Waiting::Untold);
        assert!(
            Waiting::Untold
                .facts(at("12:00:00"), &TimeZone::UTC)
                .is_empty()
        );
        for (code, message) in [
            (ErrorCode::NotFound, "no device is waiting"),
            (ErrorCode::Conflict, "too many codes"),
            (ErrorCode::BadRequest, "invalid message"),
        ] {
            assert!(rejected(code, message).is_err(), "{message}");
        }
        assert!(Waiting::read(Err(Error::Closed)).is_err());
        assert!(Waiting::read(Ok(CommandResult::Applied)).is_err());
    }
}
