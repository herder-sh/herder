//! What an approval shows of the login it approves: which device waits, from where and since
//! when, as its machine recorded them, before the passkey signs.

use herder_client_core::Error;
use herder_protocol::{CommandResult, ErrorCode, LoginRoute, Timestamp};
use jiff::tz::TimeZone;

use crate::hub::ago;

/// What every approval of a sign-in advises.
pub const ADVICE: &str = "Approve only a login you started just now.";

/// A waiting login, as its machine tells of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Waiting {
    Known {
        /// What the device calls itself.
        client: String,
        address: Option<String>,
        route: LoginRoute,
        started_at: Timestamp,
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
            }) => Ok(Self::Known {
                client,
                address,
                route,
                started_at,
            }),
            Ok(_) => Err(local("The machine answered something else.")),
            Err(Error::Rejected { info })
                if info.code == ErrorCode::BadRequest
                    && info.message.contains("unknown variant `") =>
            {
                Ok(Self::Untold)
            }
            Err(Error::Rejected { info }) if info.code == ErrorCode::NotFound => Err(local(
                "Nothing waits to sign in with that code on that machine. Check the code, or \
                 start the login again.",
            )),
            Err(err) => Err(err),
        }
    }

    /// The facts to show, each with its name; none from a machine that tells nothing.
    pub fn facts(&self, now: Timestamp, tz: &TimeZone) -> Vec<(&'static str, String)> {
        let Self::Known {
            client,
            address,
            route,
            started_at,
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

#[cfg(test)]
mod tests {
    use herder_protocol::ErrorInfo;

    use super::*;

    fn at(time: &str) -> Timestamp {
        format!("2026-10-03T{time}Z").parse().unwrap()
    }

    fn login(client: &str, address: Option<&str>, route: LoginRoute) -> Waiting {
        Waiting::read(Ok(CommandResult::WaitingLogin {
            client: client.into(),
            address: address.map(Into::into),
            route,
            started_at: at("12:00:00"),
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
