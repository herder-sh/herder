//! What a person pastes to add a machine: a herder link, or the `wss://` address of a machine
//! or its hub. A browser's only way out is a WebSocket, so a bare `host:port` is turned away
//! with where to set up an address it can reach (docs/specs/web-app.md).

use std::str::FromStr;

use herder_client_core::{FleetLink, FleetMachine, LoginUri, OwnUri};
use herder_protocol::Timestamp;

/// Where a machine with no `wss://` address learns to get one.
pub const REMOTE_ACCESS: &str =
    "https://github.com/herder-sh/herder/blob/main/docs/public-access.md";

/// Where a person gets the link a browser signs in with.
pub const WHERE_TO_GET: &str =
    "On your Mac or iPhone: Hub › Add › A web browser › No herder on that computer?";

/// The sign-in link that opens the web app straight into signing in with `link`, a
/// `herder://fleet` link: `https://app.herder.sh/#join=<the link, percent-encoded>`. The
/// fragment never reaches the web app's server.
pub fn sign_in_link(link: &str) -> String {
    let encoded: String = url::form_urlencoded::byte_serialize(link.as_bytes()).collect();
    format!("{}#join={encoded}", crate::WEB_APP_URL)
}

/// The `herder://fleet` link a page's fragment, `hash` as `location.hash` gives it, carries as
/// a sign-in link ([`sign_in_link`]); `None` for any other fragment.
pub fn join_link(hash: &str) -> Option<String> {
    let fragment = hash.strip_prefix('#').unwrap_or(hash);
    url::form_urlencoded::parse(fragment.as_bytes())
        .find(|(key, _)| key == "join")
        .map(|(_, link)| link.trim().to_owned())
        .filter(|link| link.starts_with("herder://fleet?"))
}

/// What was pasted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pasted {
    /// A `wss://` (or, at loopback, `ws://`) address: signing in also needs the machine's
    /// fingerprint, which a link carries.
    Address(String),
    /// A `herder://fleet` link another device of the person shared.
    Fleet(FleetLink),
    /// A terminal's `herder://login` link: the machine it waits on.
    Login(LoginUri),
    /// A fresh daemon's `herder://own` link, with its claim code.
    Own(OwnUri),
    /// A `herder://invite` link an owner made.
    Invite(InviteLink),
}

/// Reads what was pasted, or says what is wrong with it and what to do.
pub fn read(text: &str) -> Result<Pasted, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err(format!(
            "Paste the link from your other device. {WHERE_TO_GET}"
        ));
    }
    let damaged = |_| format!("This link is incomplete. Copy it again. {WHERE_TO_GET}");
    if text.starts_with("herder://fleet") {
        return FleetLink::from_str(text)
            .map(Pasted::Fleet)
            .map_err(damaged);
    }
    let from_terminal =
        |_| "This link is incomplete. Copy it again from the machine's terminal.".to_owned();
    if text.starts_with("herder://login") {
        return LoginUri::from_str(text)
            .map(Pasted::Login)
            .map_err(from_terminal);
    }
    if text.starts_with("herder://own") {
        return OwnUri::from_str(text)
            .map(Pasted::Own)
            .map_err(from_terminal);
    }
    if text.starts_with("herder://invite") {
        return InviteLink::from_str(text).map(Pasted::Invite);
    }
    if text.starts_with("herder://") {
        return Err(format!(
            "A browser can't sign in with this kind of herder link. {WHERE_TO_GET}"
        ));
    }
    address(text).map(Pasted::Address)
}

/// `text` as an address a browser reaches a machine at.
fn address(text: &str) -> Result<String, String> {
    let set_up = || {
        format!("A browser reaches a machine only at a wss:// address. Set one up: {REMOTE_ACCESS}")
    };
    let Ok(url) = url::Url::parse(text) else {
        // `host:port` is an address a browser can't use; anything else is no address at all.
        let host_port = text
            .rsplit_once(':')
            .is_some_and(|(host, port)| !host.is_empty() && port.parse::<u16>().is_ok());
        return Err(if host_port {
            set_up()
        } else {
            format!("That isn't a herder link. {WHERE_TO_GET}")
        });
    };
    let loopback = loopback(&url);
    match url.scheme() {
        "wss" => Ok(text.to_owned()),
        "ws" if loopback => Ok(text.to_owned()),
        "ws" => Err(
            "Use the machine's wss:// address: a ws:// one works only on this computer.".to_owned(),
        ),
        "https" => {
            let mut wss = url.clone();
            // An https URL of a tunnel is its wss:// address under another scheme.
            wss.set_scheme("wss")
                .map_err(|()| "That address cannot be a wss:// one.".to_owned())?;
            Ok(wss.as_str().trim_end_matches('/').to_owned())
        }
        _ => Err(set_up()),
    }
}

/// When `link`'s way in to its hub stops working: the sign-in pass's relay token's expiry, the
/// earliest when there are several. `None` for a link whose pass has no relay token, or that
/// has no pass: such a link says nothing of when it stops working.
pub fn expires(link: &FleetLink) -> Option<Timestamp> {
    link.machines
        .iter()
        .filter_map(|machine| machine.pass.as_ref()?.relay.as_ref())
        .map(|relay| relay.expires_at)
        .min()
}

/// Whether a browser can open `address`, one a link names a machine at: a `wss://` one (a
/// tunnel's, with a web-PKI certificate; `https://` names the same), or at loopback a plain
/// `ws://` (or `http://`) one, as `trunk serve` has. A `host:port`, a WireGuard route, the
/// Durable Object relay (its upgrade needs a header, which a browser can't send) and a route
/// through a hub (`hub://`) are not; [`reachable`] follows the last.
pub(crate) fn browser_opens(address: &str) -> bool {
    let Ok(url) = url::Url::parse(address) else {
        return false;
    };
    match url.scheme() {
        "wss" | "https" => true,
        "ws" | "http" => loopback(&url),
        _ => false,
    }
}

/// Whether `url` is of this computer, where a browser may open a plain `ws://` address.
fn loopback(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(domain)) => domain == "localhost",
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// Whether a browser can reach any of `machines`, as a link names them: one at an address it
/// opens, one it is signed in to already (by its fingerprint, among `held`), or one behind
/// such a hub (`hub://<its id>`). A route through a hub the link does not name counts too, as
/// the browser may be signed in to that hub already.
fn reachable(machines: &[FleetMachine], held: &[String]) -> bool {
    let direct = |machine: &FleetMachine| {
        held.iter()
            .any(|held| held.eq_ignore_ascii_case(&machine.fingerprint))
            || machine.hosts.iter().any(|host| browser_opens(host))
    };
    let through_hub = |host: &String| {
        let Some(hub) = host.strip_prefix("hub://") else {
            return false;
        };
        let mut named = machines
            .iter()
            .filter(|machine| {
                machine
                    .host_id
                    .as_ref()
                    .is_some_and(|id| id.as_str() == hub)
            })
            .peekable();
        named.peek().is_none() || named.any(direct)
    };
    machines
        .iter()
        .any(|machine| direct(machine) || machine.hosts.iter().any(through_hub))
}

/// What the sign-in form says when a browser can reach none of `machines` (see
/// [`reachable`]), naming the link's hub, the machine with a sign-in pass, when it has a name.
fn out_of_reach_words(machines: &[FleetMachine]) -> String {
    let then = "Give it a wss:// address (remote access), or sign in from the herder app.";
    let hub = machines.iter().find(|machine| machine.pass.is_some());
    match (hub, machines) {
        (Some(hub), _) => match &hub.name {
            Some(name) => format!("Your hub, {name}, has no address a browser can reach. {then}"),
            None => format!("Your hub has no address a browser can reach. {then}"),
        },
        (None, [machine]) => match &machine.name {
            Some(name) => format!("{name} has no address a browser can reach. {then}"),
            None => format!("This machine has no address a browser can reach. {then}"),
        },
        (None, _) => "None of these machines has an address a browser can reach. Give one a \
             wss:// address (remote access), or sign in from the herder app."
            .to_owned(),
    }
}

/// A fingerprint as typed or pasted: 64 hex digits, any case, maybe with separators.
pub fn fingerprint(text: &str) -> Result<String, String> {
    let hex: String = text
        .chars()
        .filter(|c| !matches!(c, ':' | ' ' | '-'))
        .collect::<String>()
        .to_ascii_lowercase();
    if hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        Ok(hex)
    } else {
        Err("A fingerprint is 64 hex digits: `herder status` on the machine shows it.".to_owned())
    }
}

impl Pasted {
    /// The machines to sign in to with a passkey or a code, hubs first so the machines behind
    /// them are reached through them; `fingerprint` is the one typed for an address.
    pub fn sign_in_targets(&self, fingerprint: &str) -> Result<Vec<FleetMachine>, String> {
        match self {
            Pasted::Address(address) => Ok(vec![FleetMachine::at(
                vec![address.clone()],
                self::fingerprint(fingerprint)?,
            )]),
            Pasted::Fleet(link) => {
                let (hubs, rest): (Vec<_>, Vec<_>) = link
                    .machines
                    .iter()
                    .cloned()
                    .partition(|machine| machine.pass.is_some());
                Ok(hubs.into_iter().chain(rest).collect())
            }
            Pasted::Login(login) => Ok(vec![FleetMachine::at(
                login.hosts.clone(),
                login.fingerprint.clone(),
            )]),
            Pasted::Own(own) => Ok(vec![FleetMachine::at(
                own.hosts.clone(),
                own.fingerprint.clone(),
            )]),
            Pasted::Invite(invite) => Ok(invite
                .machines
                .iter()
                .map(|machine| FleetMachine::at(machine.hosts.clone(), machine.fingerprint.clone()))
                .collect()),
        }
    }

    /// The passkeys a fleet link allows to sign in with: empty for any.
    pub fn passkeys(&self) -> Vec<String> {
        match self {
            Pasted::Fleet(link) => link.person.passkeys.clone(),
            _ => Vec::new(),
        }
    }

    /// When a fleet link's way in to its hub stops working; `None` when it carries no expiry.
    pub fn expires(&self) -> Option<Timestamp> {
        match self {
            Pasted::Fleet(link) => expires(link),
            _ => None,
        }
    }

    /// Why a browser can't sign in with what was pasted, when none of its machines has an
    /// address a browser can reach and none is among `held`, the fingerprints of the machines
    /// it is signed in to already (see [`reachable`]): signing in would only fail as if they
    /// were off, so the form says this and offers no sign-in. `None` when one can be reached;
    /// a pasted address is checked as it is read. Claiming, a login code and an invite dial
    /// only the link's own addresses, so for those links a held machine or a `hub://` route
    /// lets through what may still fail, as before.
    pub fn out_of_reach(&self, held: &[String]) -> Option<String> {
        let named = |hosts: &[String], fingerprint: &str, name: &Option<String>| FleetMachine {
            name: name.clone(),
            ..FleetMachine::at(hosts.to_vec(), fingerprint.to_owned())
        };
        let machines = match self {
            Pasted::Address(_) => return None,
            Pasted::Fleet(link) => link.machines.clone(),
            Pasted::Login(login) => vec![named(&login.hosts, &login.fingerprint, &None)],
            Pasted::Own(own) => vec![named(&own.hosts, &own.fingerprint, &own.name)],
            Pasted::Invite(invite) => invite
                .machines
                .iter()
                .map(|machine| named(&machine.hosts, &machine.fingerprint, &machine.name))
                .collect(),
        };
        (!reachable(&machines, held)).then(|| out_of_reach_words(&machines))
    }

    /// What names the machines of a fleet link that a browser reaches only through a hub the
    /// link doesn't name and it isn't signed in to (`held` its machines' fingerprints,
    /// `held_hubs` their host ids): the machine's name, "this machine" with none, or "these
    /// machines". Such a route leads nowhere in this browser, which knows neither the hub's
    /// address nor its fingerprint, so signing in tries herder on this computer as for a link
    /// out of reach (docs/specs/web-local-bridge.md). `None` for any other link, and for one
    /// [`Pasted::out_of_reach`] already words.
    pub fn behind_unknown_hub(&self, held: &[String], held_hubs: &[String]) -> Option<String> {
        let Pasted::Fleet(link) = self else {
            return None;
        };
        let machines = &link.machines;
        let direct = |machine: &FleetMachine| {
            held.iter()
                .any(|held| held.eq_ignore_ascii_case(&machine.fingerprint))
                || machine.hosts.iter().any(|host| browser_opens(host))
        };
        let hubs = |machine: &FleetMachine| -> Vec<String> {
            machine
                .hosts
                .iter()
                .filter_map(|host| host.strip_prefix("hub://"))
                .map(str::to_owned)
                .collect()
        };
        let known = |hub: &String| {
            held_hubs.contains(hub)
                || machines.iter().any(|machine| {
                    machine
                        .host_id
                        .as_ref()
                        .is_some_and(|id| id.as_str() == hub)
                })
        };
        let behind: Vec<&FleetMachine> = machines
            .iter()
            .filter(|machine| !hubs(machine).is_empty())
            .collect();
        let unknown = !behind.is_empty()
            && !machines.iter().any(direct)
            && !machines.iter().flat_map(hubs).any(|hub| known(&hub));
        unknown.then(|| match behind.as_slice() {
            [one] => one
                .name
                .clone()
                .unwrap_or_else(|| "this machine".to_owned()),
            _ => "these machines".to_owned(),
        })
    }

    /// Whether signing in with what was pasted may reach its machines through herder on this
    /// computer when a browser can't reach them itself (docs/specs/web-local-bridge.md): a
    /// fleet link or a terminal's login link, which sign in. Claiming and invites don't try.
    pub fn through_this_computer(&self) -> bool {
        matches!(self, Pasted::Fleet(_) | Pasted::Login(_))
    }

    /// Whether the pasted text names its machines' fingerprints, so none is asked for.
    pub fn needs_fingerprint(&self) -> bool {
        matches!(self, Pasted::Address(_))
    }
}

/// A `herder://invite` link, as the apps make it: who invites, and each machine's one-time
/// invite with where it is and its fingerprint.
///
/// `herder://invite?by=Tomas&role=member&host=…&fp=…&invite=…&name=devbox&host=…`: each
/// machine is its `host`s, then its `fp`, `invite` and optional `name`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InviteLink {
    /// Who invites, when the link says.
    pub by: Option<String>,
    /// Whether the link invites an owner, rather than a member.
    pub owner: bool,
    /// The machines, at least one.
    pub machines: Vec<InviteMachine>,
}

/// One machine of an [`InviteLink`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InviteMachine {
    /// Where it listens.
    pub hosts: Vec<String>,
    /// Its certificate's SHA-256, hex.
    pub fingerprint: String,
    /// Its one-time invite token.
    pub invite: String,
    /// What the inviter calls it.
    pub name: Option<String>,
}

impl FromStr for InviteLink {
    type Err = String;

    fn from_str(link: &str) -> Result<Self, String> {
        let query = link
            .trim()
            .strip_prefix("herder://invite?")
            .ok_or_else(|| "This invite link is incomplete. Ask for it again.".to_owned())?;
        let mut parsed = Self {
            by: None,
            owner: false,
            machines: Vec::new(),
        };
        let mut machine = InviteMachine::default();
        let close = |machine: &mut InviteMachine, machines: &mut Vec<InviteMachine>| {
            let machine = std::mem::take(machine);
            if machine.hosts.is_empty()
                || machine.fingerprint.is_empty()
                || machine.invite.is_empty()
            {
                return Err("This invite link is incomplete. Ask for it again.".to_owned());
            }
            machines.push(machine);
            Ok(())
        };
        for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
            let value = value.into_owned();
            match &*key {
                "host" => {
                    // A host after a fingerprint starts the next machine.
                    if !machine.fingerprint.is_empty() {
                        close(&mut machine, &mut parsed.machines)?;
                    }
                    machine.hosts.push(value);
                }
                "fp" => machine.fingerprint = value,
                "invite" => machine.invite = value,
                "name" => machine.name = Some(value),
                "by" => parsed.by = Some(value),
                "role" => parsed.owner = value == "owner",
                _ => {}
            }
        }
        close(&mut machine, &mut parsed.machines)?;
        Ok(parsed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FP: &str = "aa00000000000000000000000000000000000000000000000000000000000000";
    /// The fingerprint of the Mac behind the hub in [`fleet`].
    const MAC_FP: &str = "bb00000000000000000000000000000000000000000000000000000000000000";

    #[test]
    fn a_wss_address_is_kept_and_an_https_one_becomes_wss() {
        assert_eq!(
            read(" wss://devbox.example.com/herder ").unwrap(),
            Pasted::Address("wss://devbox.example.com/herder".into())
        );
        assert_eq!(
            read("https://devbox.example.com/").unwrap(),
            Pasted::Address("wss://devbox.example.com".into())
        );
        assert_eq!(
            read("ws://127.0.0.1:7448").unwrap(),
            Pasted::Address("ws://127.0.0.1:7448".into())
        );
    }

    #[test]
    fn a_browser_cannot_reach_a_bare_or_plain_address() {
        assert!(read("10.0.0.2:7447").unwrap_err().contains("wss://"));
        assert!(
            read("ws://devbox.example.com")
                .unwrap_err()
                .contains("wss://")
        );
        assert!(read("").is_err());
        assert!(read("herder://pair?x=1").is_err());
    }

    #[test]
    fn what_is_wrong_with_a_paste_says_where_to_get_the_link() {
        // Nothing, or something that is no link at all.
        for text in ["", "  ", "hello there", "Copy link"] {
            let said = read(text).unwrap_err();
            assert!(said.contains(WHERE_TO_GET), "{text:?}: {said}");
        }
        // A fleet link cut short.
        let said = read("herder://fleet?person=Robin").unwrap_err();
        assert!(said.starts_with("This link is incomplete."), "{said}");
        assert!(
            said.contains("A web browser › No herder on that computer?"),
            "{said}"
        );
        // A herder link of a kind a browser doesn't sign in with.
        let said = read("herder://pair?x=1").unwrap_err();
        assert!(said.contains("can't sign in with this kind"), "{said}");
        assert!(said.contains(WHERE_TO_GET), "{said}");
        // A terminal's link cut short points back to the terminal.
        assert!(
            read("herder://own?host=a")
                .unwrap_err()
                .contains("terminal")
        );
        // An invite cut short asks for a new one.
        assert!(
            read("herder://invite?host=a")
                .unwrap_err()
                .contains("Ask for it again")
        );
    }

    #[test]
    fn a_fleet_link_expires_with_its_pass_and_only_then() {
        use herder_protocol::{RelayGrant, SignInPass};

        let machine = |pass: Option<SignInPass>| FleetMachine {
            hosts: vec!["wss://hub.example.com".to_owned()],
            fingerprint: FP.to_owned(),
            name: None,
            host_id: None,
            pass,
        };
        let at = |second| Timestamp::from_second(second).expect("a time");
        let relay = |second| SignInPass {
            wireguard: None,
            relay: Some(RelayGrant {
                url: "https://relay.example.com".to_owned(),
                token: "t".to_owned(),
                expires_at: at(second),
            }),
        };
        let link = |machines| {
            Pasted::Fleet(FleetLink {
                person: herder_client_core::FleetPerson {
                    name: "Robin".to_owned(),
                    passkeys: vec!["cHJvYmU".to_owned()],
                },
                machines,
            })
        };
        assert_eq!(link(vec![machine(None)]).expires(), None);
        // A pass with only a WireGuard peer says nothing of when.
        assert_eq!(
            link(vec![machine(Some(SignInPass::default()))]).expires(),
            None
        );
        assert_eq!(
            link(vec![
                machine(Some(relay(2_000))),
                machine(Some(relay(1_000)))
            ])
            .expires(),
            Some(at(1_000))
        );
        assert_eq!(read("wss://a.example.com").unwrap().expires(), None);
    }

    #[test]
    fn an_address_signs_in_with_the_fingerprint_typed() {
        let pasted = read("wss://devbox.example.com").unwrap();
        assert!(pasted.needs_fingerprint());
        assert!(pasted.sign_in_targets("nope").is_err());
        let upper = FP.to_ascii_uppercase();
        let targets = pasted.sign_in_targets(&upper).unwrap();
        assert_eq!(targets[0].hosts, ["wss://devbox.example.com"]);
        assert_eq!(targets[0].fingerprint, FP);
    }

    #[test]
    fn links_name_their_machines() {
        let own = read(&format!(
            "herder://own?host=wss%3A%2F%2Fa.example.com&fp={FP}&code=ABC-DEF&name=devbox"
        ))
        .unwrap();
        let Pasted::Own(uri) = &own else {
            panic!("not an own link: {own:?}")
        };
        assert_eq!(uri.code, "ABC-DEF");
        assert!(!own.needs_fingerprint());
        assert_eq!(own.sign_in_targets("").unwrap()[0].fingerprint, FP);

        let login = read(&format!(
            "herder://login?host=wss%3A%2F%2Fa&fp={FP}&code=ABC-DEF"
        ))
        .unwrap();
        assert!(matches!(login, Pasted::Login(_)));
    }

    #[test]
    fn an_invite_link_reads_each_machine() {
        let pasted = read(&format!(
            "herder://invite?by=Tomas&role=member&host=wss%3A%2F%2Fa&fp={FP}&invite=t1&name=devbox\
             &host=wss%3A%2F%2Fb&fp={FP}&invite=t2"
        ))
        .unwrap();
        let Pasted::Invite(invite) = &pasted else {
            panic!("not an invite: {pasted:?}")
        };
        assert_eq!(invite.by.as_deref(), Some("Tomas"));
        assert!(!invite.owner);
        assert_eq!(invite.machines.len(), 2);
        assert_eq!(invite.machines[0].name.as_deref(), Some("devbox"));
        assert_eq!(invite.machines[1].invite, "t2");
        assert_eq!(pasted.sign_in_targets("").unwrap().len(), 2);
        assert!(read("herder://invite?host=a&invite=t").is_err());
    }

    /// A fleet link as the apps share one: its hub, `vault`, at `hub_hosts` with a WireGuard
    /// sign-in pass and the relay `relay` if given, then a Mac reached only through it.
    fn fleet(hub_hosts: &[&str], relay: Option<&str>) -> Pasted {
        let mut link = "herder://fleet?person=Robin&passkey=cHJvYmU".to_owned();
        for host in hub_hosts {
            link.push_str(&format!("&host={}", urlencode(host)));
        }
        link.push_str(&format!(
            "&fp={FP}&name=vault&id=hub-1&wgkey=k&wgpeer=p&wgip=10.99.0.2&wghub=10.99.0.1%3A7447\
             &wgend=203.0.113.5%3A51820"
        ));
        if let Some(relay) = relay {
            link.push_str(&format!(
                "&relay={}&token=t&until=1800000000",
                urlencode(relay)
            ));
        }
        link.push_str(&format!(
            "&host=hub%3A%2F%2F&fp={MAC_FP}&name=devbox&id=mac-1"
        ));
        read(&link).unwrap()
    }

    fn urlencode(text: &str) -> String {
        url::form_urlencoded::byte_serialize(text.as_bytes()).collect()
    }

    #[test]
    fn a_fleet_link_with_only_lan_addresses_and_hub_routes_says_the_browser_cant_reach_it() {
        // A hub on the LAN only, with a WireGuard pass a browser can't use, and a Mac behind it.
        let pasted = fleet(&["10.0.0.2:7447", "[fd00::2]:7447"], None);
        let said = pasted
            .out_of_reach(&[])
            .expect("no address a browser can reach");
        assert_eq!(
            said,
            "Your hub, vault, has no address a browser can reach. Give it a wss:// address \
             (remote access), or sign in from the herder app."
        );
        assert!(pasted.through_this_computer());
        // A plain ws:// address away from this computer is no better.
        assert!(
            fleet(&["ws://vault.invalid:7447"], None)
                .out_of_reach(&[])
                .is_some()
        );
    }

    #[test]
    fn a_fleet_link_whose_hub_a_browser_reaches_signs_in_as_before() {
        assert_eq!(
            fleet(&["10.0.0.2:7447", "wss://vault.example.com"], None).out_of_reach(&[]),
            None
        );
        // At loopback, as trunk serve has it, a plain ws:// address works.
        assert_eq!(
            fleet(&["ws://127.0.0.1:7448"], None).out_of_reach(&[]),
            None
        );
        // So does a hub this browser is signed in to already, by whatever address it kept.
        assert_eq!(
            fleet(&["10.0.0.2:7447"], None).out_of_reach(&[FP.to_ascii_uppercase()]),
            None
        );
        // Holding only the Mac behind it is enough too: signing in skips it.
        assert_eq!(
            fleet(&["10.0.0.2:7447"], None).out_of_reach(&[MAC_FP.to_owned()]),
            None
        );
        // A loopback address as http://, which reads as ws://.
        assert_eq!(
            fleet(&["http://localhost:7448"], None).out_of_reach(&[]),
            None
        );
    }

    #[test]
    fn a_hubs_relay_is_no_way_in_for_a_browser() {
        // Its upgrade carries the token as a header, which a browser's WebSocket can't send.
        assert!(
            fleet(&["10.0.0.2:7447"], Some("https://relay.example.com"))
                .out_of_reach(&[])
                .is_some()
        );
        assert!(!reachable(
            &[FleetMachine::at(
                vec!["relay+wss://relay.example.com".to_owned()],
                FP.to_owned()
            )],
            &[]
        ));
    }

    #[test]
    fn a_route_through_a_hub_counts_only_when_the_browser_reaches_that_hub() {
        let machine = |hosts: &[&str], id: Option<&str>| FleetMachine {
            host_id: id.map(herder_protocol::HostId::new),
            ..FleetMachine::at(
                hosts.iter().map(|h| (*h).to_owned()).collect(),
                FP.to_owned(),
            )
        };
        // The hub the route names is in the link and has no wss:// address.
        assert!(!reachable(
            &[
                machine(&["10.0.0.2:7447"], Some("hub-1")),
                machine(&["10.0.0.3:7447", "hub://hub-1"], Some("mac-1")),
            ],
            &[]
        ));
        // It has one.
        assert!(reachable(
            &[
                machine(&["wss://vault.example.com"], Some("hub-1")),
                machine(&["10.0.0.3:7447", "hub://hub-1"], Some("mac-1")),
            ],
            &[]
        ));
        // A machine of the link may have a wss:// address of its own.
        assert!(reachable(
            &[
                machine(&["10.0.0.2:7447"], Some("hub-1")),
                machine(&["wss://mac.example.com", "hub://hub-1"], Some("mac-1")),
            ],
            &[]
        ));
        // A hub the link doesn't name may be one this browser is signed in to already.
        assert!(reachable(
            &[machine(&["10.0.0.3:7447", "hub://hub-9"], None)],
            &[]
        ));
        // WireGuard routes are not a browser's.
        assert!(!reachable(
            &[machine(&["wg://hub/10.99.0.1:7447"], None)],
            &[]
        ));
    }

    /// A machine link as the apps share one when the hub is left out: the Mac at LAN
    /// addresses and through the hub `hub-1`, by its host id, which the link doesn't name.
    fn behind_hub(name: Option<&str>) -> Pasted {
        let name = name.map(|name| format!("&name={name}")).unwrap_or_default();
        read(&format!(
            "herder://fleet?person=Robin&passkey=cHJvYmU&host=192.168.1.112%3A7447\
             &host=192.168.139.3%3A7447&host=hub%3A%2F%2Fhub-1&fp={MAC_FP}{name}&id=mac-1"
        ))
        .unwrap()
    }

    #[test]
    fn a_machine_reached_only_through_a_hub_the_link_doesnt_name_tries_this_computer() {
        let link = behind_hub(Some("studio"));
        // The browser may hold that hub, so the link isn't out of reach as P40.30 has it.
        assert_eq!(link.out_of_reach(&[]), None);
        assert_eq!(link.behind_unknown_hub(&[], &[]).as_deref(), Some("studio"));
        assert_eq!(
            behind_hub(None).behind_unknown_hub(&[], &[]).as_deref(),
            Some("this machine")
        );
        // Signed in to the hub already, the browser reaches the Mac through it.
        assert_eq!(link.behind_unknown_hub(&[], &["hub-1".to_owned()]), None);
        // Signed in to the Mac itself, likewise.
        assert_eq!(link.behind_unknown_hub(&[MAC_FP.to_owned()], &[]), None);
        // A hub the link names is P40.30's case, and a reachable one no case at all.
        let named = fleet(&["10.0.0.2:7447"], None);
        assert!(named.out_of_reach(&[]).is_some());
        assert_eq!(named.behind_unknown_hub(&[], &[]), None);
        let reached = fleet(&["wss://vault.example.com"], None);
        assert_eq!(reached.behind_unknown_hub(&[], &[]), None);
        // Nor does it apply to links that don't sign in through a hub.
        let login = read(&format!(
            "herder://login?host=10.0.0.2%3A7447&fp={FP}&code=ABC-DEF"
        ))
        .unwrap();
        assert_eq!(login.behind_unknown_hub(&[], &[]), None);
    }

    #[test]
    fn terminal_and_invite_links_a_browser_cant_reach_say_so() {
        let own = read(&format!(
            "herder://own?host=10.0.0.2%3A7447&fp={FP}&code=ABC-DEF&name=devbox"
        ))
        .unwrap();
        // Claiming doesn't try herder on this computer, so it says to sign in from the app.
        assert_eq!(
            own.out_of_reach(&[]).unwrap(),
            "devbox has no address a browser can reach. Give it a wss:// address (remote \
             access), or sign in from the herder app."
        );
        assert!(!own.through_this_computer());
        let login = read(&format!(
            "herder://login?host=10.0.0.2%3A7447&fp={FP}&code=ABC-DEF"
        ))
        .unwrap();
        assert!(
            login
                .out_of_reach(&[])
                .unwrap()
                .starts_with("This machine has no address")
        );
        assert!(login.through_this_computer());
        let invite = read(&format!(
            "herder://invite?host=10.0.0.2%3A7447&fp={FP}&invite=t1\
             &host=10.0.0.3%3A7447&fp={FP}&invite=t2"
        ))
        .unwrap();
        assert!(
            invite
                .out_of_reach(&[])
                .unwrap()
                .starts_with("None of these machines")
        );
        assert!(!invite.through_this_computer());
        // One wss:// machine is enough, and a pasted address is checked as it is read.
        let invite = read(&format!(
            "herder://invite?host=10.0.0.2%3A7447&fp={FP}&invite=t1\
             &host=wss%3A%2F%2Fb.example.com&fp={FP}&invite=t2"
        ))
        .unwrap();
        assert_eq!(invite.out_of_reach(&[]), None);
        assert_eq!(read("wss://a.example.com").unwrap().out_of_reach(&[]), None);
    }

    #[test]
    fn a_sign_in_link_carries_its_fleet_link_in_the_fragment() {
        let fleet = "herder://fleet?person=Robin&passkey=cHJvYmU&host=wss%3A%2F%2Fvault.example.com\
                     &fp=ab&name=vault · Hub";
        let link = sign_in_link(fleet);
        assert!(
            link.starts_with("https://app.herder.sh/#join=herder%3A%2F%2Ffleet%3F"),
            "{link}"
        );
        let hash = link
            .split_once('#')
            .map(|(_, hash)| format!("#{hash}"))
            .unwrap();
        assert_eq!(join_link(&hash).as_deref(), Some(fleet));
        // As encodeURIComponent would, too.
        assert_eq!(
            join_link("#join=herder%3A%2F%2Ffleet%3Fperson%3DRobin").as_deref(),
            Some("herder://fleet?person=Robin")
        );
        // Any other fragment, or another kind of link, is none.
        for hash in [
            "",
            "#",
            "#hub",
            "#join=",
            "#join=herder%3A%2F%2Fown%3Fhost%3Da",
        ] {
            assert_eq!(join_link(hash), None, "{hash}");
        }
    }
}
