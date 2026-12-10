//! The links a person's devices pass each other, as text and as a QR code.
//!
//! A link names one or more machines, each as a group of query parameters: one or more
//! `host`, then `fp`, then `code` for a link that carries one, then an optional `name`. A
//! group is complete once it has its hosts, fingerprint and code; the next `host`, `fp` or
//! `code` after a complete group starts the next group, while a `name` belongs to the group
//! it follows.
//!
//! - `herder://own?host=<addr>&fp=<sha256 hex>&code=<code>&name=<name>`: a fresh daemon, or
//!   one `herder claim` ran on, waiting for an owner to claim it (`claim_ownership`).
//! - `herder://login?host=<addr>&fp=<sha256 hex>&code=<code>`: a terminal's `herder login`,
//!   waiting for an app of the person to approve it (`approve_login`).
//! - `herder://fleet?person=<name>&passkey=<credential id>&host=<addr>&fp=<sha256 hex>&name=<name>&host=…`:
//!   the machines a device shares with another device of the same person, which signs in to
//!   each with that person's passkey: `person` names them once, and each `passkey` is the
//!   credential id of one of their passkeys, base64url. Neither belongs to a machine's group.
//!   It carries no code, so it grants nothing by itself. A machine reached through a hub (a
//!   `hub://` host) has its host id, `id`; a route through the link's hub, the machine with a
//!   pass, is written `hub://` alone, which saves the link a host id per machine. The hub has its
//!   sign-in pass ([`SignInPass`]): a temporary WireGuard peer as `wgkey` (its private key),
//!   `wgpeer` (the hub's public key), `wgip` (its address in the tunnel), `wghub` (the hub's
//!   herder port in the tunnel) and `wgend` (the endpoint), and a relay token as `relay` (the
//!   relay's URL), `token` and `until` (when it expires, in Unix seconds). Like `name`, these
//!   belong to the group they follow.

use std::fmt;
use std::str::FromStr;

use herder_protocol::{
    HostId, RelayGrant, SignInPass, Timestamp, WireGuardEnrollment, WireGuardPass,
};
use url::Url;

use crate::{Error, address};

/// The `herder://fleet` link [`crate::Client::share`] makes: the person who shares it, and
/// machines by address and fingerprint, for another device of theirs to sign in to with one of
/// their passkeys ([`crate::Client::sign_in`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FleetLink {
    /// Who shares it, and the passkeys the other device signs in with.
    pub person: FleetPerson,
    /// The machines, in the link's order; never empty.
    pub machines: Vec<FleetMachine>,
}

/// The person who shares a [`FleetLink`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FleetPerson {
    /// Their name, as their machines know them.
    pub name: String,
    /// Their passkeys' credential ids, base64url; never empty. Signing in from the link
    /// accepts only an assertion by one of them (`allow_credentials`).
    pub passkeys: Vec<String>,
}

/// One machine of a [`FleetLink`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FleetMachine {
    /// Addresses the daemon may be reached at, as `host:port`; try them in order.
    pub hosts: Vec<String>,
    /// SHA-256 of the daemon's certificate, lowercase hex: the client pins it.
    pub fingerprint: String,
    /// The machine's name on the sharing device, to show until signed in; `None` when the
    /// link has none.
    pub name: Option<String>,
    /// The machine's host id, for one reached through a hub or its relay: what those routes
    /// name it by. `None` for one reached at its own addresses only.
    pub host_id: Option<HostId>,
    /// A short-lived way in to a hub through the routes it runs, which the sharing device got
    /// from it (`get_sign_in_pass`); `None` for any other machine, and when the hub runs none.
    pub pass: Option<SignInPass>,
}

impl FleetMachine {
    /// The machine at `hosts` with certificate `fingerprint`, as an address names it: with no
    /// name, host id or pass.
    pub fn at(hosts: Vec<String>, fingerprint: String) -> Self {
        Self {
            hosts,
            fingerprint,
            name: None,
            host_id: None,
            pass: None,
        }
    }
}

/// The `herder://login` link `herder login` shows: the machine a terminal waits on, and the
/// code an app of the person approves it with (`approve_login`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginUri {
    /// Addresses the daemon may be reached at, as `host:port`; try them in order.
    pub hosts: Vec<String>,
    /// SHA-256 of the daemon's certificate, lowercase hex.
    pub fingerprint: String,
    /// The login request's code, `XXX-XXX`.
    pub code: String,
}

/// The `herder://own` link a daemon waiting for an owner shows, after `herder service
/// install` or `herder claim`: the machine, and the code that claims it (`claim_ownership`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnUri {
    /// Addresses the daemon may be reached at, as `host:port`; try them in order.
    pub hosts: Vec<String>,
    /// SHA-256 of the daemon's certificate, lowercase hex.
    pub fingerprint: String,
    /// The claim code, as the daemon's terminal shows it; the daemon ignores its case and
    /// separators.
    pub code: String,
    /// The machine's name, for the app to show while it asks; `None` when the link has none.
    pub name: Option<String>,
}

/// One machine's parameters, as a link carries them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Group {
    hosts: Vec<String>,
    fingerprint: Option<String>,
    code: Option<String>,
    name: Option<String>,
    /// The fleet link's other parameters of the machine ([`ATTACHED`]), in their order.
    attached: Vec<(String, String)>,
}

/// A fleet link's parameters of a machine besides its hosts, fingerprint and name, which
/// belong to the group they follow.
const ATTACHED: [&str; 9] = [
    "id", "wgkey", "wgpeer", "wgip", "wghub", "wgend", "relay", "token", "until",
];

/// Formats the link, `herder://fleet?…`, with the person first.
impl fmt::Display for FleetLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut person = vec![("person", self.person.name.as_str())];
        person.extend(
            self.person
                .passkeys
                .iter()
                .map(|id| ("passkey", id.as_str())),
        );
        let through = self.hub().map(|hub| address::through_hub(&hub));
        let groups: Vec<Group> = self
            .machines
            .iter()
            .map(|machine| Group {
                hosts: machine
                    .hosts
                    .iter()
                    .map(|host| match &through {
                        Some(through) if host == through => THROUGH_HUB.to_owned(),
                        _ => host.clone(),
                    })
                    .collect(),
                fingerprint: Some(machine.fingerprint.clone()),
                code: None,
                name: machine.name.clone(),
                attached: attached(machine),
            })
            .collect();
        format(FLEET, &person, &groups, f)
    }
}

impl FromStr for FleetLink {
    type Err = Error;

    /// Parses a link of a person and one or more machines; fails with [`Error::InvalidLink`],
    /// also for a link with a code, which a fleet link never has, and one that does not name
    /// its person and at least one of their passkeys.
    fn from_str(text: &str) -> Result<Self, Error> {
        let url = herder_url(FLEET, text)?;
        let mut name = None;
        let mut passkeys = Vec::new();
        for (key, value) in url.query_pairs() {
            match &*key {
                "person" => {
                    if name.replace(value.into_owned()).is_some() {
                        return Err(invalid("the link names its person twice"));
                    }
                }
                "passkey" => passkeys.push(value.into_owned()),
                _ => {}
            }
        }
        let Some(name) = name.filter(|name| !name.is_empty()) else {
            return Err(invalid("the link names no person"));
        };
        if passkeys.is_empty() || passkeys.iter().any(String::is_empty) {
            return Err(invalid("the link names none of its person's passkeys"));
        }
        let machines = groups(FLEET, &url, false)?
            .into_iter()
            .map(|group| {
                let (host_id, pass) = detach(&group.attached)?;
                Ok(FleetMachine {
                    hosts: group.hosts,
                    fingerprint: group.fingerprint.unwrap_or_default(),
                    name: group.name,
                    host_id,
                    pass,
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let mut link = Self {
            person: FleetPerson { name, passkeys },
            machines,
        };
        let through = link.hub().map(|hub| address::through_hub(&hub));
        for host in link.machines.iter_mut().flat_map(|m| m.hosts.iter_mut()) {
            if host == THROUGH_HUB {
                *host = through
                    .clone()
                    .ok_or_else(|| invalid("the link names no hub to go through"))?;
            }
        }
        Ok(link)
    }
}

impl FleetLink {
    /// The link's hub: the machine with a sign-in pass, by its host id.
    fn hub(&self) -> Option<HostId> {
        self.machines
            .iter()
            .find(|machine| machine.pass.is_some())
            .and_then(|machine| machine.host_id.clone())
    }
}

/// How a fleet link writes a route through its own hub.
const THROUGH_HUB: &str = "hub://";

/// Formats the link, `herder://login?…`.
impl fmt::Display for LoginUri {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let group = Group {
            hosts: self.hosts.clone(),
            fingerprint: Some(self.fingerprint.clone()),
            code: Some(self.code.clone()),
            name: None,
            attached: Vec::new(),
        };
        format(LOGIN, &[], &[group], f)
    }
}

impl FromStr for LoginUri {
    type Err = Error;

    /// Parses a `herder://login` link; fails with [`Error::InvalidLink`].
    fn from_str(text: &str) -> Result<Self, Error> {
        let Group {
            hosts,
            fingerprint,
            code,
            ..
        } = one(LOGIN, text)?;
        Ok(Self {
            hosts,
            fingerprint: fingerprint.unwrap_or_default(),
            code: code.unwrap_or_default(),
        })
    }
}

/// Formats the link, `herder://own?…`, with the name last.
impl fmt::Display for OwnUri {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let group = Group {
            hosts: self.hosts.clone(),
            fingerprint: Some(self.fingerprint.clone()),
            code: Some(self.code.clone()),
            name: self.name.clone(),
            attached: Vec::new(),
        };
        format(OWN, &[], &[group], f)
    }
}

impl FromStr for OwnUri {
    type Err = Error;

    /// Parses a `herder://own` link, skipping parameters it does not know; fails with
    /// [`Error::InvalidLink`].
    fn from_str(text: &str) -> Result<Self, Error> {
        let Group {
            hosts,
            fingerprint,
            code,
            name,
            ..
        } = one(OWN, text)?;
        Ok(Self {
            hosts,
            fingerprint: fingerprint.unwrap_or_default(),
            code: code.unwrap_or_default(),
            name,
        })
    }
}

/// The kinds of link, as their host part.
const FLEET: &str = "fleet";
const LOGIN: &str = "login";
const OWN: &str = "own";

/// The one machine of a `herder://<kind>` link with a code, which has its fingerprint and code.
fn one(kind: &str, text: &str) -> Result<Group, Error> {
    let mut groups = groups(kind, &herder_url(kind, text)?, true)?;
    if groups.len() != 1 {
        return Err(invalid(&format!(
            "the {kind} link names {} machines, not one",
            groups.len()
        )));
    }
    Ok(groups.remove(0))
}

/// Formats a `herder://<kind>` link of the parameters `before` the groups, then the groups.
fn format(
    kind: &str,
    before: &[(&str, &str)],
    groups: &[Group],
    f: &mut fmt::Formatter<'_>,
) -> fmt::Result {
    let mut url = format!("herder://{kind}?");
    let start = url.len();
    let mut query = url::form_urlencoded::Serializer::for_suffix(&mut url, start);
    query.extend_pairs(before);
    for group in groups {
        for host in &group.hosts {
            query.append_pair("host", host);
        }
        if let Some(fingerprint) = &group.fingerprint {
            query.append_pair("fp", fingerprint);
        }
        if let Some(code) = &group.code {
            query.append_pair("code", code);
        }
        if let Some(name) = &group.name {
            query.append_pair("name", name);
        }
        query.extend_pairs(&group.attached);
    }
    query.finish();
    f.write_str(&url)
}

impl Group {
    fn complete(&self, coded: bool) -> bool {
        !self.hosts.is_empty() && self.fingerprint.is_some() && (!coded || self.code.is_some())
    }

    /// The group, once it has everything a link of its kind needs.
    fn finish(self, coded: bool) -> Result<Self, Error> {
        if self.fingerprint.is_none() || (coded && self.code.is_none()) {
            return Err(invalid(if coded {
                "the link lacks the fingerprint or the code"
            } else {
                "the link lacks a fingerprint"
            }));
        }
        if self.hosts.is_empty() {
            return Err(invalid("the link names no daemon address"));
        }
        Ok(self)
    }
}

/// `text` as a `herder://<kind>` link.
fn herder_url(kind: &str, text: &str) -> Result<Url, Error> {
    let url = Url::parse(text).map_err(|err| invalid(&format!("not a {kind} link: {err}")))?;
    if url.scheme() != "herder" || url.host_str() != Some(kind) {
        return Err(invalid(&format!("not a herder://{kind} link")));
    }
    Ok(url)
}

/// The machines of `url`, a `herder://<kind>` link, each with a code when `coded`.
fn groups(kind: &str, url: &Url, coded: bool) -> Result<Vec<Group>, Error> {
    let mut machines = Vec::new();
    let mut group = Group::default();
    for (key, value) in url.query_pairs() {
        let attached = kind == FLEET && ATTACHED.contains(&&*key);
        if !attached && !matches!(&*key, "host" | "fp" | "code" | "name") {
            continue;
        }
        if !coded && key == "code" {
            return Err(invalid(&format!("a {kind} link carries no code")));
        }
        // A name belongs to the group it follows, so it never starts the next one; nor does
        // anything else attached to the machine.
        if key != "name" && !attached && group.complete(coded) {
            machines.push(std::mem::take(&mut group).finish(coded)?);
        }
        let value = value.into_owned();
        let repeated = match &*key {
            _ if attached => {
                let repeated = group.attached.iter().any(|(held, _)| *held == key);
                group.attached.push((key.clone().into_owned(), value));
                repeated
            }
            "host" => {
                group.hosts.push(value);
                false
            }
            "fp" => group.fingerprint.replace(value).is_some(),
            "name" => group.name.replace(value).is_some(),
            _ => group.code.replace(value).is_some(),
        };
        if repeated {
            return Err(invalid(&format!("the link names a machine's {key} twice")));
        }
    }
    machines.push(group.finish(coded)?);
    Ok(machines)
}

/// What a fleet link carries of `machine` besides its hosts, fingerprint and name.
fn attached(machine: &FleetMachine) -> Vec<(String, String)> {
    let mut attached = Vec::new();
    let mut add = |key: &str, value: &str| attached.push((key.to_owned(), value.to_owned()));
    if let Some(host_id) = &machine.host_id {
        add("id", host_id.as_str());
    }
    let pass = machine.pass.as_ref();
    if let Some(wireguard) = pass.and_then(|pass| pass.wireguard.as_ref()) {
        add("wgkey", &wireguard.private_key);
        add("wgpeer", &wireguard.enrollment.hub_public_key);
        add("wgip", &wireguard.enrollment.address);
        add("wghub", &wireguard.enrollment.hub_address);
        add("wgend", &wireguard.enrollment.endpoint);
    }
    if let Some(relay) = pass.and_then(|pass| pass.relay.as_ref()) {
        add("relay", &relay.url);
        add("token", &relay.token);
        add("until", &relay.expires_at.as_second().to_string());
    }
    attached
}

/// A machine's host id and sign-in pass, from what a fleet link `attached` to it.
fn detach(attached: &[(String, String)]) -> Result<(Option<HostId>, Option<SignInPass>), Error> {
    let get = |key: &str| {
        attached
            .iter()
            .find(|(held, _)| held == key)
            .map(|(_, value)| value.clone())
    };
    let all = |keys: &[&str], what: &str| -> Result<Option<Vec<String>>, Error> {
        let values: Vec<Option<String>> = keys.iter().map(|key| get(key)).collect();
        if values.iter().all(Option::is_none) {
            return Ok(None);
        }
        values
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .map(Some)
            .ok_or_else(|| invalid(&format!("the link has part of a machine's {what}")))
    };
    let wireguard = all(
        &["wgkey", "wgpeer", "wgip", "wghub", "wgend"],
        "WireGuard pass",
    )?
    .map(|values| {
        let [private_key, hub_public_key, address, hub_address, endpoint] =
            <[String; 5]>::try_from(values).map_err(|_| invalid("a WireGuard pass"))?;
        Ok::<_, Error>(WireGuardPass {
            private_key,
            enrollment: WireGuardEnrollment {
                endpoint,
                hub_public_key,
                address,
                hub_address,
            },
        })
    })
    .transpose()?;
    let relay = all(&["relay", "token", "until"], "relay pass")?
        .map(|values| {
            let [url, token, until] =
                <[String; 3]>::try_from(values).map_err(|_| invalid("a relay pass"))?;
            let expires_at = until
                .parse::<i64>()
                .ok()
                .and_then(|seconds| Timestamp::from_second(seconds).ok())
                .ok_or_else(|| invalid(&format!("{until} is not a time in Unix seconds")))?;
            Ok::<_, Error>(RelayGrant {
                url,
                token,
                expires_at,
            })
        })
        .transpose()?;
    let pass = (wireguard.is_some() || relay.is_some()).then_some(SignInPass { wireguard, relay });
    Ok((get("id").map(HostId::new), pass))
}

fn invalid(message: &str) -> Error {
    Error::InvalidLink {
        message: message.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The person of the links below, and how a link names them.
    fn alice() -> FleetPerson {
        FleetPerson {
            name: "alice".into(),
            passkeys: vec!["Y3JlZC0x".into()],
        }
    }
    const ALICE: &str = "person=alice&passkey=Y3JlZC0x";

    fn machine(host: &str, fingerprint: &str) -> FleetMachine {
        FleetMachine {
            hosts: vec![host.into()],
            fingerprint: fingerprint.repeat(32),
            name: None,
            host_id: None,
            pass: None,
        }
    }

    #[test]
    fn a_fleet_link_round_trips_and_carries_no_code() {
        let mut first = machine("192.168.1.5:7447", "ab");
        first.hosts.push("[fd00::1]:7447".into());
        let link = FleetLink {
            person: alice(),
            machines: vec![first, machine("10.0.0.9:7447", "cd")],
        };
        let text = link.to_string();
        assert_eq!(
            text,
            format!(
                "herder://fleet?{ALICE}&host=192.168.1.5%3A7447&host=%5Bfd00%3A%3A1%5D%3A7447\
                 &fp={}&host=10.0.0.9%3A7447&fp={}",
                "ab".repeat(32),
                "cd".repeat(32)
            )
        );
        assert_eq!(text.parse::<FleetLink>().unwrap(), link);
        // A group's parameters may come in any order.
        let reordered: FleetLink = format!("herder://fleet?fp=a&{ALICE}&host=c")
            .parse()
            .unwrap();
        assert_eq!(
            reordered.machines,
            [FleetMachine {
                hosts: vec!["c".into()],
                fingerprint: "a".into(),
                name: None,
                host_id: None,
                pass: None,
            }]
        );
        let fp = "ab".repeat(32);
        for text in [
            format!("herder://fleet?{ALICE}&host=a&fp={fp}&code=X"),
            format!("herder://fleet?{ALICE}&host=a&fp={fp}&fp={fp}"),
            format!("herder://fleet?{ALICE}&host=a&fp={fp}&host=b"),
            format!("herder://fleet?{ALICE}&host=a"),
            format!("herder://fleet?{ALICE}"),
            format!("herder://pair?host=a&fp={fp}&code=X"),
            format!("https://fleet?host=a&fp={fp}"),
        ] {
            assert!(
                matches!(text.parse::<FleetLink>(), Err(Error::InvalidLink { .. })),
                "{text}"
            );
        }
    }

    #[test]
    fn a_fleet_link_names_its_machines() {
        let mut hub = machine("100.64.0.7:7447", "cd");
        hub.name = Some("draugelis's hub".into());
        let mut mac = machine("192.168.1.5:7447", "ab");
        mac.name = Some("Coingate-CJH9FXV367".into());
        let link = FleetLink {
            person: alice(),
            machines: vec![mac, machine("10.0.0.9:7447", "ef"), hub],
        };
        let text = link.to_string();
        assert_eq!(
            text,
            format!(
                "herder://fleet?{ALICE}&host=192.168.1.5%3A7447&fp={}&name=Coingate-CJH9FXV367\
                 &host=10.0.0.9%3A7447&fp={}\
                 &host=100.64.0.7%3A7447&fp={}&name=draugelis%27s+hub",
                "ab".repeat(32),
                "ef".repeat(32),
                "cd".repeat(32)
            )
        );
        assert_eq!(text.parse::<FleetLink>().unwrap(), link);

        // A name belongs to the group it follows, wherever in that group it comes.
        let named: FleetLink =
            format!("herder://fleet?name=one&host=a&fp=b&{ALICE}&host=c&name=two&fp=d")
                .parse()
                .unwrap();
        let names: Vec<_> = named.machines.iter().map(|m| m.name.as_deref()).collect();
        assert_eq!(names, [Some("one"), Some("two")]);
        assert!(matches!(
            format!("herder://fleet?{ALICE}&host=a&fp=b&name=x&name=y").parse::<FleetLink>(),
            Err(Error::InvalidLink { .. })
        ));
    }

    #[test]
    fn a_fleet_link_names_its_person_and_their_passkeys() {
        let link = FleetLink {
            person: FleetPerson {
                name: "Tomas A.".into(),
                passkeys: vec!["Y3JlZC0x".into(), "Y3JlZC0y_-".into()],
            },
            machines: vec![machine("10.0.0.9:7447", "ab")],
        };
        let text = link.to_string();
        assert_eq!(
            text,
            format!(
                "herder://fleet?person=Tomas+A.&passkey=Y3JlZC0x&passkey=Y3JlZC0y_-\
                 &host=10.0.0.9%3A7447&fp={}",
                "ab".repeat(32)
            )
        );
        assert_eq!(text.parse::<FleetLink>().unwrap(), link);

        // The person's parameters belong to no machine, wherever they come.
        let spread: FleetLink = "herder://fleet?host=a&passkey=p1&fp=b&host=c&person=bob&fp=d\
                                 &passkey=p2"
            .parse()
            .unwrap();
        assert_eq!(
            spread.person,
            FleetPerson {
                name: "bob".into(),
                passkeys: vec!["p1".into(), "p2".into()],
            }
        );
        assert_eq!(spread.machines.len(), 2);

        // A link without its person, as one shared before they were named, signs in to
        // nothing.
        let fp = "ab".repeat(32);
        for text in [
            format!("herder://fleet?host=a&fp={fp}"),
            format!("herder://fleet?person=alice&host=a&fp={fp}"),
            format!("herder://fleet?passkey=p1&host=a&fp={fp}"),
            format!("herder://fleet?person=&passkey=p1&host=a&fp={fp}"),
            format!("herder://fleet?person=alice&passkey=&host=a&fp={fp}"),
            format!("herder://fleet?person=a&person=b&passkey=p1&host=a&fp={fp}"),
        ] {
            assert!(
                matches!(text.parse::<FleetLink>(), Err(Error::InvalidLink { .. })),
                "{text}"
            );
        }
    }

    /// A hub's sign-in pass, with both routes.
    fn pass() -> SignInPass {
        SignInPass {
            wireguard: Some(WireGuardPass {
                private_key: "yAnz5TF+lXXJte14tji3zlMNq+hd2rYUIgJBgB3fBmk=".into(),
                enrollment: WireGuardEnrollment {
                    endpoint: "home.example.net:51900".into(),
                    hub_public_key: "HIgo9xNzJMWLKASShiTqIybxZ0U3wGLiUeJ1PKf8ykw=".into(),
                    address: "10.247.255.254".into(),
                    hub_address: "10.247.0.1:7447".into(),
                },
            }),
            relay: Some(RelayGrant {
                url: "https://herder-relay.example.workers.dev".into(),
                token: "v1.eyJzdWIiOiJkMSJ9.bWFj".into(),
                expires_at: Timestamp::from_second(1_765_000_000).unwrap(),
            }),
        }
    }

    #[test]
    fn a_fleet_link_carries_the_hubs_pass_and_the_routes_through_it() {
        let mut hub = machine("192.168.1.2:7447", "cd");
        hub.host_id = Some(HostId::new("hub-1"));
        hub.pass = Some(pass());
        let mut host = machine("192.168.1.5:7447", "ab");
        host.hosts.push("hub://hub-1".into());
        host.host_id = Some(HostId::new("host-1"));
        host.name = Some("devbox".into());
        let link = FleetLink {
            person: alice(),
            machines: vec![hub, host, machine("10.0.0.9:7447", "ef")],
        };
        let text = link.to_string();
        assert_eq!(text.parse::<FleetLink>().unwrap(), link);
        assert!(
            text.contains("&id=hub-1&wgkey=yAnz5TF%2BlXXJ"),
            "the pass follows its machine: {text}"
        );
        assert!(
            text.contains("&until=1765000000&host=192.168.1.5"),
            "{text}"
        );
        assert!(
            text.contains("&host=hub%3A%2F%2F&fp="),
            "a route through the link's hub names it by the link: {text}"
        );
        // A route through a hub the link does not carry names it.
        let mut elsewhere = link.clone();
        elsewhere.machines[1].hosts[1] = "hub://hub-2".into();
        let text = elsewhere.to_string();
        assert!(text.contains("hub%3A%2F%2Fhub-2"), "{text}");
        assert_eq!(text.parse::<FleetLink>().unwrap(), elsewhere);

        // Only the relay, or only WireGuard.
        for (wireguard, relay) in [(true, false), (false, true)] {
            let mut only = link.clone();
            let pass = only.machines[0].pass.as_mut().unwrap();
            if !wireguard {
                pass.wireguard = None;
            }
            if !relay {
                pass.relay = None;
            }
            assert_eq!(only.to_string().parse::<FleetLink>().unwrap(), only);
        }

        // A link shared before passes, or by a device without a hub, has none.
        let fp = "ab".repeat(32);
        let old: FleetLink = format!("herder://fleet?{ALICE}&host=a&fp={fp}&name=x")
            .parse()
            .unwrap();
        assert_eq!(old.machines[0].pass, None);
        assert_eq!(old.machines[0].host_id, None);

        // A pass in part, or twice, is no pass.
        for text in [
            format!("herder://fleet?{ALICE}&host=a&fp={fp}&wgkey=k"),
            format!("herder://fleet?{ALICE}&host=a&fp={fp}&relay=r&token=t"),
            format!("herder://fleet?{ALICE}&host=a&fp={fp}&relay=r&token=t&until=soon"),
            format!("herder://fleet?{ALICE}&host=a&fp={fp}&id=a&id=b"),
            format!("herder://fleet?{ALICE}&host=a&host=hub%3A%2F%2F&fp={fp}&id=a"),
        ] {
            assert!(
                matches!(text.parse::<FleetLink>(), Err(Error::InvalidLink { .. })),
                "{text}"
            );
        }
    }

    #[test]
    fn login_and_own_links_round_trip_and_are_not_fleet_links() {
        let login = LoginUri {
            hosts: vec!["10.0.4.17:7447".into(), "[fd00::1]:7447".into()],
            fingerprint: "ab".repeat(32),
            code: "K7Q-4PD".into(),
        };
        let text = login.to_string();
        assert!(
            text.starts_with("herder://login?host=10.0.4.17%3A7447&host="),
            "{text}"
        );
        assert_eq!(text.parse::<LoginUri>().unwrap(), login);
        assert!(text.parse::<FleetLink>().is_err());
        assert!(text.parse::<OwnUri>().is_err());

        let own = OwnUri {
            hosts: vec!["10.0.4.17:7447".into()],
            fingerprint: "cd".repeat(32),
            code: "K7Q-4PD".into(),
            name: Some("new server".into()),
        };
        let text = own.to_string();
        assert!(text.starts_with("herder://own?host="), "{text}");
        assert_eq!(text.parse::<OwnUri>().unwrap(), own);
        assert!(text.parse::<LoginUri>().is_err());
        assert!("herder://login?host=a&fp=b".parse::<LoginUri>().is_err());
        let two = "herder://login?host=a&fp=b&code=c&host=d&fp=e&code=f";
        let err = two.parse::<LoginUri>().unwrap_err();
        assert!(err.to_string().contains("2 machines"), "{err}");

        // As `herder service install` prints it, with parameters it does not know and a
        // code typed loosely, which the daemon normalizes.
        let printed: OwnUri = "herder://own?host=a%3A7447&host=b%3A7447&fp=ab&code=k7q4pd\
                               &name=draugelis&role=owner"
            .parse()
            .unwrap();
        assert_eq!(
            printed,
            OwnUri {
                hosts: vec!["a:7447".into(), "b:7447".into()],
                fingerprint: "ab".into(),
                code: "k7q4pd".into(),
                name: Some("draugelis".into()),
            }
        );
        let unnamed: OwnUri = "herder://own?host=a&fp=b&code=c".parse().unwrap();
        assert_eq!(unnamed.name, None);
        assert!(!unnamed.to_string().contains("name"));
    }
}
