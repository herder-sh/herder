//! How the fleet is reached from outside home, route by route, as the Mac's Remote access
//! page reads it: the machines' addresses and connections, the hub's public address and
//! whether it was seen working, this device's own network interfaces, and the options herder
//! sets up itself (an imported WireGuard config, herder's WireGuard on the hub, Cloudflare).
//! Each route is one the owner set up, or did not, which is a choice, never a problem.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use herder_client_core::{
    ConnectionState, Machine, RouteChoice, RouteKind, WireGuardKind, WireGuardTunnel, route_kind,
};
use herder_protocol::{
    CloudflareSettings, HostId, RemoteAccess, RemoteAccessSettings, RouteState, RouteStatus,
    SecretRef, Timestamp, WireGuardSettings,
};

use crate::hub::is_hub;

/// How a route stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    /// It answered from outside: now, or before.
    Working,
    /// It is set up, and has not been seen working from outside yet.
    Unseen,
    NotSetUp,
    /// Set up, and unused by design: an imported WireGuard config no connection needs now.
    Idle,
    /// It is set up so it cannot work: a public name that resolves only to the LAN, or to
    /// nothing.
    WontWork,
}

impl State {
    pub fn label(self) -> &'static str {
        match self {
            Self::Working => "Working",
            Self::Unseen => "Set up, not seen working from outside yet",
            Self::NotSetUp => "Not set up",
            Self::Idle => "Set up, idle until needed",
            Self::WontWork => "Won’t work as set up",
        }
    }

    /// The state's CSS class, for its mark and tile.
    pub fn class(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::Unseen => "unseen",
            Self::NotSetUp => "not-set-up",
            Self::Idle => "idle",
            Self::WontWork => "wont-work",
        }
    }

    /// The best of `states`: working, then set up, then idle, then won't work, then not
    /// set up.
    pub fn best(states: &[Self]) -> Self {
        [Self::Working, Self::Unseen, Self::Idle, Self::WontWork]
            .into_iter()
            .find(|state| states.contains(state))
            .unwrap_or(Self::NotSetUp)
    }
}

/// "A", "A and B", "A, B and C".
pub fn joined(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Where an address can be reached from, by what it names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Scope {
    /// Loopback, a private range, or a name only a local network resolves.
    Network,
    /// A VPN's range or name: Tailscale's 100.64.0.0/10, fd7a:115c:a1e0::/48 and `*.ts.net`.
    Vpn,
    /// A public name or address.
    Anywhere,
}

/// The ends of names only a local network resolves.
const LOCAL_SUFFIXES: [&str; 5] = [".local", ".lan", ".home", ".internal", ".home.arpa"];

/// The host of `address` without its scheme, port and path, lowercased: `host:port`,
/// `[v6]:port`, or a `wss://host[:port][/path]` URL.
pub fn host_of(address: &str) -> String {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let rest = rest.split('/').next().unwrap_or(rest);
    let host = if let Some(v6) = rest.strip_prefix('[') {
        v6.split(']').next().unwrap_or(v6)
    } else {
        rest.split(':').next().unwrap_or(rest)
    };
    host.to_lowercase()
}

impl Scope {
    pub fn of(address: &str) -> Self {
        let host = host_of(address);
        let octets: Vec<Option<u8>> = host.split('.').map(|part| part.parse().ok()).collect();
        if octets.len() == 4 && octets.iter().all(Option::is_some) {
            let (first, second) = (octets[0].unwrap_or(0), octets[1].unwrap_or(0));
            return match (first, second) {
                (10 | 127, _) | (192, 168) | (169, 254) | (172, 16..=31) => Self::Network,
                (100, 64..=127) => Self::Vpn,
                _ => Self::Anywhere,
            };
        }
        if host.contains(':') {
            // An IPv6 address: Tailscale's range, then loopback, unique local and link local.
            return if host.starts_with("fd7a:115c:a1e0:") {
                Self::Vpn
            } else if host == "::1"
                || host.starts_with("fc")
                || host.starts_with("fd")
                || host.starts_with("fe80:")
            {
                Self::Network
            } else {
                Self::Anywhere
            };
        }
        if host.ends_with(".ts.net") {
            Self::Vpn
        } else if !host.contains('.') || LOCAL_SUFFIXES.iter().any(|end| host.ends_with(end)) {
            Self::Network
        } else {
            Self::Anywhere
        }
    }
}

/// Whether `address` is a tunnel's URL, whose upgrade can carry headers.
pub fn takes_headers(address: &str) -> bool {
    address.starts_with("wss://") || address.starts_with("ws://")
}

/// "Sends cf-access-client-id, cf-access-client-secret", or nothing.
pub fn headers_summary(names: &[String]) -> Option<String> {
    let mut names = names.to_vec();
    names.sort();
    (!names.is_empty()).then(|| format!("Sends {}", names.join(", ")))
}

/// `text` as headers: each nonblank line `Name: value`; else what is wrong with a line.
pub fn parse_headers(text: &str) -> Result<HashMap<String, String>, String> {
    let mut headers = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err(format!("“{line}” is not Name: value"));
        };
        let name = name.trim();
        if name.is_empty() {
            return Err(format!("“{line}” names no header"));
        }
        headers.insert(name.to_owned(), value.trim().to_owned());
    }
    Ok(headers)
}

/// What the connection in use to a machine goes over, as the Mac's `MachineRoute` names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    Local,
    Tailscale,
    Tunnel,
    Internet,
    Hub(String),
    OwnVpn,
    HubWireGuard,
    Relay,
}

impl Route {
    pub fn of(address: &str, machines: &[Machine]) -> Self {
        match route_kind(address.to_owned()) {
            RouteKind::OwnVpn { .. } => return Self::OwnVpn,
            RouteKind::HubWireGuard => return Self::HubWireGuard,
            RouteKind::CloudflareRelay => return Self::Relay,
            RouteKind::Hub { hub } => {
                return Self::Hub(
                    machines
                        .iter()
                        .find(|m| m.host_id == hub)
                        .map_or(hub.to_string(), |m| m.name.clone()),
                );
            }
            _ => {}
        }
        if address.starts_with("wss://") {
            return Self::Tunnel;
        }
        match Scope::of(address) {
            Scope::Network => Self::Local,
            Scope::Vpn => Self::Tailscale,
            Scope::Anywhere => Self::Internet,
        }
    }

    /// The route of `machine`'s connection; `None` while it is not connected.
    pub fn of_machine(machine: &Machine, machines: &[Machine]) -> Option<Self> {
        match (&machine.connection, &machine.address) {
            (ConnectionState::Connected, Some(address)) => Some(Self::of(address, machines)),
            _ => None,
        }
    }

    /// "Tailscale", "Through herder-hub".
    pub fn name(&self) -> String {
        match self {
            Self::Local => "Local network".to_owned(),
            Self::Tailscale => "Tailscale".to_owned(),
            Self::Tunnel => "Tunnel".to_owned(),
            Self::Internet => "Internet".to_owned(),
            Self::Hub(hub) => format!("Through {hub}"),
            Self::OwnVpn => "Your VPN".to_owned(),
            Self::HubWireGuard => "Hub WireGuard".to_owned(),
            Self::Relay => "Cloudflare relay".to_owned(),
        }
    }
}

/// What is known of whether a hub's public address reaches it from outside its network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PublicCheck {
    /// Not seen to work from outside yet.
    Unchecked,
    /// This device is connected to the hub through it now.
    Connected,
    /// Its name resolves only to these local-network addresses.
    LocalOnly(Vec<String>),
    /// Its name resolves to nothing.
    Unresolved,
}

/// Whether `host` is a name, not an IP address.
pub fn needs_lookup(host: &str) -> bool {
    if host.contains(':') {
        return false;
    }
    let parts: Vec<&str> = host.split('.').collect();
    !(parts.len() == 4 && parts.iter().all(|part| part.parse::<u8>().is_ok()))
}

impl PublicCheck {
    fn new(address: &str, hub: &Machine, resolved: &HashMap<String, Vec<String>>) -> Self {
        if hub.connection == ConnectionState::Connected && hub.address.as_deref() == Some(address) {
            return Self::Connected;
        }
        let host = host_of(address);
        let Some(found) = resolved.get(&host).filter(|_| needs_lookup(&host)) else {
            return Self::Unchecked;
        };
        if found.is_empty() {
            Self::Unresolved
        } else if found.iter().all(|ip| {
            let with_port = if ip.contains(':') {
                format!("[{ip}]:0")
            } else {
                format!("{ip}:0")
            };
            Scope::of(&with_port) == Scope::Network
        }) {
            Self::LocalOnly(found.clone())
        } else {
            Self::Unchecked
        }
    }
}

/// IPv4 addresses as numbers, in host byte order.
pub mod ipv4 {
    pub fn parse(text: &str) -> Option<u32> {
        let parts: Vec<&str> = text.split('.').collect();
        if parts.len() != 4 {
            return None;
        }
        parts.iter().try_fold(0u32, |value, part| {
            Some(value << 8 | u32::from(part.parse::<u8>().ok()?))
        })
    }

    pub fn format(ip: u32) -> String {
        format!(
            "{}.{}.{}.{}",
            ip >> 24,
            ip >> 16 & 0xFF,
            ip >> 8 & 0xFF,
            ip & 0xFF
        )
    }

    /// The /24 `ip` is in: "172.20.40.0/24".
    pub fn subnet(ip: u32) -> String {
        format!("{}/24", format(ip & 0xFFFF_FF00))
    }

    /// Whether `ip` is in a range a home network uses: 10/8, 172.16/12, 192.168/16.
    pub fn is_home(ip: u32) -> bool {
        ip >> 24 == 10 || ip >> 20 == 0xAC1 || ip >> 16 == 0xC0A8
    }

    /// Whether `ip` is in Tailscale's 100.64.0.0/10.
    pub fn is_tailscale(ip: u32) -> bool {
        ip >> 22 == 401
    }
}

/// An IPv4 network interface of this device that is up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interface {
    /// "wlan0", "wg0".
    pub name: String,
    pub address: u32,
    pub netmask: u32,
}

impl Interface {
    /// Whether it is a tunnel's, a VPN's, rather than a network this device is on.
    pub fn is_tunnel(&self) -> bool {
        ["utun", "ipsec", "ppp", "tun", "tap", "wg", "tailscale"]
            .iter()
            .any(|prefix| self.name.starts_with(prefix))
    }

    /// Whether `ip` is on its network.
    pub fn contains(&self, ip: u32) -> bool {
        self.address & self.netmask == ip & self.netmask
    }

    /// This device's IPv4 interfaces that are up, loopback aside.
    pub fn current() -> Vec<Self> {
        let Ok(addresses) = nix::ifaddrs::getifaddrs() else {
            return Vec::new();
        };
        addresses
            .filter(|entry| {
                entry.flags.contains(nix::net::if_::InterfaceFlags::IFF_UP)
                    && !entry
                        .flags
                        .contains(nix::net::if_::InterfaceFlags::IFF_LOOPBACK)
            })
            .filter_map(|entry| {
                let address = entry.address?.as_sockaddr_in()?.ip();
                let netmask = entry.netmask?.as_sockaddr_in()?.ip();
                Some(Self {
                    name: entry.interface_name,
                    address: u32::from(address),
                    netmask: u32::from(netmask),
                })
            })
            .collect()
    }
}

/// When each route last worked from outside, on this device, so at home the page still says
/// the router's VPN worked yesterday: seconds since 1970 by route, "hub:<address>",
/// "tailscale:<host id>", "vpn:<subnet>", "wg:<imported config id>". Kept in a file of the
/// app's when it has one.
#[derive(Clone, Debug, Default)]
pub struct Sightings {
    pub seen: BTreeMap<String, i64>,
    path: Option<PathBuf>,
}

impl Sightings {
    /// The sightings kept at `path`.
    pub fn at(path: PathBuf) -> Self {
        let seen = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            seen,
            path: Some(path),
        }
    }

    /// Each of `keys` seen at `now`; whether any changed.
    pub fn record(&mut self, keys: &[String], now: Timestamp) -> bool {
        let mut changed = false;
        for key in keys {
            // A minute apart at most, so the file is not written on every redraw.
            let last = self.seen.get(key).copied().unwrap_or(0);
            if now.as_second() - last >= 60 {
                self.seen.insert(key.clone(), now.as_second());
                changed = true;
            }
        }
        if changed
            && let Some(path) = &self.path
            && let Ok(json) = serde_json::to_vec(&self.seen)
        {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(path, json);
        }
        changed
    }

    fn get(&self, key: &str) -> Option<Timestamp> {
        self.seen
            .get(key)
            .and_then(|seconds| Timestamp::from_second(*seconds).ok())
    }
}

/// How a route the hub runs in Cloudflare stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub url: String,
    pub state: State,
    pub error: Option<String>,
}

impl Status {
    fn of(status: &RouteStatus) -> Self {
        Self {
            url: status.url.clone(),
            state: match status.state {
                RouteState::Up => State::Working,
                RouteState::SettingUp => State::Unseen,
                RouteState::Failed => State::WontWork,
            },
            error: status.error.clone(),
        }
    }

    pub fn host(&self) -> String {
        host_of(&self.url)
    }
}

/// A WireGuard config herder carries its own connections through, imported or the hub's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tunnel {
    pub id: String,
    pub name: String,
    pub endpoint: String,
    pub allowed_ips: Vec<String>,
    pub up: bool,
    /// The hub it enrolls with; `None` for an imported config.
    pub hub: Option<HostId>,
}

impl Tunnel {
    pub fn of(tunnel: &WireGuardTunnel) -> Self {
        Self {
            id: tunnel.id.clone(),
            name: tunnel.name.clone(),
            endpoint: tunnel.endpoint.clone(),
            allowed_ips: tunnel.allowed_ips.clone(),
            up: tunnel.up,
            hub: match &tunnel.kind {
                WireGuardKind::Hub { host_id } => Some(host_id.clone()),
                WireGuardKind::Imported => None,
            },
        }
    }

    /// What it routes: "all addresses" for a full-tunnel export, else its AllowedIPs.
    pub fn reaches(&self) -> String {
        if self
            .allowed_ips
            .iter()
            .any(|ip| ip == "0.0.0.0/0" || ip == "::/0")
        {
            "all addresses".to_owned()
        } else {
            self.allowed_ips.join(", ")
        }
    }
}

/// The hub's WireGuard port unless set otherwise.
pub const DEFAULT_PORT: u16 = herder_protocol::DEFAULT_WIREGUARD_PORT;

/// The hub secret the Cloudflare API token is kept in, where `herder hub tunnel` puts it
/// too, so either finds the other's.
pub const TOKEN_SET: &str = "cloudflare";
pub const TOKEN_NAME: &str = "CLOUDFLARE_API_TOKEN";

/// The remote access options herder sets up itself, beside the routes the owner runs: the
/// WireGuard configs on this device, and what the hub offers and is set to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub hub: Option<HostId>,
    /// Whether this device owns the hub, so it may change what the hub sets up.
    pub owner: bool,
    /// Whether the hub answered `get_remote_access`.
    pub answered: bool,
    /// Why the hub could not say.
    pub problem: Option<String>,
    /// herder's WireGuard on the hub: its endpoint while it is on.
    pub hub_wireguard: Option<String>,
    pub enrolled: bool,
    pub wireguard_port: Option<u16>,
    pub wireguard_endpoint: String,
    pub cloudflare_account: String,
    pub cloudflare_token: Option<SecretRef>,
    pub relay_on: bool,
    pub tunnel_hostname: String,
    pub relay: Option<Status>,
    pub tunnel: Option<Status>,
    pub tunnels: Vec<Tunnel>,
}

impl Options {
    /// The hub's answer folded in.
    pub fn read(&mut self, offer: &RemoteAccess) {
        self.answered = true;
        self.problem = None;
        self.hub_wireguard = offer.wireguard.as_ref().map(|w| w.endpoint.clone());
        self.enrolled = offer.wireguard.as_ref().is_some_and(|w| w.enrolled);
        self.relay = offer.relay.as_ref().map(Status::of);
        self.tunnel = offer.tunnel.as_ref().map(Status::of);
        let settings = offer.settings.as_ref();
        let wireguard = settings.and_then(|s| s.wireguard.as_ref());
        self.wireguard_port = wireguard.map(|w| w.port);
        self.wireguard_endpoint = wireguard.map(|w| w.endpoint.clone()).unwrap_or_default();
        let cloudflare = settings.and_then(|s| s.cloudflare.as_ref());
        self.cloudflare_account = cloudflare.map(|c| c.account_id.clone()).unwrap_or_default();
        self.cloudflare_token = cloudflare.map(|c| c.api_token.clone());
        self.relay_on = cloudflare.is_some_and(|c| c.relay);
        self.tunnel_hostname = cloudflare
            .and_then(|c| c.tunnel_hostname.clone())
            .unwrap_or_default();
    }

    /// The configs imported on this device, not the hub's.
    pub fn imported(&self) -> Vec<&Tunnel> {
        self.tunnels.iter().filter(|t| t.hub.is_none()).collect()
    }

    pub fn own_vpn_state(&self) -> State {
        let imported = self.imported();
        if imported.iter().any(|t| t.up) {
            State::Working
        } else if imported.is_empty() {
            State::NotSetUp
        } else {
            State::Idle
        }
    }

    pub fn hub_wireguard_state(&self) -> State {
        if self.hub_wireguard.is_none() {
            return State::NotSetUp;
        }
        if self
            .tunnels
            .iter()
            .any(|t| t.hub.is_some() && t.hub == self.hub && t.up)
        {
            return State::Working;
        }
        if self.enrolled {
            State::Unseen
        } else {
            State::NotSetUp
        }
    }

    pub fn relay_state(&self) -> State {
        self.relay.as_ref().map_or(State::NotSetUp, |s| s.state)
    }

    pub fn tunnel_state(&self) -> State {
        self.tunnel.as_ref().map_or(State::NotSetUp, |s| s.state)
    }

    /// Cloudflare as one card: the worse of the tunnel and the relay when one failed, else
    /// the better.
    pub fn cloudflare_state(&self) -> State {
        let states = [self.tunnel_state(), self.relay_state()];
        if states.contains(&State::WontWork) {
            State::WontWork
        } else if states.contains(&State::Working) {
            State::Working
        } else if states.contains(&State::Unseen) {
            State::Unseen
        } else {
            State::NotSetUp
        }
    }

    pub fn cloudflare_line(&self) -> String {
        if let Some(problem) = &self.problem {
            return problem.clone();
        }
        let lines: Vec<String> = [
            self.tunnel.as_ref().map(|_| self.tunnel_line()),
            self.relay.as_ref().map(|_| self.relay_line()),
        ]
        .into_iter()
        .flatten()
        .collect();
        if !lines.is_empty() {
            return lines.join("\n");
        }
        if self.owner {
            "Not set up. With a Cloudflare API token, the hub runs a tunnel on a hostname of \
             yours, or a relay on workers.dev for no public IP and no domain."
                .to_owned()
        } else {
            "Not set up. An owner of the hub sets it up.".to_owned()
        }
    }

    pub fn own_vpn_line(&self) -> String {
        let imported = self.imported();
        if imported.is_empty() {
            return "Not set up. Import your WireGuard server’s config (a UniFi gateway’s, say), \
                    and herder reaches home through it, beside any other VPN."
                .to_owned();
        }
        let count = if imported.len() == 1 {
            "1 config".to_owned()
        } else {
            format!("{} configs", imported.len())
        };
        format!(
            "{count} · {}",
            if imported.iter().any(|t| t.up) {
                "up now"
            } else {
                "idle until herder needs one"
            }
        )
    }

    pub fn hub_wireguard_line(&self) -> String {
        if let Some(problem) = &self.problem {
            return problem.clone();
        }
        match &self.hub_wireguard {
            None if self.owner => "Off. One UDP port forwarded to the hub, and every device of \
                                   yours reaches every machine through it."
                .to_owned(),
            None => "Off. An owner of the hub turns it on.".to_owned(),
            Some(endpoint) if self.enrolled => {
                format!("On, at {endpoint} · this device uses it away from home")
            }
            Some(endpoint) => format!("On, at {endpoint} · not used on this device"),
        }
    }

    pub fn tunnel_line(&self) -> String {
        if let Some(problem) = &self.problem {
            return problem.clone();
        }
        match &self.tunnel {
            None if self.owner => {
                "Not set up. The hub creates and runs a Cloudflare Tunnel on a hostname of yours."
                    .to_owned()
            }
            None => "Not set up. An owner of the hub sets it up.".to_owned(),
            Some(status) => line(status, "Up at"),
        }
    }

    pub fn relay_line(&self) -> String {
        if let Some(problem) = &self.problem {
            return problem.clone();
        }
        match &self.relay {
            None if self.owner => "Not set up. For no public IP and no domain: the hub deploys \
                                   a relay to your Cloudflare account."
                .to_owned(),
            None => "Not set up. An owner of the hub sets it up.".to_owned(),
            Some(status) => line(status, "Relaying at"),
        }
    }

    /// The settings with herder's WireGuard as given, keeping the rest; `None` turns it off.
    pub fn with_wireguard(&self, wireguard: Option<WireGuardSettings>) -> RemoteAccessSettings {
        RemoteAccessSettings {
            wireguard,
            cloudflare: self.cloudflare(),
        }
    }

    /// The settings with Cloudflare as given, keeping the WireGuard ones; `None` removes it.
    pub fn with_cloudflare(&self, cloudflare: Option<CloudflareSettings>) -> RemoteAccessSettings {
        RemoteAccessSettings {
            wireguard: self.wireguard_port.map(|port| WireGuardSettings {
                port,
                endpoint: self.wireguard_endpoint.clone(),
            }),
            cloudflare,
        }
    }

    /// The Cloudflare settings as they stand; `None` with none.
    pub fn cloudflare(&self) -> Option<CloudflareSettings> {
        let token = self.cloudflare_token.clone()?;
        if self.cloudflare_account.is_empty() {
            return None;
        }
        Some(CloudflareSettings {
            account_id: self.cloudflare_account.clone(),
            api_token: token,
            relay: self.relay_on,
            tunnel_hostname: (!self.tunnel_hostname.is_empty())
                .then(|| self.tunnel_hostname.clone()),
        })
    }
}

fn line(status: &Status, up: &str) -> String {
    let host = status.host();
    match status.state {
        State::Working => format!("{up} {host}"),
        State::WontWork => format!(
            "Failed: {}",
            status.error.as_deref().unwrap_or("Cloudflare refused it")
        ),
        _ => format!("Setting up {host}…"),
    }
}

/// Why the hub could not say what it offers, in a line.
pub fn explain(error: &str) -> String {
    if error.contains("unsupported") || error.contains("unknown variant") {
        "The hub’s herder is too old for this. Update it from Hub › Updates.".to_owned()
    } else {
        error.to_owned()
    }
}

/// Through the hub, at its public address.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HubReach {
    pub name: Option<String>,
    pub host_id: Option<HostId>,
    /// Its furthest-reaching public address; `None` with none.
    pub address: Option<String>,
    /// The headers this device sends a proxy in front of that address.
    pub front_door: Vec<String>,
    /// "Sign In…" or "Sign In Again…" while a login proxy in front of that address wants a
    /// browser sign-in.
    pub sign_in: Option<String>,
    pub signed_in: bool,
    pub check: Option<PublicCheck>,
    pub last_seen: Option<Timestamp>,
    pub relays: Vec<String>,
    pub state: Option<State>,
}

impl HubReach {
    pub fn host(&self) -> Option<String> {
        self.address.as_deref().map(host_of)
    }

    /// The host to look up, when it is a name.
    pub fn lookup(&self) -> Option<String> {
        self.host().filter(|host| needs_lookup(host))
    }

    pub fn state(&self) -> State {
        self.state.unwrap_or(State::NotSetUp)
    }
}

/// A machine with a Tailscale address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TailscaleMachine {
    pub name: String,
    pub answering: bool,
    pub last_seen: Option<Timestamp>,
}

/// A machine with an address through an imported WireGuard config.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TunnelUse {
    pub host_id: HostId,
    pub name: String,
    pub address: String,
    /// Whether its connection runs through the config now.
    pub carried: bool,
    /// The route it is connected over instead; `None` while not connected.
    pub instead: Option<String>,
}

/// What `RemoteSightings` keys a router's VPN subnet by, and an imported config by.
const VPN_KEY: &str = "vpn:";
const TUNNEL_KEY: &str = "wg:";

/// How this fleet is reached from outside home.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reach {
    pub hub: HubReach,
    pub tailscale: Vec<TailscaleMachine>,
    pub tailscale_state: State,
    /// The home subnets that answered through a router's VPN, when it last worked (`None`
    /// while it works now), and its state.
    pub router_subnets: Vec<String>,
    pub router_last_seen: Option<Timestamp>,
    pub router_state: State,
    pub home_subnets: Vec<String>,
    /// What this device saw working from outside just now, to remember.
    pub sightings: Vec<String>,
    pub tunnels_seen: HashMap<String, Timestamp>,
    pub tunnel_uses: HashMap<String, Vec<TunnelUse>>,
    pub options: Options,
    pub now: Timestamp,
}

/// The hub with a public address, else the first; `None` with none.
pub fn hub_among(machines: &[Machine]) -> Option<&Machine> {
    let hubs: Vec<&Machine> = machines.iter().filter(|m| is_hub(m)).collect();
    hubs.iter()
        .find(|hub| {
            hub.addresses
                .iter()
                .any(|a| Scope::of(a) == Scope::Anywhere)
        })
        .or(hubs.first())
        .copied()
}

impl Reach {
    /// The fleet's reach through `hub_id`, or through [`hub_among`] with none given.
    pub fn new(
        machines: &[Machine],
        hub_id: Option<&HostId>,
        resolved: &HashMap<String, Vec<String>>,
        interfaces: &[Interface],
        seen: &Sightings,
        options: Options,
        now: Timestamp,
    ) -> Self {
        let mut sightings = Vec::new();
        let chosen = match hub_id {
            Some(id) => machines.iter().find(|m| &m.host_id == id && is_hub(m)),
            None => hub_among(machines),
        };
        let hub = match chosen {
            Some(pick) => {
                let address = pick
                    .addresses
                    .iter()
                    .find(|a| Scope::of(a) == Scope::Anywhere)
                    .cloned();
                let check = address.as_deref().map_or(PublicCheck::Unchecked, |a| {
                    PublicCheck::new(a, pick, resolved)
                });
                let key = address.as_ref().map(|a| format!("hub:{a}"));
                let last_seen = key.as_deref().and_then(|key| seen.get(key));
                if check == PublicCheck::Connected
                    && let Some(key) = &key
                {
                    sightings.push(key.clone());
                }
                let state = match (&address, &check) {
                    (None, _) => State::NotSetUp,
                    (_, PublicCheck::LocalOnly(_) | PublicCheck::Unresolved) => State::WontWork,
                    (_, PublicCheck::Connected) => State::Working,
                    _ if last_seen.is_none() => State::Unseen,
                    _ => State::Working,
                };
                let door = address
                    .as_ref()
                    .and_then(|a| pick.front_doors.iter().find(|d| &d.address == a));
                let sign_in = door.and_then(|door| {
                    door.sign_in.then(|| {
                        if door.expires_at.is_none() {
                            "Sign In…".to_owned()
                        } else {
                            "Sign In Again…".to_owned()
                        }
                    })
                });
                let mut front_door = address
                    .as_ref()
                    .and_then(|a| pick.address_headers.get(a))
                    .cloned()
                    .unwrap_or_default();
                front_door.sort();
                let mut relays: Vec<String> = pick
                    .hosts
                    .iter()
                    .filter(|h| h.relay)
                    .map(|h| h.host_name.clone())
                    .collect();
                relays.sort_by_key(|name| name.to_lowercase());
                HubReach {
                    name: Some(pick.name.clone()),
                    host_id: Some(pick.host_id.clone()),
                    address,
                    front_door,
                    signed_in: door.is_some() && sign_in.is_none(),
                    sign_in,
                    check: Some(check),
                    last_seen,
                    relays,
                    state: Some(state),
                }
            }
            None => HubReach::default(),
        };

        // Tailscale: every machine with an address in its ranges, and whether it answers there.
        let mut tailscale = Vec::new();
        for machine in machines {
            let answering = Route::of_machine(machine, machines) == Some(Route::Tailscale);
            if !answering && !machine.addresses.iter().any(|a| Scope::of(a) == Scope::Vpn) {
                continue;
            }
            let key = format!("tailscale:{}", machine.host_id);
            if answering {
                sightings.push(key.clone());
            }
            tailscale.push(TailscaleMachine {
                name: machine.name.clone(),
                answering,
                last_seen: seen.get(&key),
            });
        }
        tailscale.sort_by_key(|m| m.name.to_lowercase());
        let tailscale_state = if tailscale.is_empty() {
            State::NotSetUp
        } else if tailscale
            .iter()
            .any(|m| m.answering || m.last_seen.is_some())
        {
            State::Working
        } else {
            State::Unseen
        };

        // A router's VPN: a machine connected at a home address on none of this device's own
        // networks, while this device has a tunnel up that is not Tailscale's.
        let networks: Vec<&Interface> = interfaces.iter().filter(|i| !i.is_tunnel()).collect();
        let tunnelled = interfaces
            .iter()
            .any(|i| i.is_tunnel() && !ipv4::is_tailscale(i.address));
        let mut through_router: Vec<String> = Vec::new();
        if tunnelled {
            for machine in machines {
                if machine.connection != ConnectionState::Connected {
                    continue;
                }
                let Some(ip) = machine
                    .address
                    .as_deref()
                    .and_then(|a| ipv4::parse(&host_of(a)))
                else {
                    continue;
                };
                if ipv4::is_home(ip) && !networks.iter().any(|n| n.contains(ip)) {
                    let subnet = ipv4::subnet(ip);
                    if !through_router.contains(&subnet) {
                        through_router.push(subnet);
                    }
                }
            }
        }
        through_router.sort();
        let remembered: Vec<(&String, &i64)> = seen
            .seen
            .iter()
            .filter(|(key, _)| key.starts_with(VPN_KEY))
            .collect();
        let (router_subnets, router_last_seen, router_state) = if !through_router.is_empty() {
            sightings.extend(through_router.iter().map(|s| format!("{VPN_KEY}{s}")));
            (through_router, None, State::Working)
        } else if let Some(last) = remembered.iter().map(|(_, at)| **at).max() {
            (
                remembered
                    .iter()
                    .map(|(key, _)| key[VPN_KEY.len()..].to_owned())
                    .collect(),
                Timestamp::from_second(last).ok(),
                State::Working,
            )
        } else {
            (Vec::new(), None, State::NotSetUp)
        };

        let subnets = |addresses: Vec<&String>| {
            let mut found: Vec<String> = addresses
                .into_iter()
                .filter_map(|a| ipv4::parse(&host_of(a)))
                .filter(|ip| ipv4::is_home(*ip))
                .map(ipv4::subnet)
                .collect();
            found.sort();
            found.dedup();
            found
        };
        let in_use = subnets(
            machines
                .iter()
                .filter(|m| m.connection == ConnectionState::Connected)
                .filter_map(|m| m.address.as_ref())
                .collect(),
        );
        let home_subnets = if in_use.is_empty() {
            subnets(machines.iter().flat_map(|m| &m.addresses).collect())
        } else {
            in_use
        };

        // Each imported WireGuard config up now, and when each last was.
        sightings.extend(
            options
                .imported()
                .iter()
                .filter(|t| t.up)
                .map(|t| format!("{TUNNEL_KEY}{}", t.id)),
        );
        let tunnels_seen = seen
            .seen
            .keys()
            .filter_map(|key| key.strip_prefix(TUNNEL_KEY))
            .filter_map(|id| Some((id.to_owned(), seen.get(&format!("{TUNNEL_KEY}{id}"))?)))
            .collect();
        let mut tunnel_uses = HashMap::new();
        for tunnel in options.imported() {
            let prefix = format!("wg://{}/", tunnel.id);
            let uses = machines
                .iter()
                .filter_map(|machine| {
                    let address = machine.addresses.iter().find(|a| a.starts_with(&prefix))?;
                    let connected = machine.connection == ConnectionState::Connected;
                    let carried = connected && machine.address.as_ref() == Some(address);
                    Some(TunnelUse {
                        host_id: machine.host_id.clone(),
                        name: machine.name.clone(),
                        address: address.clone(),
                        carried,
                        instead: (connected && !carried)
                            .then(|| Route::of_machine(machine, machines).map(|r| r.name()))
                            .flatten(),
                    })
                })
                .collect();
            tunnel_uses.insert(tunnel.id.clone(), uses);
        }

        Self {
            hub,
            tailscale,
            tailscale_state,
            router_subnets,
            router_last_seen,
            router_state,
            home_subnets,
            sightings,
            tunnels_seen,
            tunnel_uses,
            options,
            now,
        }
    }

    /// "just now", "2h ago".
    pub fn ago(&self, at: Timestamp) -> String {
        match crate::lists::age(at, self.now).as_str() {
            "now" => "just now".to_owned(),
            age => format!("{age} ago"),
        }
    }

    /// An imported config's status, saying why when no connection uses it.
    pub fn status(&self, tunnel: &Tunnel) -> String {
        let uses = self
            .tunnel_uses
            .get(&tunnel.id)
            .cloned()
            .unwrap_or_default();
        let carried: Vec<String> = uses
            .iter()
            .filter(|u| u.carried)
            .map(|u| u.name.clone())
            .collect();
        if !carried.is_empty() {
            return format!("Working · carries {}", joined(&carried));
        }
        if tunnel.up {
            return "Working · up now".to_owned();
        }
        if let Some(used) = self.tryable(tunnel)
            && let Some(instead) = &used.instead
        {
            return format!("Not used: {} is connected through {instead}", used.name);
        }
        if uses.is_empty() {
            return "Not used: no machine has a home address inside it".to_owned();
        }
        self.tunnels_seen
            .get(&tunnel.id)
            .map_or("Idle · comes up when herder needs it".to_owned(), |at| {
                format!("Idle · last used {}", self.ago(*at))
            })
    }

    /// A machine connected over another route that has an address through `tunnel`: the
    /// one **Try It Now** reconnects through it.
    pub fn tryable(&self, tunnel: &Tunnel) -> Option<TunnelUse> {
        if tunnel.up {
            return None;
        }
        self.tunnel_uses
            .get(&tunnel.id)?
            .iter()
            .find(|u| u.instead.is_some())
            .cloned()
    }

    /// The fleet's reach in a line, the Hub tab's.
    pub fn summary(&self) -> String {
        match self.hub.state() {
            State::Working => return "Reachable from anywhere through the hub".to_owned(),
            State::WontWork => {
                return format!(
                    "The hub’s public address {} doesn’t reach it from outside",
                    self.hub.host().unwrap_or_default()
                );
            }
            _ => {}
        }
        let mut others = Vec::new();
        if self.options.hub_wireguard_state() == State::Working {
            others.push("herder’s WireGuard".to_owned());
        }
        if self.options.own_vpn_state() == State::Working {
            others.push("your VPN".to_owned());
        }
        if self.tailscale_state == State::Working {
            others.push("Tailscale".to_owned());
        }
        if self.router_state == State::Working {
            others.push("your router’s VPN".to_owned());
        }
        if self.options.relay_state() == State::Working {
            others.push("the Cloudflare relay".to_owned());
        }
        if !others.is_empty() {
            return format!("Reachable over {}", joined(&others));
        }
        if self.hub.state() == State::Unseen {
            return "The hub has a public address, not seen working from outside yet".to_owned();
        }
        if self.tailscale_state == State::Unseen {
            return "Machines have Tailscale addresses, not seen answering on them yet".to_owned();
        }
        "Reached at home only · set up access from anywhere".to_owned()
    }

    /// The fleet's state as one mark.
    pub fn overall(&self) -> State {
        if self.hub.state() == State::WontWork {
            return State::WontWork;
        }
        let states = [
            self.hub.state(),
            self.tailscale_state,
            self.router_state,
            self.options.own_vpn_state(),
            self.options.hub_wireguard_state(),
            self.options.relay_state(),
        ];
        if states.contains(&State::Working) {
            State::Working
        } else if states.contains(&State::Unseen) {
            State::Unseen
        } else {
            State::NotSetUp
        }
    }

    /// Each route by its short name, with its state: the Hub tab's row. herder's own options
    /// join it once set up.
    pub fn routes(&self) -> Vec<(&'static str, State)> {
        let mut routes = vec![
            ("Hub", self.hub.state()),
            ("Tailscale", self.tailscale_state),
            ("Router VPN", self.router_state),
        ];
        routes.extend(
            [
                ("Your VPN", self.options.own_vpn_state()),
                ("WireGuard", self.options.hub_wireguard_state()),
                ("Relay", self.options.relay_state()),
            ]
            .into_iter()
            .filter(|(_, state)| *state != State::NotSetUp),
        );
        routes
    }

    /// The hub's public address when a port forward or a proxy carries it.
    pub fn direct_state(&self) -> State {
        match &self.hub.address {
            Some(address) if !takes_headers(address) => self.hub.state(),
            _ => State::NotSetUp,
        }
    }

    pub fn direct_line(&self) -> String {
        match (self.direct_state(), self.hub.host()) {
            (State::NotSetUp, _) | (_, None) => "Not set up. Optional: a port forward or a proxy \
                                                 of yours to the hub, its address saved once."
                .to_owned(),
            (_, Some(host)) => {
                let checked = self.checked();
                let mut chars = checked.chars();
                let lowered = chars
                    .next()
                    .map(|c| c.to_lowercase().collect::<String>() + chars.as_str())
                    .unwrap_or_default();
                format!("{host} · {lowered}")
            }
        }
    }

    pub fn front_door_state(&self) -> State {
        if self.hub.signed_in {
            State::Working
        } else if self.hub.sign_in.is_some() {
            State::Unseen
        } else {
            State::NotSetUp
        }
    }

    pub fn front_door_line(&self) -> String {
        let host = self.hub.host().unwrap_or_else(|| "the hub".to_owned());
        if self.hub.signed_in {
            format!("Signed in on this device to the login in front of {host}")
        } else if self.hub.sign_in.is_some() {
            format!("The login in front of {host} asks you to sign in with a browser")
        } else {
            "Not set up. Optional: a login such as Cloudflare Access in front of the hub’s \
             tunnel, signed in to here with a browser."
                .to_owned()
        }
    }

    /// What is known of the hub's public address.
    pub fn checked(&self) -> String {
        match &self.hub.check {
            Some(PublicCheck::Connected) => "Connected through it now".to_owned(),
            Some(PublicCheck::LocalOnly(found)) => {
                format!("Resolves only to your local network ({})", found.join(", "))
            }
            Some(PublicCheck::Unresolved) => "Doesn’t resolve".to_owned(),
            _ => self
                .hub
                .last_seen
                .map_or("Not seen working from outside yet".to_owned(), |at| {
                    format!("Worked from outside {}", self.ago(at))
                }),
        }
    }

    pub fn tailscale_line(&self) -> String {
        if self.tailscale.is_empty() {
            return "No machine has a Tailscale address".to_owned();
        }
        let on = if self.tailscale.len() == 1 {
            "On 1 machine".to_owned()
        } else {
            format!("On {} machines", self.tailscale.len())
        };
        match self.tailscale.iter().filter(|m| m.answering).count() {
            0 => on,
            1 => format!("{on} · 1 answers on it now"),
            n => format!("{on} · {n} answer on it now"),
        }
    }

    /// What a machine's row under Tailscale says.
    pub fn tailscale_label(&self, machine: &TailscaleMachine) -> String {
        if machine.answering {
            return "Answers on it now".to_owned();
        }
        machine
            .last_seen
            .map_or("Has a Tailscale address".to_owned(), |at| {
                format!("Answered {}", self.ago(at))
            })
    }

    pub fn router_line(&self) -> String {
        if self.router_state != State::Working {
            return "None seen yet. A VPN app here that reaches home is used by itself, with \
                    nothing to add in herder."
                .to_owned();
        }
        let subnets = self.router_subnets.join(", ");
        match self.router_last_seen {
            Some(at) => format!("Worked from outside home {}, to {subnets}", self.ago(at)),
            None => format!("Working from outside home now, to {subnets}"),
        }
    }
}

/// A machine's address as a route, with the user's choice for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub address: String,
    /// "Local network", "Tailscale", "Through herder-hub".
    pub name: String,
    pub choice: RouteChoice,
    pub in_use: bool,
}

/// A machine's addresses as routes, in the order they are tried.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachineRoutes {
    pub host_id: HostId,
    pub name: String,
    pub entries: Vec<Entry>,
    /// The route in use; `None` while not connected.
    pub route: Option<String>,
    pub round_trip_ms: Option<u32>,
    /// "Slow", "Connecting…", "Offline"; `None` while good.
    pub signal: Option<&'static str>,
}

/// The average round trip from which a link reads slow.
const SLOW_MS: u32 = 300;

impl MachineRoutes {
    pub fn new(machine: &Machine, machines: &[Machine]) -> Self {
        let connected = (machine.connection == ConnectionState::Connected)
            .then(|| machine.address.clone())
            .flatten();
        let entries = machine
            .addresses
            .iter()
            .map(|address| Entry {
                address: address.clone(),
                name: Route::of(address, machines).name(),
                choice: if machine.pinned_address.as_ref() == Some(address) {
                    RouteChoice::Pinned
                } else if machine.disabled_addresses.contains(address) {
                    RouteChoice::Disabled
                } else {
                    RouteChoice::Auto
                },
                in_use: connected.as_ref() == Some(address),
            })
            .collect();
        let signal = match &machine.connection {
            ConnectionState::Connected
                if machine.quality.average_rtt_ms.unwrap_or(0) >= SLOW_MS =>
            {
                Some("Slow")
            }
            ConnectionState::Connected => None,
            ConnectionState::Connecting => Some("Connecting…"),
            ConnectionState::Disconnected { .. } => Some("Offline"),
        };
        Self {
            host_id: machine.host_id.clone(),
            name: machine.name.clone(),
            entries,
            route: Route::of_machine(machine, machines).map(|r| r.name()),
            round_trip_ms: connected.and(machine.quality.last_rtt_ms),
            signal,
        }
    }

    /// The row's line: "Tailscale · 38 ms", "Offline", "Pinned to Home network".
    pub fn line(&self) -> String {
        let mut said = vec![
            self.route
                .clone()
                .or(self.signal.map(str::to_owned))
                .unwrap_or_else(|| "Offline".to_owned()),
        ];
        if let Some(ms) = self.round_trip_ms {
            said.push(format!("{ms} ms"));
        }
        let said = said.join(" · ");
        match self
            .entries
            .iter()
            .find(|e| e.choice == RouteChoice::Pinned)
        {
            None => said,
            Some(pinned) if pinned.in_use => format!("{said} · pinned"),
            Some(pinned) => format!("{said} · pinned to {}", pinned.name),
        }
    }

    /// Every machine's route in one line: "All 4 connected · 4 routes · 12–61 ms".
    pub fn summary(machines: &[Self]) -> String {
        let connected: Vec<&Self> = machines.iter().filter(|m| m.route.is_some()).collect();
        if connected.is_empty() {
            return if machines.is_empty() {
                String::new()
            } else {
                "No machine connected right now".to_owned()
            };
        }
        let count = if connected.len() < machines.len() {
            format!("{} of {} connected", connected.len(), machines.len())
        } else if machines.len() == 1 {
            "Connected".to_owned()
        } else {
            format!("All {} connected", machines.len())
        };
        let mut routes: Vec<String> = Vec::new();
        for route in connected.iter().filter_map(|m| m.route.clone()) {
            if !routes.contains(&route) {
                routes.push(route);
            }
        }
        let over = if routes.len() <= 2 {
            joined(&routes)
        } else {
            format!("{} routes", routes.len())
        };
        let trips: Vec<u32> = connected.iter().filter_map(|m| m.round_trip_ms).collect();
        let trip = match (trips.iter().min(), trips.iter().max()) {
            (Some(low), Some(high)) if low == high => Some(format!("{low} ms")),
            (Some(low), Some(high)) => Some(format!("{low}–{high} ms")),
            _ => None,
        };
        [Some(count), Some(over), trip]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

/// `addresses` with the one at `index` moved `by` places, kept in bounds.
pub fn moving(addresses: &[String], index: usize, by: isize) -> Vec<String> {
    let mut addresses = addresses.to_vec();
    let to = (index as isize + by).clamp(0, addresses.len() as isize - 1) as usize;
    addresses.swap(index, to);
    addresses
}

#[cfg(test)]
mod tests {
    use herder_client_core::FrontDoor;
    use serde_json::json;

    use super::*;
    use crate::lists::tests::machine;

    fn now() -> Timestamp {
        "2026-12-01T12:00:00Z".parse().expect("a time")
    }

    fn hub_fleet() -> Vec<Machine> {
        let mut hub = machine("hub", "herder-hub-0", Vec::new());
        hub.hosts = vec![
            serde_json::from_value(json!({ "host_id": "work", "host_name": "work-mbp", "online": true, "last_seen": "2026-11-01T00:00:00Z", "relay": true }))
                .expect("a host"),
        ];
        hub.addresses = vec![
            "192.168.1.4:7448".to_owned(),
            "wss://hub.example.com".to_owned(),
        ];
        hub.address = Some("wss://hub.example.com".to_owned());
        hub.address_headers.insert(
            "wss://hub.example.com".to_owned(),
            vec![
                "cf-access-client-secret".to_owned(),
                "cf-access-client-id".to_owned(),
            ],
        );
        let mut work = machine("work", "work-mbp", Vec::new());
        work.addresses = vec!["work.tail1.ts.net:7447".to_owned(), "hub://hub".to_owned()];
        work.address = Some("hub://hub".to_owned());
        work.pinned_address = Some("hub://hub".to_owned());
        work.quality.last_rtt_ms = Some(12);
        let mut can = machine("can", "trash-can-01", Vec::new());
        can.addresses = vec!["can.tail1.ts.net:7447".to_owned()];
        can.address = Some("can.tail1.ts.net:7447".to_owned());
        can.quality.last_rtt_ms = Some(38);
        vec![hub, work, can]
    }

    #[test]
    fn a_hub_connected_through_its_public_address_reaches_from_anywhere() {
        let fleet = hub_fleet();
        let reach = Reach::new(
            &fleet,
            None,
            &HashMap::new(),
            &[],
            &Sightings::default(),
            Options::default(),
            now(),
        );
        assert_eq!(reach.summary(), "Reachable from anywhere through the hub");
        assert_eq!(reach.overall(), State::Working);
        assert_eq!(reach.checked(), "Connected through it now");
        assert_eq!(
            headers_summary(&reach.hub.front_door).as_deref(),
            Some("Sends cf-access-client-id, cf-access-client-secret")
        );
        assert_eq!(reach.hub.relays, ["work-mbp"]);
        assert_eq!(
            reach.tailscale_line(),
            "On 2 machines · 1 answers on it now"
        );
        assert_eq!(reach.direct_state(), State::NotSetUp);
        assert!(
            reach
                .sightings
                .contains(&"hub:wss://hub.example.com".to_owned())
        );
        let routes: Vec<MachineRoutes> = fleet
            .iter()
            .map(|m| MachineRoutes::new(m, &fleet))
            .collect();
        assert_eq!(routes[1].line(), "Through herder-hub-0 · 12 ms · pinned");
        assert_eq!(routes[2].line(), "Tailscale · 38 ms");
        assert_eq!(
            MachineRoutes::summary(&routes),
            "All 3 connected · 3 routes · 12–38 ms"
        );
    }

    #[test]
    fn a_public_name_resolving_only_home_wont_work() {
        let mut fleet = hub_fleet();
        fleet[0].address = Some("192.168.1.4:7448".to_owned());
        let resolved =
            HashMap::from([("hub.example.com".to_owned(), vec!["192.168.1.4".to_owned()])]);
        let reach = Reach::new(
            &fleet,
            None,
            &resolved,
            &[],
            &Sightings::default(),
            Options::default(),
            now(),
        );
        assert_eq!(reach.hub.state(), State::WontWork);
        assert_eq!(
            reach.summary(),
            "The hub’s public address hub.example.com doesn’t reach it from outside"
        );
        assert_eq!(
            reach.checked(),
            "Resolves only to your local network (192.168.1.4)"
        );
        // Seen before, it worked then.
        let mut seen = Sightings::default();
        seen.record(
            &["hub:wss://hub.example.com".to_owned()],
            "2026-12-01T10:00:00Z".parse().expect("a time"),
        );
        let reach = Reach::new(
            &fleet,
            None,
            &HashMap::new(),
            &[],
            &seen,
            Options::default(),
            now(),
        );
        assert_eq!(reach.hub.state(), State::Working);
        assert_eq!(reach.checked(), "Worked from outside 2h ago");
    }

    #[test]
    fn a_router_vpn_shows_when_a_home_address_answers_through_a_tunnel() {
        let mut home = machine("box", "box", Vec::new());
        home.address = Some("172.20.40.200:7447".to_owned());
        let wifi = Interface {
            name: "wlan0".to_owned(),
            address: ipv4::parse("10.0.0.5").expect("an ip"),
            netmask: ipv4::parse("255.255.255.0").expect("a mask"),
        };
        let tunnel = Interface {
            name: "wg0".to_owned(),
            address: ipv4::parse("10.8.0.2").expect("an ip"),
            netmask: u32::MAX,
        };
        let fleet = [home];
        let reach = Reach::new(
            &fleet,
            None,
            &HashMap::new(),
            &[wifi, tunnel],
            &Sightings::default(),
            Options::default(),
            now(),
        );
        assert_eq!(reach.router_state, State::Working);
        assert_eq!(
            reach.router_line(),
            "Working from outside home now, to 172.20.40.0/24"
        );
        assert_eq!(reach.summary(), "Reachable over your router’s VPN");
    }

    #[test]
    fn an_imported_config_says_why_it_is_idle() {
        let mut work = machine("work", "work-mbp", Vec::new());
        work.addresses = vec![
            "work.tail1.ts.net:7447".to_owned(),
            "wg://home/192.168.1.5:7447".to_owned(),
        ];
        work.address = Some("work.tail1.ts.net:7447".to_owned());
        let options = Options {
            tunnels: vec![Tunnel {
                id: "home".to_owned(),
                name: "Home router".to_owned(),
                endpoint: "home.example.net:51821".to_owned(),
                allowed_ips: vec!["0.0.0.0/0".to_owned()],
                up: false,
                hub: None,
            }],
            ..Options::default()
        };
        let fleet = [work];
        let reach = Reach::new(
            &fleet,
            None,
            &HashMap::new(),
            &[],
            &Sightings::default(),
            options,
            now(),
        );
        let tunnel = &reach.options.tunnels[0];
        assert_eq!(reach.options.own_vpn_state(), State::Idle);
        assert_eq!(
            reach.options.own_vpn_line(),
            "1 config · idle until herder needs one"
        );
        assert_eq!(
            reach.status(tunnel),
            "Not used: work-mbp is connected through Tailscale"
        );
        assert_eq!(
            reach.tryable(tunnel).map(|u| u.address),
            Some("wg://home/192.168.1.5:7447".to_owned())
        );
        assert_eq!(tunnel.reaches(), "all addresses");
    }

    #[test]
    fn a_front_door_asks_for_a_sign_in_until_signed_in() {
        let mut fleet = hub_fleet();
        fleet[0].front_doors = vec![FrontDoor {
            address: "wss://hub.example.com".to_owned(),
            expires_at: None,
            sign_in: true,
        }];
        let reach = Reach::new(
            &fleet,
            None,
            &HashMap::new(),
            &[],
            &Sightings::default(),
            Options::default(),
            now(),
        );
        assert_eq!(reach.hub.sign_in.as_deref(), Some("Sign In…"));
        assert_eq!(reach.front_door_state(), State::Unseen);
        assert_eq!(
            reach.front_door_line(),
            "The login in front of hub.example.com asks you to sign in with a browser"
        );
    }

    #[test]
    fn headers_are_name_value_lines() {
        let headers =
            parse_headers("CF-Access-Client-Id: abc\n\n  X-Two :  b:c ").expect("headers");
        assert_eq!(
            headers.get("CF-Access-Client-Id").map(String::as_str),
            Some("abc")
        );
        assert_eq!(headers.get("X-Two").map(String::as_str), Some("b:c"));
        assert_eq!(
            parse_headers("nope"),
            Err("“nope” is not Name: value".to_owned())
        );
        assert_eq!(
            parse_headers(": x"),
            Err("“: x” names no header".to_owned())
        );
        assert_eq!(moving(&["a".to_owned(), "b".to_owned()], 0, -1), ["a", "b"]);
        assert_eq!(moving(&["a".to_owned(), "b".to_owned()], 0, 1), ["b", "a"]);
    }
}
