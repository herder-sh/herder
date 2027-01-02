//! Hub, as the Mac app's, in four sections ([`Section`]). **Overview**: what needs you, each
//! with its fix; each hub; each hub's remote access; the updates that are out; and what the
//! other sections hold. **Devices**: your devices. **Machines**: each hub with the machines
//! that sync to it under it, then the machines that sync to none. **Providers**: each
//! machine's provider accounts. A hub's page and a machine's are a click away.
//! Its one **Add** opens **Add to herder** ([`crate::add_device`]): your iPhone or iPad, a web
//! browser, or a computer to run agents, each with its one step; on Machines, on the last.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use herder_client_core::{
    ConnectionState, FleetMachine, GatewayState, Machine, RouteKind, route_kind,
};
use herder_protocol::{
    AccountId, CommandBody, CommandResult, HostId, PersonInfo, RemoteAccess, Role, Timestamp,
    UpdateWhen, WireGuardSettings,
};

use crate::add_device::{Choice, Fleet};
use crate::design;
use crate::directory::Directory;
use crate::hub_page;
use crate::machine_page::Sections;
use crate::machines::{MachineOps, Machines, RemoveAccount};
use crate::needs_you::{self, Fix, Problem};
use crate::remote::{self, Reach, Sightings};
use crate::remote_page::{self, Actions, Reader, RemotePage};
use crate::session_view::Sender;

/// Hub's structure: each hub with the machines that sync to it, then the machines that sync
/// to none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Structure {
    pub hubs: Vec<HubEntry>,
    /// The machines that sync to no hub.
    pub others: Vec<MachineRow>,
}

/// A hub: its name, this device's connection to it, how far it is reached and what it keeps.
#[derive(Clone, Debug, PartialEq)]
pub struct HubEntry {
    pub host_id: HostId,
    pub name: String,
    pub owner: bool,
    pub connected: bool,
    /// "Connected": the name says it is a hub.
    pub state: String,
    /// "Reachable on its network only".
    pub reach: String,
    /// "Keeps copies of 7 sessions, your secrets and provider logins".
    pub keeps: String,
    pub machines: Vec<MachineRow>,
    /// The machines it lists that this device is not signed in to, reached through it.
    pub unsigned: Vec<FleetMachine>,
}

/// A machine that runs sessions: its name, how this device reaches it, whether you are a
/// member there, and its workload: its figures, its agents working and what overloads it.
#[derive(Clone, Debug, PartialEq)]
pub struct MachineRow {
    pub host_id: HostId,
    pub name: String,
    pub reach: String,
    /// Its dot's style class: "connected", "connecting", "away", or "hub-failed" when the
    /// route through its hub failed.
    pub dot: &'static str,
    pub member: bool,
    /// Whether it is offline: no route reaches it and its hub does not hear from it. Its row
    /// then says when it was last seen, and nothing more.
    pub offline: bool,
    /// When its hub last heard from it, when one lists it.
    pub last_seen: Option<Timestamp>,
    /// Its CPU and memory now, while its hub hears from it and it sends stats.
    pub figures: Option<crate::workload::Figures>,
    /// Its agents working.
    pub agents: usize,
    /// Why it is overloaded, its first reason: "High load".
    pub warning: Option<String>,
}

/// Whether `machine` is a hub, which keeps its machines' sessions rather than running any.
pub fn is_hub(machine: &Machine) -> bool {
    !machine.hosts.is_empty() || machine.hub.is_some()
}

impl Structure {
    pub fn new(machines: &[Machine]) -> Self {
        let all: Vec<&Machine> = machines.iter().filter(|m| is_hub(m)).collect();
        // One row per hub: a hub saved twice, as under an old host id, shows once, the
        // connected one first.
        let hubs: Vec<&Machine> = all
            .iter()
            .copied()
            .filter(|hub| {
                let key = hub.fingerprint.to_lowercase();
                let same: Vec<&&Machine> = all
                    .iter()
                    .filter(|m| !key.is_empty() && m.fingerprint.to_lowercase() == key)
                    .collect();
                let kept = same
                    .iter()
                    .find(|m| m.connection == ConnectionState::Connected)
                    .or(same.first());
                kept.is_none_or(|kept| kept.host_id == hub.host_id)
            })
            .collect();
        // Only a hub connected here says who it hears from now.
        let heard: Vec<&HostId> = hubs
            .iter()
            .filter(|hub| hub.connection == ConnectionState::Connected)
            .flat_map(|hub| hub.hosts.iter().filter(|h| h.online).map(|h| &h.host_id))
            .collect();
        let mut rows: Vec<MachineRow> = machines
            .iter()
            .filter(|m| !is_hub(m))
            .map(|machine| {
                let listed = crate::workload::host(&machine.host_id, machines);
                let reach = reach(machine, heard.contains(&&machine.host_id), machines);
                let offline = reach == "Offline";
                // An offline machine's figures are stale: its page shows them, labelled.
                let stats = listed
                    .filter(|host| host.online && !offline)
                    .and_then(|host| host.stats.as_ref());
                MachineRow {
                    host_id: machine.host_id.clone(),
                    name: machine.name.clone(),
                    reach,
                    dot: dot(machine, machines),
                    member: machine.role == Some(Role::Member),
                    offline,
                    last_seen: listed.map(|host| host.last_seen),
                    figures: stats.map(crate::workload::Figures::of),
                    agents: crate::workload::running(machine).len(),
                    warning: stats.and_then(|stats| crate::workload::reason(&stats.warnings)),
                }
            })
            .collect();
        rows.sort_by_key(|row| row.name.to_lowercase());
        let hubs = hubs
            .into_iter()
            .map(|hub| {
                let (taken, kept) = rows
                    .drain(..)
                    .partition(|row| hub.hosts.iter().any(|h| h.host_id == row.host_id));
                rows = kept;
                HubEntry {
                    host_id: hub.host_id.clone(),
                    name: hub.name.clone(),
                    owner: hub.role == Some(Role::Owner),
                    connected: hub.connection == ConnectionState::Connected,
                    state: connection_word(&hub.connection).to_owned(),
                    reach: reachability(hub),
                    keeps: keeps(hub.sessions.len()),
                    machines: taken,
                    unsigned: unsigned(hub, machines),
                }
            })
            .collect();
        Self { hubs, others: rows }
    }
}

/// The machines `hub` lists that this device, with `machines`, is not signed in to: each by
/// the addresses it says and the route through the hub, to sign in to with its certificate.
/// One that has not said its certificate yet can't be.
pub fn unsigned(hub: &Machine, machines: &[Machine]) -> Vec<FleetMachine> {
    hub.hosts
        .iter()
        .filter(|host| {
            !machines.iter().any(|m| {
                m.host_id == host.host_id || host.fingerprint.as_ref() == Some(&m.fingerprint)
            })
        })
        .filter_map(|host| {
            let fingerprint = host.fingerprint.clone()?;
            let mut hosts = host.addresses.clone();
            hosts.push(format!("hub://{}", hub.host_id));
            Some(FleetMachine {
                name: Some(host.host_name.clone()),
                host_id: Some(host.host_id.clone()),
                ..FleetMachine::at(hosts, fingerprint)
            })
        })
        .collect()
}

/// The machines signing in left (`machines::Left`) that this device is still not on, and no
/// hub lists.
pub fn left(
    left: Vec<FleetMachine>,
    machines: &[Machine],
    structure: &Structure,
) -> Vec<FleetMachine> {
    left.into_iter()
        .filter(|machine| {
            !machines
                .iter()
                .any(|m| m.fingerprint == machine.fingerprint)
                && !structure
                    .hubs
                    .iter()
                    .flat_map(|hub| &hub.unsigned)
                    .any(|listed| listed.fingerprint == machine.fingerprint)
        })
        .collect()
}

/// A connection in a word or two: "Connected", "Connecting…", "Offline".
fn connection_word(state: &ConnectionState) -> &'static str {
    match state {
        ConnectionState::Connected => "Connected",
        ConnectionState::Connecting => "Connecting…",
        ConnectionState::Disconnected { .. } => "Offline",
    }
}

/// How this device reaches `machine`, quietly, as a laptop asleep is expected: the route it
/// is connected over, else whether its hub hears from it.
fn reach(machine: &Machine, heard: bool, machines: &[Machine]) -> String {
    if let Some(through) = ThroughHub::of(machine, machines) {
        return through.label();
    }
    match &machine.connection {
        ConnectionState::Connected => machine
            .address
            .as_ref()
            .map(|address| route_name(address, machines))
            .unwrap_or_else(|| "Connected".to_owned()),
        ConnectionState::Connecting => "Connecting…".to_owned(),
        ConnectionState::Disconnected { .. } if heard => "On another network".to_owned(),
        ConnectionState::Disconnected { .. } => "Offline".to_owned(),
    }
}

/// The style class of the dot of a machine, by how it is reached: a ring when it is away,
/// never red, as a laptop asleep is expected; an amber ring when its hub route failed.
fn dot(machine: &Machine, machines: &[Machine]) -> &'static str {
    match ThroughHub::of(machine, machines) {
        Some(ThroughHub::Toward(_)) => "connecting",
        Some(ThroughHub::Offline) => "away",
        Some(ThroughHub::Failed(_)) => "hub-failed",
        None => match machine.connection {
            ConnectionState::Connected => "connected",
            ConnectionState::Connecting => "connecting",
            ConnectionState::Disconnected { .. } => "away",
        },
    }
}

/// How a machine linked to a hub stands while it is not connected. With a hub, the route
/// through it is the normal one and the machine's own addresses only a shortcut when one
/// answers: how they failed says nothing, and the machine is flagged only when the hub route
/// itself fails.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThroughHub {
    /// On its way through the hub of that name, which hears from it or is connecting itself.
    Toward(String),
    /// Its hub does not hear from it: it is off or asleep.
    Offline,
    /// The route through the hub failed: why, as said to the user.
    Failed(String),
}

impl ThroughHub {
    /// How `machine`, among `machines`, stands through its hub (the `hub://` among its
    /// addresses); `None` when it is connected or linked to no hub.
    pub fn of(machine: &Machine, machines: &[Machine]) -> Option<Self> {
        if machine.connection == ConnectionState::Connected {
            return None;
        }
        let (address, hub) =
            machine
                .addresses
                .iter()
                .find_map(|address| match route_kind(address.clone()) {
                    RouteKind::Hub { hub } => Some((address, hub)),
                    _ => None,
                })?;
        let Some(hub) = machines.iter().find(|m| m.host_id == hub) else {
            return Some(Self::Failed("Sign in to your hub first".to_owned()));
        };
        let name = &hub.name;
        match hub.connection {
            ConnectionState::Connecting => return Some(Self::Toward(name.clone())),
            ConnectionState::Disconnected { .. } => {
                return Some(Self::Failed(format!("Can’t reach {name}")));
            }
            ConnectionState::Connected => {}
        }
        if !hub
            .hosts
            .iter()
            .any(|host| host.host_id == machine.host_id && host.online)
        {
            return Some(Self::Offline);
        }
        if let ConnectionState::Disconnected { error } = &machine.connection
            && let Some(why) = crate::machines::route_reason(address, error)
        {
            return Some(Self::Failed(if why.contains("not signed in to the hub") {
                format!("Sign in to {name} first")
            } else {
                format!("{name} can’t reach it: {why}")
            }));
        }
        Some(Self::Toward(name.clone()))
    }

    /// "Through home-hub", "Offline", or why the hub route failed.
    pub fn label(&self) -> String {
        match self {
            Self::Toward(hub) => format!("Through {hub}"),
            Self::Offline => "Offline".to_owned(),
            Self::Failed(why) => why.clone(),
        }
    }

    /// The state a machine page says: "Connecting through home-hub…" on its way; `None` when
    /// it is offline, said as any machine is.
    pub fn state(&self) -> Option<String> {
        match self {
            Self::Toward(hub) => Some(format!("Connecting through {hub}…")),
            _ => None,
        }
    }

    /// Why it is not connected, by the hub route alone; `None` while it is on its way.
    pub fn why(&self) -> Option<String> {
        match self {
            Self::Toward(_) => None,
            Self::Offline => Some("Your hub doesn’t hear from it: it’s off or asleep".to_owned()),
            Self::Failed(why) => Some(why.clone()),
        }
    }
}

/// What carries a connection to `address`: "Local network", "Tailscale", "Through hub".
pub fn route_name(address: &str, machines: &[Machine]) -> String {
    match route_kind(address.to_owned()) {
        RouteKind::HomeNetwork => "Local network".to_owned(),
        RouteKind::OwnVpn { .. } => "Your WireGuard".to_owned(),
        RouteKind::Direct => "Internet".to_owned(),
        RouteKind::SystemVpn => "Tailscale".to_owned(),
        RouteKind::HubWireGuard => "herder’s VPN".to_owned(),
        RouteKind::Tunnel => "Tunnel".to_owned(),
        RouteKind::Hub { hub } => format!(
            "Through {}",
            machines
                .iter()
                .find(|m| m.host_id == hub)
                .map_or("a hub", |m| m.name.as_str())
        ),
        RouteKind::CloudflareRelay => "Cloudflare relay".to_owned(),
    }
}

/// How far an address reaches: its network, a VPN, or anywhere; `None` for a route of this
/// device's own (a WireGuard tunnel, a relay, through a hub).
fn scope(address: &str) -> Option<u8> {
    match route_kind(address.to_owned()) {
        RouteKind::HomeNetwork => Some(0),
        RouteKind::SystemVpn => Some(1),
        RouteKind::Direct | RouteKind::Tunnel => Some(2),
        _ => None,
    }
}

/// The host of `address`, without its scheme, port and path.
fn host(address: &str) -> &str {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let rest = rest.split('/').next().unwrap_or(rest);
    if let Some(v6) = rest.strip_prefix('[') {
        return v6.split(']').next().unwrap_or(v6);
    }
    rest.split(':').next().unwrap_or(rest)
}

/// "Reachable from anywhere, at hub.example.com": how far the hub's addresses reach by
/// themselves, through which one; [`Reach::covers`] says what this device's routes add. A
/// public address says so only as far as it was seen working.
fn reachability(hub: &Machine) -> String {
    let furthest = hub
        .addresses
        .iter()
        .filter_map(|address| scope(address).map(|scope| (scope, address)))
        .fold(None::<(u8, &String)>, |best, next| match best {
            Some(best) if best.0 >= next.0 => Some(best),
            _ => Some(next),
        });
    match furthest {
        Some((2, address)) if hub.address.as_ref() == Some(address) => format!(
            "Reachable from anywhere, at {}: connected through it now",
            host(address)
        ),
        Some((2, address)) => format!(
            "Public address {}, not yet seen working from outside its network",
            host(address)
        ),
        Some((1, address)) => format!("Reachable over your VPN, at {}", host(address)),
        _ => "Reachable on its network only".to_owned(),
    }
}

/// "Keeps copies of 7 sessions, your secrets and provider logins".
fn keeps(sessions: usize) -> String {
    match sessions {
        0 => "Keeps session copies, secrets and provider logins".to_owned(),
        1 => "Keeps a copy of 1 session, your secrets and provider logins".to_owned(),
        n => format!("Keeps copies of {n} sessions, your secrets and provider logins"),
    }
}

/// What a hub said of its remote access.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Remote {
    Asking,
    Answered(Box<RemoteAccess>),
    Failed(String),
}

/// Hub, with the machine pages it opens. Cheap to clone.
// screen: hub
#[derive(Clone)]
pub struct HubPage {
    nav: adw::NavigationView,
    status: gtk::Label,
    page: adw::PreferencesPage,
    machines: Machines,
    sections: Sections,
    /// Each machine's CPU and memory over the last ten minutes, as its hub's samples came in.
    history: crate::workload::Histories,
    state: Rc<RefCell<HubState>>,
}

/// `count` of `one` or `many`.
fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// A row that opens something: its title and second line, `icon` before and a chevron after.
fn opening_row(title: &str, subtitle: &str, icon: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(title))
        .subtitle(glib::markup_escape_text(subtitle))
        .activatable(true)
        .build();
    row.add_prefix(&design::mark(Some(icon), ""));
    row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    row
}

/// A section's mark, as Overview lists it.
fn section_icon(section: Section) -> &'static str {
    match section {
        Section::Overview => "go-home-symbolic",
        Section::Devices => "phone-symbolic",
        Section::People => "system-users-symbolic",
        Section::Machines => "network-server-symbolic",
        Section::Providers => "dialog-password-symbolic",
    }
}

/// Hub's sections, as its switcher names them: one place for what the hub holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    Overview,
    Devices,
    People,
    Machines,
    Providers,
}

impl Section {
    pub const ALL: [Section; 5] = [
        Section::Overview,
        Section::Devices,
        Section::People,
        Section::Machines,
        Section::Providers,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Section::Overview => "Overview",
            Section::Devices => "Devices",
            Section::People => "People",
            Section::Machines => "Machines",
            Section::Providers => "Providers",
        }
    }
}

/// One machine's provider accounts, as Providers lists them. A machine's proxy to its hub's
/// logins is left out: those logins are listed once, under the hub that holds them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderAccounts {
    pub host_id: HostId,
    pub machine: String,
    /// Each account's label, then its provider and login.
    pub accounts: Vec<(String, String)>,
}

/// The provider accounts of `machines`, machine by machine, the ones with none left out.
pub fn provider_accounts(machines: &[Machine]) -> Vec<ProviderAccounts> {
    machines
        .iter()
        .filter_map(|machine| {
            let accounts: Vec<(String, String)> = machine
                .accounts
                .iter()
                .filter(|account| !account.hub_proxy)
                .map(|account| {
                    let mut about = vec![account.provider.as_str().to_owned()];
                    about.extend(account.email.clone());
                    (account.label.clone(), about.join(" · "))
                })
                .collect();
            (!accounts.is_empty()).then(|| ProviderAccounts {
                host_id: machine.host_id.clone(),
                machine: machine.name.clone(),
                accounts,
            })
        })
        .collect()
}

/// A login's page, while open.
#[derive(Clone)]
struct OpenAccount {
    key: crate::providers::LoginKey,
    /// Its accounts, which find it again when its title changes.
    accounts: Vec<(HostId, AccountId)>,
    /// What it draws, as last drawn.
    drawn: String,
    page: adw::PreferencesPage,
}

/// Settings' You page, while open: its dialog, the page, its groups and what they draw.
#[derive(Clone)]
struct OpenYou {
    dialog: glib::WeakRef<adw::PreferencesDialog>,
    page: adw::PreferencesPage,
    groups: Vec<adw::PreferencesGroup>,
    drawn: Option<String>,
}

/// What Hub draws: its structure, each Remote access card by its line and marks, and what
/// needs you, the updates and your devices.
type Drawn = (Structure, Vec<String>, String);

#[derive(Default)]
struct HubState {
    all: Vec<Machine>,
    /// The section shown.
    section: Section,
    /// The switcher's buttons, by section.
    switcher: Vec<(Section, gtk::ToggleButton)>,
    /// What the page draws, as last drawn.
    drawn: Option<Drawn>,
    groups: Vec<adw::PreferencesGroup>,
    sender: Option<Sender>,
    add: Option<Rc<dyn Fn()>>,
    /// Each connected hub's remote access, as last asked.
    remote: HashMap<HostId, Remote>,
    /// The machine whose page is open, and the box its card goes in; its sections are
    /// under it.
    open: Option<(HostId, gtk::Box)>,
    reader: Reader,
    /// The Remote access page, while open.
    remote_page: Option<RemotePage>,
    /// What each machine said of its people, as last asked.
    people: HashMap<HostId, Vec<PersonInfo>>,
    /// The connected machines asked for their people; asked again once they reconnect.
    asked_people: HashSet<HostId>,
    /// A hub's page, while open.
    hub_page: Option<hub_page::HubPage>,
    /// A login's page, while open: the login, its groups as drawn, and the page they are on.
    account: Option<OpenAccount>,
    /// The groups on the login's page.
    account_groups: Vec<adw::PreferencesGroup>,
    /// Settings' You page, while its dialog is open.
    you: Option<OpenYou>,
    /// The newest herder release, once asked.
    latest: Option<String>,
    /// Told what the hub says of the person's agent, from a hub's page.
    on_agent: Option<Rc<dyn Fn(herder_protocol::PersonalAgent)>>,
    /// herder on this computer, as last checked.
    local: crate::local_herder::State,
    /// Whether its service is installed, which Start restarts rather than installs.
    local_installed: bool,
    /// Why Start failed.
    local_problem: Option<String>,
    /// Start is running.
    local_starting: bool,
}

impl HubPage {
    pub fn new() -> Self {
        let title = gtk::Label::builder().label("Hub").xalign(0.0).build();
        title.add_css_class("page-title");
        let status = gtk::Label::builder().xalign(0.0).build();
        status.add_css_class("meta");
        let titles = gtk::Box::new(gtk::Orientation::Vertical, 0);
        titles.set_valign(gtk::Align::Center);
        titles.append(&title);
        titles.append(&status);
        let add = gtk::Button::builder()
            .child(
                &adw::ButtonContent::builder()
                    .icon_name("list-add-symbolic")
                    .label("Add")
                    .build(),
            )
            .tooltip_text("Add a phone, a browser or a computer")
            .build();
        // Hub's one default action, as on the Mac and iPhone.
        add.add_css_class("suggested-action");
        let header = adw::HeaderBar::builder().show_title(false).build();
        header.pack_start(&titles);
        header.pack_end(&add);
        let page = adw::PreferencesPage::new();
        let switcher = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        switcher.add_css_class("linked");
        switcher.set_halign(gtk::Align::Center);
        switcher.set_margin_top(6);
        switcher.set_margin_bottom(6);
        let mut buttons: Vec<(Section, gtk::ToggleButton)> = Vec::new();
        for section in Section::ALL {
            let button = gtk::ToggleButton::builder()
                .label(section.title())
                .active(section == Section::Overview)
                .build();
            if let Some((_, first)) = buttons.first() {
                button.set_group(Some(first));
            }
            switcher.append(&button);
            buttons.push((section, button));
        }
        let root = adw::ToolbarView::new();
        root.add_top_bar(&header);
        root.add_top_bar(&switcher);
        root.set_content(Some(&page));
        let nav = adw::NavigationView::new();
        nav.add(
            &adw::NavigationPage::builder()
                .title("Hub")
                .tag("hub")
                .child(&root)
                .build(),
        );
        let this = Self {
            nav,
            status,
            page,
            machines: Machines::default(),
            sections: Sections::default(),
            history: crate::workload::Histories::default(),
            state: Rc::default(),
        };
        this.sections.set_history(this.history.clone());
        // An overloaded row's warning words take the style's own warning colour.
        let restyled = this.clone();
        adw::StyleManager::default().connect_dark_notify(move |_| restyled.refresh());
        for (section, button) in &buttons {
            let (shower, section) = (this.clone(), *section);
            button.connect_toggled(move |button| {
                if button.is_active() {
                    shower.show_section(section);
                }
            });
        }
        this.state.borrow_mut().switcher = buttons;
        let opener = this.clone();
        this.sections
            .set_open_hub(Rc::new(move |hub: &HostId| opener.open(hub)));
        let changed = this.clone();
        this.state
            .borrow()
            .reader
            .set_changed(Rc::new(move || changed.redraw_remote()));
        let adder = this.clone();
        add.connect_clicked(move |_| {
            // On Machines it opens on a computer, as the Mac's does.
            let machines = adder.state.borrow().section == Section::Machines;
            adder.add(machines.then_some(Choice::Computer));
        });
        let shown = this.clone();
        this.nav.connect_map(move |_| shown.refresh());
        let closed = this.clone();
        this.nav.connect_popped(move |_, popped| {
            if popped.tag().as_deref() == Some("account") {
                closed.state.borrow_mut().account = None;
                closed.state.borrow_mut().account_groups.clear();
            }
            closed.state.borrow_mut().open = None;
            closed.state.borrow_mut().remote_page = None;
            closed.state.borrow_mut().hub_page = None;
            closed.sections.close();
        });
        this
    }

    pub fn widget(&self) -> &adw::NavigationView {
        &self.nav
    }

    pub fn set_ops(&self, ops: Rc<dyn MachineOps>) {
        self.sections.set_ops(Rc::clone(&ops));
        self.machines.set_ops(ops);
    }

    /// What a machine's Agents working opens a session with, and where it learns how long
    /// each has run.
    pub fn set_sessions(
        &self,
        open: crate::machine_page::OpenSession,
        started: crate::machine_page::TurnStarted,
    ) {
        self.sections.set_open_session(open);
        self.sections.set_turn_started(started);
    }

    /// What a hub's page tells of the person's agent once the hub answers.
    pub fn set_on_agent(&self, on_agent: Rc<dyn Fn(herder_protocol::PersonalAgent)>) {
        self.state.borrow_mut().on_agent = Some(on_agent);
    }

    pub fn set_sender(&self, sender: Sender) {
        self.sections.set_sender(Rc::clone(&sender));
        self.state.borrow_mut().sender = Some(sender);
        // Ask again through the new sender.
        self.state.borrow_mut().remote.clear();
        self.refresh();
    }

    /// Opens Add to herder, on `start`'s step when given; `None` without the machines' client.
    pub fn add(&self, start: Option<Choice>) -> Option<adw::Dialog> {
        let ops = self.machines.ops()?;
        let here = match ops.gateway() {
            GatewayState::Through { host_id } | GatewayState::Down { host_id, .. } => Some(host_id),
            GatewayState::Direct => None,
        };
        let (fleet, paste) = {
            let state = self.state.borrow();
            let said = remote::hub_among(&state.all).and_then(|hub| {
                match state.remote.get(&hub.host_id) {
                    Some(Remote::Answered(said)) => Some(said.as_ref()),
                    _ => None,
                }
            });
            (
                Fleet::new(&state.all, said, here.as_ref()),
                state.add.clone(),
            )
        };
        Some(crate::add_device::add_device(
            &self.nav, &ops, fleet, paste, start,
        ))
    }

    /// What Add's Paste a link does: Add machine, which signs this computer in to a link's
    /// machines.
    pub fn set_add(&self, add: Rc<dyn Fn()>) {
        self.sections.set_add_hub(Rc::clone(&add));
        self.state.borrow_mut().add = Some(add);
    }

    pub fn set_remove_account(&self, remove: RemoveAccount) {
        self.machines.set_remove_account(remove);
    }

    pub fn add_machine(&self, parent: &impl IsA<gtk::Widget>, opened: &str) {
        self.machines.add_machine(parent, opened);
    }

    /// Asks for the newest herder release now and once a day after, redrawing with it.
    pub fn watch_releases(&self) {
        let page = self.clone();
        glib::spawn_future_local(async move {
            loop {
                // One that cannot be asked is asked again an hour on.
                let wait = match gio::spawn_blocking(crate::release::latest).await {
                    Ok(Some(latest)) => {
                        page.state.borrow_mut().latest = Some(latest);
                        page.refresh();
                        24 * 60 * 60
                    }
                    _ => 60 * 60,
                };
                glib::timeout_future_seconds(wait).await;
            }
        });
    }

    /// Checks herder on this computer every few seconds, redrawing when it starts or stops.
    pub fn watch_local_herder(&self) {
        let page = self.clone();
        glib::spawn_future_local(async move {
            loop {
                let gateway = page
                    .machines
                    .ops()
                    .map(|ops| ops.gateway())
                    .unwrap_or_default();
                let (installed, local) = crate::local_herder::check(gateway).await;
                let changed = {
                    let mut state = page.state.borrow_mut();
                    state.local_installed = installed;
                    let changed = state.local != local;
                    if changed {
                        state.local = local;
                        state.local_problem = None;
                    }
                    changed
                };
                if changed {
                    page.refresh();
                }
                glib::timeout_future_seconds(5).await;
            }
        });
    }

    /// Says herder on this computer is `local`, with `problem` under it, as a check would.
    #[cfg(test)]
    pub fn set_local_herder_for_test(
        &self,
        local: crate::local_herder::State,
        problem: Option<&str>,
    ) {
        {
            let mut state = self.state.borrow_mut();
            state.local = local;
            state.local_problem = problem.map(str::to_owned);
        }
        self.refresh();
    }

    /// Start: `herder service restart`, or `install` where none is, then redraws with how
    /// it went.
    fn start_local_herder(&self) {
        let action = {
            let mut state = self.state.borrow_mut();
            if state.local_starting {
                return;
            }
            state.local_starting = true;
            state.local_problem = None;
            crate::local_herder::start_action(state.local_installed)
        };
        self.refresh();
        let page = self.clone();
        glib::spawn_future_local(async move {
            let problem = crate::local_herder::start(action).await;
            {
                let mut state = page.state.borrow_mut();
                state.local_starting = false;
                if problem.is_none() {
                    state.local = crate::local_herder::State::Running;
                }
                state.local_problem = problem;
            }
            page.refresh();
        });
    }

    /// Shows `section`, as its switcher button does: Hub's old places open the one that holds
    /// them now.
    pub fn show_section(&self, section: Section) {
        let button = {
            let mut state = self.state.borrow_mut();
            if state.section == section {
                return;
            }
            state.section = section;
            // Drawn again, as the section asks.
            state.drawn = None;
            state
                .switcher
                .iter()
                .find(|(shown, _)| *shown == section)
                .map(|(_, button)| button.clone())
        };
        if let Some(button) = button.filter(|button| !button.is_active()) {
            button.set_active(true);
        }
        self.refresh();
    }

    /// Back to Hub from a machine's page.
    pub fn pop_to_root(&self) {
        self.nav.pop_to_tag("hub");
    }

    /// Takes the machines, redrawing what changed.
    pub fn show(&self, machines: &[Machine]) {
        if self.state.borrow().all == machines {
            return;
        }
        self.state.borrow_mut().all = machines.to_vec();
        crate::workload::record(&mut self.history.borrow_mut(), machines);
        self.sections.show(machines);
        self.refresh();
        let open = self.state.borrow().open.clone();
        if let Some((host_id, holder)) = open {
            match machines.iter().find(|m| m.host_id == host_id) {
                Some(machine) => self.fill(&holder, machine),
                None => self.pop_to_root(),
            }
        }
    }

    /// Asks the connected hubs that have not said what they offer, and redraws when what is
    /// drawn changed.
    fn refresh(&self) {
        let machines = self.state.borrow().all.clone();
        let mut structure = Structure::new(&machines);
        {
            let mut state = self.state.borrow_mut();
            // A hub not connected is asked again once it is.
            state.remote.retain(|host_id, _| {
                structure
                    .hubs
                    .iter()
                    .any(|hub| &hub.host_id == host_id && hub.connected)
            });
        }
        // Asked only while Hub shows, as the Mac app does.
        let showing = self.nav.is_mapped();
        for hub in structure.hubs.iter().filter(|hub| hub.connected) {
            if showing && !self.state.borrow().remote.contains_key(&hub.host_id) {
                self.ask(&hub.host_id, CommandBody::GetRemoteAccess);
            }
        }
        // You asks too while Settings shows it, so machines that connect later are heard.
        if showing || self.state.borrow().you.is_some() {
            self.ask_people(&machines);
        }
        let local = self.state.borrow().local;
        for hub in &mut structure.hubs {
            hub.state = local.hub_state(&hub.state, hub.connected);
        }
        let reaches = self.reaches(&machines, &structure);
        for (entry, reach) in structure.hubs.iter_mut().zip(&reaches) {
            let hub = machines.iter().find(|m| m.host_id == entry.host_id);
            if let Some(covered) = hub.and_then(|hub| reach.covers(hub)) {
                entry.reach = covered;
            }
        }
        let cards: Vec<String> = reaches
            .iter()
            .map(|reach| format!("{} {:?}", reach.summary(), reach.overall()))
            .collect();
        let directory = Directory::new(&machines, &self.state.borrow().people);
        let latest = self.state.borrow().latest.clone();
        let mut problems = needs_you::found(&machines, directory.as_ref(), latest.as_deref());
        if let Some(problem) = reaches.iter().find_map(needs_you::only_at_home) {
            problems.insert(0, problem);
        }
        self.status.set_label(&needs_you::status(&problems));
        self.show_remote_page();
        self.show_hub_page(&cards);
        let left = left(crate::machines::Left::here().load(), &machines, &structure);
        let failures: Vec<Option<String>> = structure
            .hubs
            .iter()
            .flat_map(|hub| &hub.unsigned)
            .chain(&left)
            .map(|machine| self.machines.failure(&machine.fingerprint))
            .collect();
        let section = self.state.borrow().section;
        let providers = provider_accounts(&machines);
        let logins = crate::providers::groups(&machines);
        self.show_account(&machines);
        self.show_you();
        let dark = adw::StyleManager::default().is_dark();
        let local = {
            let state = self.state.borrow();
            (
                state.local,
                state.local_problem.clone(),
                state.local_starting,
            )
        };
        let drawn = (
            structure,
            cards,
            format!(
                "{section:?} {problems:?} {directory:?} {left:?} {failures:?} {providers:?} {logins:?} {dark} {local:?}"
            ),
        );
        if self.state.borrow().drawn.as_ref() == Some(&drawn) {
            return;
        }
        self.draw(
            section,
            &drawn.0,
            &left,
            &reaches,
            &problems,
            directory.as_ref(),
            &providers,
        );
        self.state.borrow_mut().drawn = Some(drawn);
    }

    /// Asks each connected machine you have a role on for its people, once per connection.
    fn ask_people(&self, machines: &[Machine]) {
        let Some(sender) = self.state.borrow().sender.clone() else {
            return;
        };
        let connected: Vec<HostId> = machines
            .iter()
            .filter(|m| m.role.is_some() && m.connection == ConnectionState::Connected)
            .map(|m| m.host_id.clone())
            .collect();
        self.state
            .borrow_mut()
            .asked_people
            .retain(|host_id| connected.contains(host_id));
        for host_id in connected {
            if !self.state.borrow_mut().asked_people.insert(host_id.clone()) {
                continue;
            }
            let reply = sender(host_id.clone(), CommandBody::ListPeople);
            let page = self.clone();
            glib::spawn_future_local(async move {
                // A machine that cannot say keeps what it said before.
                if let Ok(CommandResult::People { people }) = reply.await {
                    page.state.borrow_mut().people.insert(host_id, people);
                    page.refresh();
                }
            });
        }
    }

    /// Runs a problem's or an update's fix.
    fn fix(&self, fix: &Fix) {
        let sender = self.state.borrow().sender.clone();
        match fix {
            Fix::AddDevice => {
                self.add(None);
            }
            Fix::UpdateHerder(hosts) => {
                let Some(sender) = sender else {
                    return;
                };
                for host_id in hosts {
                    let reply = sender(
                        host_id.clone(),
                        CommandBody::UpdateDaemon {
                            when: UpdateWhen::Idle,
                        },
                    );
                    glib::spawn_future_local(async move {
                        // Its update shows on the machine as it goes.
                        let _ = reply.await;
                    });
                }
            }
            Fix::UpdateClis => {
                let Some(ops) = self.machines.ops() else {
                    return;
                };
                let machines = self.state.borrow().all.clone();
                for cell in crate::provider_versions::updatable(&machines) {
                    ops.install_provider(cell.host_id, cell.provider, Box::new(|_| {}));
                }
            }
            // Providers lists what is signed out, each with its Sign in again.
            Fix::SignIn { .. } => self.show_section(Section::Providers),
            Fix::InstallDeveloperTools { host_id } => {
                let Some(sender) = sender else {
                    return;
                };
                let reply = sender(host_id.clone(), CommandBody::InstallDeveloperTools);
                glib::spawn_future_local(async move {
                    // The need clears once someone there finishes Apple's installer.
                    let _ = reply.await;
                });
            }
            Fix::OnTheMachine => {}
            Fix::ImportRouterVpn { .. } => {
                if let Some(ops) = self.machines.ops() {
                    let hub = self.clone();
                    crate::remote_page::import_wireguard(&self.page, ops, move || {
                        hub.redraw_remote();
                    });
                }
            }
            Fix::SetUpRemoteAccess { hub } => self.set_up_remote_access(hub),
            Fix::UseHubAccounts {
                host_id,
                machine,
                names,
                count,
            } => {
                let Some(sender) = sender else {
                    return;
                };
                let host_id = host_id.clone();
                let removal = needs_you::using_hub(machine, names, *count);
                crate::design::confirm_destructive(&self.page, &removal, move || {
                    let reply = sender(host_id.clone(), CommandBody::UseHubAccounts);
                    glib::spawn_future_local(async move {
                        // The accounts leave the machine's list as it announces them.
                        if let Err(err) = reply.await {
                            glib::g_warning!("herder", "using the hub's accounts: {err}");
                        }
                    });
                });
            }
        }
    }

    /// Shows the open hub page its hub as it is now.
    fn show_hub_page(&self, cards: &[String]) {
        let (page, machine) = {
            let state = self.state.borrow();
            let Some(page) = state.hub_page.clone() else {
                return;
            };
            let machine = state.all.iter().find(|m| m.host_id == page.hub()).cloned();
            (page, machine)
        };
        match machine {
            Some(machine) => page.show(&machine, &cards.join("\n")),
            None => self.pop_to_root(),
        }
    }

    /// Opens the hub's page: how current its copy of each host is, and its secrets.
    pub fn open_hub(&self, host_id: &HostId) {
        let Some(machine) = self
            .state
            .borrow()
            .all
            .iter()
            .find(|m| &m.host_id == host_id)
            .cloned()
        else {
            return;
        };
        let (carder, hub) = (self.clone(), host_id.clone());
        let card: Rc<dyn Fn() -> gtk::Widget> = Rc::new(move || {
            let machines = carder.state.borrow().all.clone();
            let structure = Structure::new(&machines);
            let several = structure.hubs.len() > 1;
            let reach = carder
                .reaches(&machines, &structure)
                .into_iter()
                .find(|reach| reach.options.hub.as_ref() == Some(&hub));
            let group = adw::PreferencesGroup::builder()
                .title("Remote access")
                .build();
            if let Some(reach) = reach {
                let (opener, hub) = (carder.clone(), hub.clone());
                group.add(&remote_page::card(
                    &reach,
                    several,
                    Rc::new(move || opener.open_remote(Some(hub.clone()))),
                ));
            }
            group.upcast()
        });
        let (sender, on_agent) = {
            let state = self.state.borrow();
            // Only the hub the person's agent lives on tells of it.
            let agents = crate::personal_agent::hub(&state.all);
            let agents = agents.is_some_and(|hub| hub.host_id == *host_id);
            (
                state.sender.clone(),
                state.on_agent.clone().filter(|_| agents),
            )
        };
        let page = hub_page::HubPage::new(host_id.clone(), sender, card, on_agent);
        self.pop_to_root();
        let settings = crate::design::icon_button("emblem-system-symbolic", "Machine settings");
        let (opener, hub) = (self.clone(), host_id.clone());
        settings.connect_clicked(move |_| opener.open(&hub));
        // The page says the hub's name, as the Mac's does.
        let header = adw::HeaderBar::builder().show_title(false).build();
        header.pack_end(&settings);
        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.set_content(Some(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .child(
                    &adw::Clamp::builder()
                        .maximum_size(920)
                        .child(page.widget())
                        .build(),
                )
                .build(),
        ));
        self.nav.push(
            &adw::NavigationPage::builder()
                .title(&machine.name)
                .child(&view)
                .build(),
        );
        self.state.borrow_mut().hub_page = Some(page);
        self.state.borrow_mut().drawn = None;
        self.refresh();
    }

    /// Each hub's reach, or the fleet's with no hub.
    fn reaches(&self, machines: &[Machine], structure: &Structure) -> Vec<Reach> {
        let state = self.state.borrow();
        let ops = self.machines.ops();
        let hubs: Vec<Option<&HostId>> = if structure.hubs.is_empty() {
            vec![None]
        } else {
            structure
                .hubs
                .iter()
                .map(|hub| Some(&hub.host_id))
                .collect()
        };
        hubs.into_iter()
            .map(|hub| {
                state.reader.reach(
                    machines,
                    hub,
                    hub.and_then(|hub| state.remote.get(hub)),
                    ops.as_ref(),
                )
            })
            .collect()
    }

    /// Draws Hub's cards and the open Remote access page again, after a change the
    /// machines do not show, such as a WireGuard config imported or a name looked up.
    fn redraw_remote(&self) {
        self.state.borrow_mut().drawn = None;
        self.refresh();
    }

    /// Shows the open Remote access page the machines and what its hub said.
    fn show_remote_page(&self) {
        let (page, machines, said) = {
            let state = self.state.borrow();
            let Some(page) = state.remote_page.clone() else {
                return;
            };
            let said = page.hub().and_then(|hub| state.remote.get(&hub).cloned());
            (page, state.all.clone(), said)
        };
        page.show(&machines, said.as_ref());
    }

    /// What the Remote access page does, through Hub.
    fn remote_actions(&self) -> Actions {
        let (asker, opener, changed) = (self.clone(), self.clone(), self.clone());
        Actions {
            ops: self.machines.ops(),
            sender: self.state.borrow().sender.clone(),
            ask: Rc::new(move |hub: &HostId, command| asker.ask(hub, command)),
            open_machine: Rc::new(move |host_id: &HostId| opener.open(host_id)),
            changed: Rc::new(move || changed.redraw_remote()),
        }
    }

    /// Opens the Remote access page of `hub`; `None` with no hub.
    pub fn open_remote(&self, hub: Option<HostId>) {
        let machines = self.state.borrow().all.clone();
        let title = remote_page::title(&machines, hub.as_ref());
        let reader = self.state.borrow().reader.clone();
        let page = RemotePage::new(hub, reader, self.remote_actions());
        self.pop_to_root();
        let view = adw::ToolbarView::new();
        view.add_top_bar(&adw::HeaderBar::new());
        view.set_content(Some(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .child(
                    &adw::Clamp::builder()
                        .maximum_size(920)
                        .child(page.widget())
                        .build(),
                )
                .build(),
        ));
        self.nav.push(
            &adw::NavigationPage::builder()
                .title(&title)
                .child(&view)
                .build(),
        );
        self.state.borrow_mut().remote_page = Some(page);
        self.show_remote_page();
    }

    /// Keeps what was seen working from outside in `sightings`.
    pub fn set_sightings(&self, sightings: Sightings) {
        self.state.borrow().reader.set_sightings(sightings);
    }

    /// Sends `command`, a remote access one, to the hub `host_id`, and redraws with its answer.
    fn ask(&self, host_id: &HostId, command: CommandBody) {
        let Some(sender) = self.state.borrow().sender.clone() else {
            return;
        };
        self.state
            .borrow_mut()
            .remote
            .entry(host_id.clone())
            .or_insert(Remote::Asking);
        let reply = sender(host_id.clone(), command);
        let page = self.clone();
        let host_id = host_id.clone();
        glib::spawn_future_local(async move {
            let remote = match reply.await {
                Ok(CommandResult::RemoteAccess { remote_access }) => {
                    Remote::Answered(remote_access)
                }
                Ok(other) => Remote::Failed(format!("The hub answered {other:?}")),
                Err(err) => Remote::Failed(remote::explain(&err)),
            };
            page.state.borrow_mut().remote.insert(host_id, remote);
            page.refresh();
        });
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "what one section draws comes from refresh, each part named"
    )]
    fn draw(
        &self,
        section: Section,
        structure: &Structure,
        left: &[FleetMachine],
        reaches: &[Reach],
        problems: &[Problem],
        directory: Option<&Directory>,
        providers: &[ProviderAccounts],
    ) {
        let groups = std::mem::take(&mut self.state.borrow_mut().groups);
        for group in groups {
            self.page.remove(&group);
        }
        let groups = match section {
            Section::Overview => {
                self.overview(structure, left, reaches, problems, directory, providers)
            }
            Section::Devices => vec![self.devices(directory)],
            Section::People => self.people(directory),
            Section::Machines => self.machine_groups(structure, left),
            Section::Providers => {
                let machines = self.state.borrow().all.clone();
                crate::providers::section(&machines, &self.provider_actions())
            }
        };
        for group in &groups {
            self.page.add(group);
        }
        self.state.borrow_mut().groups = groups;
    }

    /// Overview: what needs you, the machines this device isn't signed in to, each hub, what
    /// the other sections hold, remote access and the updates.
    fn overview(
        &self,
        structure: &Structure,
        left: &[FleetMachine],
        reaches: &[Reach],
        problems: &[Problem],
        directory: Option<&Directory>,
        providers: &[ProviderAccounts],
    ) -> Vec<adw::PreferencesGroup> {
        let mut groups = Vec::new();
        let fixer = self.clone();
        let fix: Rc<dyn Fn(&Fix)> = Rc::new(move |fix: &Fix| fixer.fix(fix));
        let (needing, updates): (Vec<Problem>, Vec<Problem>) =
            problems.iter().cloned().partition(|p| !p.suggestion);
        if !needing.is_empty() {
            groups.push(needs_you::section(&needing, &fix));
        }
        // A sign-in that didn't finish stays in sight, with its Try again, not only under
        // Machines.
        let unsigned: Vec<&FleetMachine> = structure
            .hubs
            .iter()
            .flat_map(|hub| &hub.unsigned)
            .chain(left)
            .collect();
        if !unsigned.is_empty() {
            let group = adw::PreferencesGroup::builder()
                .title("Not signed in")
                .description("This computer isn’t signed in to these yet.")
                .build();
            for machine in unsigned {
                group.add(&self.unsigned_row(machine));
            }
            groups.push(group);
        }
        if !structure.hubs.is_empty() {
            let group = design::group(
                if structure.hubs.len() == 1 {
                    "This hub"
                } else {
                    "Hubs"
                },
                None,
            );
            for hub in &structure.hubs {
                group.add(&self.hub_row(hub));
            }
            groups.push(group);
        }
        // The hub's row says the app reaches it; this says herder here doesn't.
        let (local, problem, starting) = {
            let state = self.state.borrow();
            (
                state.local,
                state.local_problem.clone(),
                state.local_starting,
            )
        };
        if local == crate::local_herder::State::Down {
            let page = self.clone();
            groups.push(crate::local_herder::card(
                problem.as_deref(),
                starting,
                move || {
                    page.start_local_herder();
                },
            ));
        }
        // Every row Machines lists: the hubs, theirs, those not signed in, and the others.
        let machines: usize = structure
            .hubs
            .iter()
            .map(|hub| 1 + hub.machines.len() + hub.unsigned.len())
            .sum::<usize>()
            + left.len()
            + structure.others.len();
        // Until the machines list their people, the devices are not known: no count is made up.
        let devices = directory.map(|d| d.devices.len());
        let accounts: usize = providers.iter().map(|p| p.accounts.len()).sum();
        let held = design::group(
            match structure.hubs.len() {
                0 => "Everything here",
                1 => "In this hub",
                _ => "In your hubs",
            },
            None,
        );
        for (section, count) in [
            (
                Section::Devices,
                devices.map_or_else(
                    || "Yours, and adding one".to_owned(),
                    |devices| plural(devices, "device", "devices"),
                ),
            ),
            (
                Section::People,
                directory.map_or_else(
                    || "You, and inviting a teammate".to_owned(),
                    |d| plural(1 + d.teammates.len(), "person", "people"),
                ),
            ),
            (Section::Machines, plural(machines, "machine", "machines")),
            (Section::Providers, plural(accounts, "account", "accounts")),
        ] {
            let row = opening_row(section.title(), &count, section_icon(section));
            let page = self.clone();
            row.connect_activated(move |_| page.show_section(section));
            held.add(&row);
        }
        groups.push(held);
        groups.push(self.remote_group(structure, reaches));
        if !updates.is_empty() {
            groups.push(needs_you::updates(&updates, &fix));
        }
        groups
    }

    /// People: everyone on your machines, you first; until a machine lists its people, that
    /// they are being asked for.
    fn people(&self, directory: Option<&Directory>) -> Vec<adw::PreferencesGroup> {
        let Some(directory) = directory else {
            let group = design::group("People", None);
            group.set_description(Some("Asking your machines who is on them…"));
            return vec![group];
        };
        let people = self.state.borrow().people.clone();
        let shower = self.clone();
        let actions = crate::people::Actions {
            show: Rc::new(move |anchor, person| shower.show_person(anchor, person)),
            invite: Rc::new(move |anchor| crate::people::invite().present(Some(anchor))),
        };
        crate::people::section(directory, &people, &actions)
    }

    /// A teammate's sheet, over `anchor`.
    fn show_person(&self, anchor: &gtk::Widget, person: &crate::directory::Person) {
        let (machines, people) = {
            let state = self.state.borrow();
            (state.all.clone(), state.people.clone())
        };
        let Some(directory) = Directory::new(&machines, &people) else {
            return;
        };
        let signer = self.clone();
        let sign_out: crate::people::SignOut =
            Rc::new(move |anchor, person, device| signer.sign_out(anchor, person, device));
        crate::people::person_sheet(&directory, &people, person, &sign_out).present(Some(anchor));
    }

    /// Asks, then signs `device` of `person` out of every machine it is on; each machine asks
    /// your other devices to approve it, as this one has no passkey.
    fn sign_out(
        &self,
        anchor: &gtk::Widget,
        person: &crate::directory::Person,
        device: &crate::directory::Device,
    ) {
        let (machines, people) = {
            let state = self.state.borrow();
            (state.all.clone(), state.people.clone())
        };
        let Some(directory) = Directory::new(&machines, &people) else {
            return;
        };
        let removal = crate::people::sign_out_removal(&directory, person, device);
        let owned = crate::people::owned_hosts(&directory, device);
        let paired: Vec<(HostId, Vec<String>)> = device
            .paired
            .iter()
            .filter(|(host, _)| owned.contains(host))
            .map(|(host, ids)| (host.clone(), ids.clone()))
            .collect();
        let names: HashMap<HostId, String> = machines
            .iter()
            .map(|m| (m.host_id.clone(), m.name.clone()))
            .collect();
        self.revoke(anchor, &removal, paired, names);
    }

    /// Asks `removal`, then unpairs each device of `paired` from its machine, one machine at a
    /// time: each asks your Mac or iPhone to approve it, as this app has no passkey. The sheet
    /// `anchor` is on closes; what failed is said, by the machine's name in `names`.
    fn revoke(
        &self,
        anchor: &gtk::Widget,
        removal: &crate::destructive::Removal,
        paired: Vec<(HostId, Vec<String>)>,
        names: HashMap<HostId, String>,
    ) {
        let Some(sender) = self.state.borrow().sender.clone() else {
            return;
        };
        let sheet = anchor
            .ancestor(adw::Dialog::static_type())
            .and_downcast::<adw::Dialog>()
            // Settings stays open: its You page draws again once the machines say.
            .filter(|sheet| !sheet.is::<adw::PreferencesDialog>());
        let page = self.clone();
        crate::destructive::confirm(anchor, removal, move || {
            if let Some(sheet) = &sheet {
                sheet.close();
            }
            let (sender, paired, names, page) =
                (sender.clone(), paired.clone(), names.clone(), page.clone());
            glib::spawn_future_local(async move {
                let mut failed: Vec<String> = Vec::new();
                for (host_id, ids) in &paired {
                    for id in ids {
                        let reply = sender(
                            host_id.clone(),
                            CommandBody::RevokeDevice {
                                device_id: herder_protocol::DeviceId::new(id.as_str()),
                                assertion: None,
                            },
                        );
                        if let Err(err) = reply.await {
                            let name = names.get(host_id).cloned().unwrap_or_default();
                            failed.push(format!("{name}: {err}"));
                        }
                    }
                    page.state.borrow_mut().asked_people.remove(host_id);
                }
                let machines = page.state.borrow().all.clone();
                page.ask_people(&machines);
                page.refresh();
                if !failed.is_empty() {
                    let alert = adw::AlertDialog::builder()
                        .heading("The device wasn’t signed out everywhere")
                        .body(failed.join("\n"))
                        .close_response("ok")
                        .build();
                    alert.add_response("ok", "OK");
                    alert.present(Some(&page.page));
                }
            });
        });
    }

    /// Settings' You page for `dialog`: drawn now from what the machines said of their people,
    /// and again as they say more.
    pub fn you_page(&self, dialog: &adw::PreferencesDialog) -> adw::PreferencesPage {
        let page = crate::you::page();
        self.state.borrow_mut().you = Some(OpenYou {
            dialog: dialog.downgrade(),
            page: page.clone(),
            groups: Vec::new(),
            drawn: None,
        });
        // Forgotten as Settings closes, so a closed dialog is neither redrawn nor kept.
        let state = Rc::downgrade(&self.state);
        dialog.connect_closed(move |_| {
            if let Some(state) = state.upgrade() {
                state.borrow_mut().you = None;
            }
        });
        let machines = self.state.borrow().all.clone();
        self.ask_people(&machines);
        self.show_you();
        page
    }

    /// Draws the You page again when what it shows changed; forgets it once its dialog is gone.
    fn show_you(&self) {
        let Some(open) = self.state.borrow().you.clone() else {
            return;
        };
        let Some(dialog) = open.dialog.upgrade() else {
            self.state.borrow_mut().you = None;
            return;
        };
        let (machines, people) = {
            let state = self.state.borrow();
            (state.all.clone(), state.people.clone())
        };
        let you = Directory::new(&machines, &people).map(|d| crate::you::You::new(&d, &people));
        let now = format!("{you:?}");
        if open.drawn.as_deref() == Some(now.as_str()) {
            return;
        }
        for group in &open.groups {
            open.page.remove(group);
        }
        let groups = match &you {
            Some(you) => {
                let (adder, signer) = (self.clone(), self.clone());
                let actions = crate::you::Actions {
                    add_device: Rc::new(move || {
                        adder.add(None);
                    }),
                    sign_out: Rc::new(move |anchor, device| signer.sign_out_mine(anchor, device)),
                };
                crate::you::groups(&dialog, you, &actions)
            }
            None => crate::you::asking(),
        };
        for group in &groups {
            open.page.add(group);
        }
        if let Some(open) = self.state.borrow_mut().you.as_mut() {
            open.groups = groups;
            open.drawn = Some(now);
        }
    }

    /// Asks, then signs one of your devices out of the machines it is on that you own.
    fn sign_out_mine(&self, anchor: &gtk::Widget, device: &crate::directory::Device) {
        let (machines, people) = {
            let state = self.state.borrow();
            (state.all.clone(), state.people.clone())
        };
        let Some(directory) = Directory::new(&machines, &people) else {
            return;
        };
        let you = crate::you::You::new(&directory, &people);
        let removal = crate::you::sign_out_removal(&you, device);
        let owned = you.owned_hosts(device);
        let paired: Vec<(HostId, Vec<String>)> = device
            .paired
            .iter()
            .filter(|(host, _)| owned.contains(host))
            .map(|(host, ids)| (host.clone(), ids.clone()))
            .collect();
        let names: HashMap<HostId, String> = machines
            .iter()
            .map(|m| (m.host_id.clone(), m.name.clone()))
            .collect();
        self.revoke(anchor, &removal, paired, names);
    }

    /// Devices: yours, and adding one.
    fn devices(&self, directory: Option<&Directory>) -> adw::PreferencesGroup {
        let group = match directory.filter(|d| !d.devices.is_empty()) {
            Some(directory) => needs_you::devices(directory),
            None => design::group("Your devices", None),
        };
        let add = adw::ActionRow::builder()
            .title("Add a device…")
            .subtitle("Your iPhone or iPad, or a web browser")
            .activatable(true)
            .build();
        add.add_prefix(&gtk::Image::from_icon_name("list-add-symbolic"));
        let page = self.clone();
        add.connect_activated(move |_| {
            page.add(None);
        });
        group.add(&add);
        group
    }

    /// Machines: each hub with the machines that sync to it, those not signed in, then the
    /// machines that sync to none.
    fn machine_groups(
        &self,
        structure: &Structure,
        left: &[FleetMachine],
    ) -> Vec<adw::PreferencesGroup> {
        let mut groups = Vec::new();
        for (index, hub) in structure.hubs.iter().enumerate() {
            let group = adw::PreferencesGroup::new();
            if index == 0 {
                group.set_title("Hub and machines");
            }
            group.add(&self.hub_row(hub));
            for row in &hub.machines {
                group.add(&self.machine_row(row));
            }
            for machine in &hub.unsigned {
                group.add(&self.unsigned_row(machine));
            }
            groups.push(group);
        }
        if !left.is_empty() {
            let group = adw::PreferencesGroup::builder()
                .title("Not signed in")
                .description("Signing in to these didn’t finish on this computer.")
                .build();
            for machine in left {
                group.add(&self.unsigned_row(machine));
            }
            groups.push(group);
        }
        if !structure.others.is_empty() || structure.hubs.is_empty() {
            let group = adw::PreferencesGroup::new();
            if structure.hubs.is_empty() {
                group.set_title("Machines");
                group.set_description(Some(if structure.others.is_empty() {
                    "No machines yet. Add one that runs herder daemon, from the link a herder \
                     app of yours shares."
                } else {
                    "No hub yet. A hub keeps session copies, secrets and provider logins, and \
                     your machines sync to it."
                }));
            } else {
                group.set_title("Other machines");
                group.set_description(Some(
                    "These don’t sync to the hub. An owner turns it on from the machine’s page.",
                ));
            }
            for row in &structure.others {
                group.add(&self.machine_row(row));
            }
            groups.push(group);
        }
        groups
    }

    fn hub_row(&self, hub: &HubEntry) -> adw::ActionRow {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&hub.name))
            .subtitle(glib::markup_escape_text(&format!(
                "{}\n{}\n{}",
                hub.state, hub.reach, hub.keeps
            )))
            .subtitle_lines(0)
            .activatable(true)
            .build();
        row.add_css_class("hub-row");
        row.add_prefix(&crate::design::mark(Some("network-workgroup-symbolic"), ""));
        let settings = crate::design::icon_button("emblem-system-symbolic", "Machine settings");
        let (page, host_id) = (self.clone(), hub.host_id.clone());
        settings.connect_clicked(move |_| page.open(&host_id));
        row.add_suffix(&settings);
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        let page = self.clone();
        let host_id = hub.host_id.clone();
        row.connect_activated(move |_| page.open_hub(&host_id));
        row
    }

    /// A machine's row: its dot, its name and one line, how this device reaches it after why
    /// it is overloaded in the warning colour; then its CPU and memory over the last ten
    /// minutes and its agents working. An offline machine's line says when it was last seen,
    /// and nothing more.
    fn machine_row(&self, machine: &MachineRow) -> adw::ActionRow {
        let now = Timestamp::now();
        let mut parts = vec![machine.reach.clone()];
        if machine.offline
            && let Some(seen) = machine.last_seen
        {
            parts.push(crate::workload::seen_ago(seen, now));
        }
        if machine.member {
            parts.push("Member".to_owned());
        }
        let mut subtitle = glib::markup_escape_text(&parts.join(" · ")).to_string();
        let warning = machine.warning.as_ref().filter(|_| !machine.offline);
        if let Some(warning) = warning {
            // The line is drawn whole (`.warned`), so the warning reads at full strength and
            // the route dims as a subtitle does.
            let colour = crate::theme::warning(adw::StyleManager::default().is_dark());
            subtitle = format!(
                "<span foreground=\"{colour}\">{}</span><span alpha=\"55%\"> · {subtitle}</span>",
                glib::markup_escape_text(warning)
            );
        }
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&machine.name))
            .subtitle(subtitle)
            .activatable(true)
            .build();
        row.add_css_class("machine-row");
        if warning.is_some() {
            row.add_css_class("warned");
        }
        let dot = gtk::Box::builder().valign(gtk::Align::Center).build();
        dot.add_css_class("dot");
        dot.add_css_class(machine.dot);
        // In a slot as wide as the hub's mark, so every name in the group lines up.
        let slot = gtk::Box::builder()
            .width_request(32)
            .valign(gtk::Align::Center)
            .build();
        // Centred in the slot: the dot is 8 px wide.
        dot.set_margin_start(12);
        slot.append(&dot);
        row.add_prefix(&slot);
        if !machine.offline {
            let history = self.history.borrow();
            if let Some(figures) = crate::workload::row_figures(
                machine.figures.as_ref(),
                history.get(&machine.host_id),
                machine.agents,
            ) {
                row.add_suffix(&figures);
            }
        }
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        let page = self.clone();
        let host_id = machine.host_id.clone();
        row.connect_activated(move |_| page.open(&host_id));
        row
    }

    /// A machine of yours this device is not signed in to: why the last try failed, else that
    /// it is not, and Sign in, or Try again once a try failed.
    // screen: machines-unsigned
    fn unsigned_row(&self, machine: &FleetMachine) -> adw::ActionRow {
        let name = machine
            .name
            .clone()
            .filter(|name| !name.is_empty())
            .or_else(|| machine.hosts.first().cloned())
            .unwrap_or_default();
        let failure = self.machines.failure(&machine.fingerprint);
        let subtitle = failure
            .clone()
            .unwrap_or_else(|| "Not signed in on this computer".to_owned());
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&name))
            .subtitle(glib::markup_escape_text(&subtitle))
            .subtitle_lines(0)
            .build();
        row.add_css_class("unsigned-row");
        row.add_prefix(&crate::design::mark(Some("dialog-password-symbolic"), ""));
        let label = if failure.is_some() {
            "Try again"
        } else {
            "Sign in"
        };
        let button = crate::design::button(label, crate::design::Kind::Primary);
        button.set_valign(gtk::Align::Center);
        let (page, machine) = (self.clone(), machine.clone());
        button.connect_clicked(move |_| {
            let after = page.clone();
            page.machines
                .sign_in_to(&page.page, machine.clone(), Rc::new(move || after.redraw()));
        });
        row.add_suffix(&button);
        row
    }

    /// Draws Hub again, as a sign-in from it ended.
    fn redraw(&self) {
        self.state.borrow_mut().drawn = None;
        self.refresh();
    }

    /// Remote access: a card per hub, each opening its page; one with no hub.
    fn remote_group(&self, structure: &Structure, reaches: &[Reach]) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::builder()
            .title("Remote access")
            .build();
        let several = structure.hubs.len() > 1;
        for reach in reaches {
            let page = self.clone();
            let hub = reach.options.hub.clone();
            group.add(&remote_page::card(
                reach,
                several,
                Rc::new(move || page.open_remote(hub.clone())),
            ));
        }
        group
    }

    /// Opens herder's VPN's guided setup for `hub`.
    fn set_up_remote_access(&self, hub: &HostId) {
        let machines = self.state.borrow().all.clone();
        let structure = Structure::new(&machines);
        let Some(reach) = self
            .reaches(&machines, &structure)
            .into_iter()
            .find(|reach| reach.options.hub.as_ref() == Some(hub))
        else {
            return;
        };
        let lan = machines
            .iter()
            .find(|m| &m.host_id == hub)
            .and_then(remote::HomeAddress::lan);
        let (page, hub) = (self.clone(), hub.clone());
        remote_page::setup(
            &self.page,
            &reach,
            lan.as_deref(),
            Rc::new(move |settings, done| page.turn_on_vpn(&hub, settings, done)),
        );
    }

    /// Turns herder's VPN on at `hub` with `settings`, keeping the rest of its remote access;
    /// this device joins it on its own. `done` says how that went.
    fn turn_on_vpn(
        &self,
        hub: &HostId,
        settings: WireGuardSettings,
        done: Box<dyn FnOnce(Result<(), String>)>,
    ) {
        let Some(sender) = self.state.borrow().sender.clone() else {
            return done(Err("Not connected".to_owned()));
        };
        let machines = self.state.borrow().all.clone();
        let reach = self
            .reaches(&machines, &Structure::new(&machines))
            .into_iter()
            .find(|reach| reach.options.hub.as_ref() == Some(hub));
        let Some(reach) = reach else {
            return done(Err("The hub isn’t connected".to_owned()));
        };
        let settings = reach.options.with_wireguard(Some(settings));
        let reply = sender(
            hub.clone(),
            CommandBody::SetRemoteAccess {
                settings: Box::new(settings),
            },
        );
        let (page, hub) = (self.clone(), hub.clone());
        glib::spawn_future_local(async move {
            match reply.await {
                Ok(CommandResult::RemoteAccess { remote_access }) => {
                    page.state
                        .borrow_mut()
                        .remote
                        .insert(hub.clone(), Remote::Answered(remote_access));
                    page.refresh();
                    done(Ok(()));
                }
                Ok(other) => done(Err(format!("The hub answered {other:?}"))),
                Err(err) => done(Err(remote::explain(&err))),
            }
        });
    }

    /// What Providers and a login's page do.
    fn provider_actions(&self) -> crate::providers::Actions {
        let (opener, machine_opener) = (self.clone(), self.clone());
        let (signer, remover, setter) = (self.clone(), self.clone(), self.clone());
        crate::providers::Actions {
            open: Rc::new(move |key| opener.open_account(key)),
            open_machine: Rc::new(move |host_id| machine_opener.open(host_id)),
            sign_in: Rc::new(move |anchor, login, place| signer.sign_in(anchor, login, place)),
            remove: Rc::new(move |anchor, place| remover.remove_account(anchor, place)),
            set_fallback: Rc::new(move |key, fallback| setter.set_fallback(key, fallback)),
        }
    }

    /// Opens a login's page.
    pub fn open_account(&self, key: &crate::providers::LoginKey) {
        let machines = self.state.borrow().all.clone();
        let Some(login) = crate::providers::find(&machines, key) else {
            return;
        };
        let page = adw::PreferencesPage::new();
        let view = adw::ToolbarView::new();
        view.add_top_bar(&adw::HeaderBar::new());
        view.set_content(Some(&page));
        self.pop_to_root();
        self.nav.push(
            &adw::NavigationPage::builder()
                .title(&login.title)
                .tag("account")
                .child(&view)
                .build(),
        );
        {
            let mut state = self.state.borrow_mut();
            state.account = Some(OpenAccount {
                key: key.clone(),
                accounts: login.accounts(),
                drawn: String::new(),
                page,
            });
            state.account_groups.clear();
        }
        self.show_account(&machines);
    }

    /// Draws the open login's page again when what it shows changed; goes back to Providers
    /// once its last account is gone.
    fn show_account(&self, machines: &[Machine]) {
        let Some(open) = self.state.borrow().account.clone() else {
            return;
        };
        let found = crate::providers::find(machines, &open.key)
            .or_else(|| crate::providers::find_holding(machines, &open.accounts));
        let Some(login) = found else {
            self.state.borrow_mut().account = None;
            self.pop_to_root();
            return;
        };
        let now = format!("{login:?}");
        if now == open.drawn {
            return;
        }
        let old = std::mem::take(&mut self.state.borrow_mut().account_groups);
        for group in old {
            open.page.remove(&group);
        }
        let groups = crate::providers::AccountPage::groups(&login, &self.provider_actions());
        for group in &groups {
            open.page.add(group);
        }
        let mut state = self.state.borrow_mut();
        state.account_groups = groups;
        if let Some(open) = state.account.as_mut() {
            open.key = login.key();
            open.accounts = login.accounts();
            open.drawn = now;
        }
    }

    /// Signs the account of `place` in again, in a login terminal on its machine.
    fn sign_in(
        &self,
        anchor: &gtk::Widget,
        login: &crate::providers::Login,
        place: &crate::providers::Place,
    ) {
        let Some(ops) = self.machines.ops() else {
            return;
        };
        let (host_id, account_id) = (place.host_id.clone(), place.account.account_id.clone());
        let dialog = crate::providers::sign_in_dialog(login, place, move |on_event| {
            ops.log_in_account(host_id, account_id, on_event)
        });
        dialog.present(Some(anchor));
    }

    /// Asks, then removes the account of `place` from its machine; the daemon refuses while
    /// sessions there still use it, which is said.
    fn remove_account(&self, anchor: &gtk::Widget, place: &crate::providers::Place) {
        let Some(sender) = self.state.borrow().sender.clone() else {
            return;
        };
        let removal = crate::machines::account_removal(&place.account, &place.machine);
        let (host_id, account_id) = (place.host_id.clone(), place.account.account_id.clone());
        let page = self.page.clone();
        crate::destructive::confirm(anchor, &removal, move || {
            let reply = sender(
                host_id.clone(),
                CommandBody::RemoveAccount {
                    account_id: account_id.clone(),
                },
            );
            let page = page.clone();
            glib::spawn_future_local(async move {
                if let Err(err) = reply.await {
                    let alert = adw::AlertDialog::builder()
                        .heading("The account wasn’t removed")
                        .body(err)
                        .close_response("ok")
                        .build();
                    alert.add_response("ok", "OK");
                    alert.present(Some(&page));
                }
            });
        });
    }

    /// Makes the login of `key` fallback-only, or primary, on every machine you can change it
    /// on. A refusal draws the page again as the machines have it, and says why.
    fn set_fallback(&self, key: &crate::providers::LoginKey, fallback: bool) {
        let (machines, sender) = {
            let state = self.state.borrow();
            (state.all.clone(), state.sender.clone())
        };
        let (Some(login), Some(sender)) = (crate::providers::find(&machines, key), sender) else {
            return;
        };
        for place in login.editable().filter(|p| p.account.fallback != fallback) {
            let account = &place.account;
            let reply = sender(
                place.host_id.clone(),
                CommandBody::SetAccountSettings {
                    account_id: account.account_id.clone(),
                    label: account.label.clone(),
                    config_dir: account.config_dir.clone(),
                    fallback: Some(fallback),
                    endpoint: None,
                    key: None,
                    key_secret: None,
                },
            );
            let hub = self.clone();
            glib::spawn_future_local(async move {
                // Done, the machine's accounts come back with the change.
                if let Err(err) = reply.await {
                    if let Some(open) = hub.state.borrow_mut().account.as_mut() {
                        open.drawn.clear();
                    }
                    let machines = hub.state.borrow().all.clone();
                    hub.show_account(&machines);
                    let alert = adw::AlertDialog::builder()
                        .heading("That change didn’t go through")
                        .body(err)
                        .close_response("ok")
                        .build();
                    alert.add_response("ok", "OK");
                    alert.present(Some(&hub.page));
                }
            });
        }
    }

    /// Opens the machine's page.
    pub fn open(&self, host_id: &HostId) {
        let Some(machine) = self
            .state
            .borrow()
            .all
            .iter()
            .find(|m| &m.host_id == host_id)
            .cloned()
        else {
            return;
        };
        let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
        self.fill(&holder, &machine);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.add_css_class("machine-page");
        content.append(&holder);
        // From a login's page, the machine's opens over it, so Back returns to the login.
        let over_account =
            self.nav.visible_page().and_then(|p| p.tag()).as_deref() == Some("account");
        if !over_account {
            self.pop_to_root();
        }
        content.append(&self.sections.open(host_id));
        let view = adw::ToolbarView::new();
        view.add_top_bar(&adw::HeaderBar::new());
        view.set_content(Some(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .child(
                    &adw::Clamp::builder()
                        .maximum_size(920)
                        .child(&content)
                        .build(),
                )
                .build(),
        ));
        self.nav.push(
            &adw::NavigationPage::builder()
                .title(&machine.name)
                .tag("machine")
                .child(&view)
                .build(),
        );
        self.state.borrow_mut().open = Some((host_id.clone(), holder));
    }

    fn fill(&self, holder: &gtk::Box, machine: &Machine) {
        while let Some(child) = holder.first_child() {
            holder.remove(&child);
        }
        let all = self.state.borrow().all.clone();
        holder.append(&self.machines.card(machine, &all));
    }
}

#[cfg(test)]
mod tests {
    use herder_protocol::FleetHost;
    use serde_json::json;

    use super::*;
    use crate::lists::tests::machine;

    fn host(id: &str, online: bool) -> FleetHost {
        serde_json::from_value(json!({ "host_id": id, "host_name": id, "online": online, "last_seen": "2026-11-01T00:00:00Z" }))
            .expect("a host")
    }

    #[test]
    fn providers_lists_each_machines_own_accounts_and_not_its_proxy_to_the_hub() {
        let account = |id: &str, label: &str, proxy: bool| -> herder_protocol::Account {
            serde_json::from_value(json!({
                "account_id": id, "provider": "claude", "label": label, "usage": [],
                "email": "robin@example.com", "hub_proxy": proxy,
            }))
            .expect("an account")
        };
        let mut devbox = machine("devbox", "devbox", Vec::new());
        devbox.accounts = vec![account("a1", "work", false), account("a2", "hub", true)];
        let mut idle = machine("idle", "idle", Vec::new());
        idle.accounts = vec![account("a3", "hub", true)];
        let listed = provider_accounts(&[devbox, idle]);
        // Compared without printing them: they are logins.
        assert!(
            listed
                == [ProviderAccounts {
                    host_id: HostId::new("devbox"),
                    machine: "devbox".to_owned(),
                    accounts: vec![("work".to_owned(), "claude · robin@example.com".to_owned())],
                }],
            "devbox's own account alone, without the proxies"
        );
    }

    #[test]
    fn machines_hang_under_the_hub_they_sync_to() {
        let mut hub = machine("hub", "hub", Vec::new());
        hub.hosts = vec![host("devbox", true), host("laptop", true)];
        hub.addresses = vec!["192.168.1.4:7447".to_owned(), "100.80.1.2:7447".to_owned()];
        let devbox = machine("devbox", "devbox", Vec::new());
        let mut laptop = machine("laptop", "laptop", Vec::new());
        laptop.connection = ConnectionState::Disconnected {
            error: "asleep".to_owned(),
        };
        let studio = machine("studio", "Studio", Vec::new());
        let structure = Structure::new(&[studio, hub, laptop, devbox]);
        assert_eq!(structure.hubs.len(), 1);
        let hub = &structure.hubs[0];
        assert_eq!(hub.state, "Connected");
        assert_eq!(hub.reach, "Reachable over your VPN, at 100.80.1.2");
        assert_eq!(
            hub.keeps,
            "Keeps session copies, secrets and provider logins"
        );
        let names: Vec<_> = hub.machines.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, ["devbox", "laptop"]);
        // Its hub hears from the laptop: it is up, elsewhere.
        assert_eq!(hub.machines[1].reach, "On another network");
        assert_eq!(structure.others.len(), 1);
        assert_eq!(structure.others[0].name, "Studio");
    }

    /// With a hub, its route is the normal one: a machine whose own addresses fail reads
    /// "Through <hub>" on its way, and is flagged only when the hub route itself fails, saying
    /// why.
    #[test]
    fn a_machine_behind_its_hub_is_flagged_only_when_the_hub_route_fails() {
        let mut hub = machine("hub", "home-hub", Vec::new());
        hub.hosts = vec![host("laptop", true), host("studio", false)];
        let mut laptop = machine("laptop", "laptop", Vec::new());
        laptop.addresses = vec![
            "10.0.4.2:7447".to_owned(),
            "100.64.0.9:7447".to_owned(),
            "hub://hub".to_owned(),
        ];
        laptop.connection = ConnectionState::Disconnected {
            error: "10.0.4.2:7447: timed out; 100.64.0.9:7447: timed out".to_owned(),
        };
        let row = |machines: &[Machine]| {
            let structure = Structure::new(machines);
            let row = structure.hubs[0]
                .machines
                .iter()
                .find(|row| row.name == "laptop")
                .cloned()
                .expect("the laptop");
            (row.reach, row.dot)
        };
        let all = |hub: &Machine, laptop: &Machine| vec![hub.clone(), laptop.clone()];
        assert_eq!(
            row(&all(&hub, &laptop)),
            ("Through home-hub".to_owned(), "connecting")
        );
        let through = ThroughHub::of(&laptop, &all(&hub, &laptop)).expect("through the hub");
        assert_eq!(
            through.state().as_deref(),
            Some("Connecting through home-hub…")
        );
        assert_eq!(through.why(), None);

        // The hub route failing is what flags it, with the hub's reason.
        laptop.connection = ConnectionState::Disconnected {
            error: "10.0.4.2:7447: timed out; hub://hub: the host refused the relay".to_owned(),
        };
        assert_eq!(
            row(&all(&hub, &laptop)),
            (
                "home-hub can’t reach it: the host refused the relay".to_owned(),
                "hub-failed"
            )
        );
        // So does the hub out of reach; while it connects, the machine is on its way.
        hub.connection = ConnectionState::Connecting;
        assert_eq!(
            ThroughHub::of(&laptop, &all(&hub, &laptop)),
            Some(ThroughHub::Toward("home-hub".to_owned()))
        );
        hub.connection = ConnectionState::Disconnected {
            error: "refused".to_owned(),
        };
        assert_eq!(
            ThroughHub::of(&laptop, &all(&hub, &laptop)),
            Some(ThroughHub::Failed("Can’t reach home-hub".to_owned()))
        );
        // A machine its hub does not hear from is off, as without a hub.
        hub.connection = ConnectionState::Connected;
        let mut studio = machine("studio", "studio", Vec::new());
        studio.addresses = vec!["10.0.4.3:7447".to_owned(), "hub://hub".to_owned()];
        studio.connection = ConnectionState::Disconnected {
            error: "10.0.4.3:7447: timed out".to_owned(),
        };
        let structure = Structure::new(&[hub.clone(), studio]);
        assert_eq!(structure.hubs[0].machines[0].reach, "Offline");
        assert_eq!(structure.hubs[0].machines[0].dot, "away");
        // Connected, it reads the route it is on.
        laptop.connection = ConnectionState::Connected;
        laptop.address = Some("hub://hub".to_owned());
        assert_eq!(
            row(&all(&hub, &laptop)),
            ("Through home-hub".to_owned(), "connected")
        );
    }

    /// A hub saved twice, as under an old host id, is one row: the connected one.
    #[test]
    fn a_hub_saved_twice_is_one_row() {
        let mut hub = machine("hub", "hub · Hub", Vec::new());
        hub.hosts = vec![host("devbox", true)];
        hub.fingerprint = "AB12".to_owned();
        let mut old = hub.clone();
        old.host_id = HostId::new("hub-old");
        old.fingerprint = "ab12".to_owned();
        old.connection = ConnectionState::Disconnected {
            error: "gone".to_owned(),
        };
        let structure = Structure::new(&[old, hub, machine("devbox", "devbox", Vec::new())]);
        let ids: Vec<_> = structure.hubs.iter().map(|h| h.host_id.as_str()).collect();
        assert_eq!(ids, ["hub"]);
        assert_eq!(structure.hubs[0].machines.len(), 1);
    }

    /// A machine the hub lists that this device is not on gets a row to sign in to it,
    /// reached through the hub; one that has not said its certificate, and one signing in
    /// left that the hub lists too, do not.
    #[test]
    fn a_machine_the_hub_lists_that_this_device_is_not_on_has_a_row_to_sign_in() {
        let mut hub = machine("hub", "home · Hub", Vec::new());
        let mut coingate = host("coingate", true);
        coingate.fingerprint = Some("0c".repeat(32));
        coingate.addresses = vec!["10.9.0.2:7447".to_owned()];
        let mut devbox_host = host("devbox", true);
        devbox_host.fingerprint = Some("0d".repeat(32));
        hub.hosts = vec![coingate, devbox_host, host("new", true)];
        let mut devbox = machine("devbox", "devbox", Vec::new());
        devbox.fingerprint = "0d".repeat(32);
        let machines = [hub, devbox];
        let structure = Structure::new(&machines);
        let unsigned = &structure.hubs[0].unsigned;
        assert_eq!(unsigned.len(), 1, "{unsigned:?}");
        assert_eq!(unsigned[0].name.as_deref(), Some("coingate"));
        assert_eq!(unsigned[0].hosts, ["10.9.0.2:7447", "hub://hub"]);
        assert_eq!(unsigned[0].host_id, Some(HostId::new("coingate")));
        assert_eq!(unsigned[0].fingerprint, "0c".repeat(32));

        let lone = FleetMachine::at(vec!["10.0.4.5:7447".to_owned()], "05".repeat(32));
        let on = FleetMachine::at(vec!["10.0.4.3:7447".to_owned()], "0d".repeat(32));
        let kept = left(
            vec![unsigned[0].clone(), lone.clone(), on],
            &machines,
            &structure,
        );
        assert_eq!(kept, [lone]);
    }

    #[test]
    fn a_hubs_reach_is_its_furthest_address() {
        let mut hub = machine("hub", "hub", Vec::new());
        hub.hub = Some(
            serde_json::from_value(
                json!({ "sessions": 0, "events": 0, "storage_bytes": 0, "hosts": [] }),
            )
            .expect("a hub's status"),
        );
        assert_eq!(reachability(&hub), "Reachable on its network only");
        hub.addresses = vec![
            "10.0.0.2:7447".to_owned(),
            "wss://hub.example.com".to_owned(),
        ];
        assert_eq!(
            reachability(&hub),
            "Public address hub.example.com, not yet seen working from outside its network"
        );
        hub.address = Some("wss://hub.example.com".to_owned());
        assert_eq!(
            reachability(&hub),
            "Reachable from anywhere, at hub.example.com: connected through it now"
        );
    }
}
