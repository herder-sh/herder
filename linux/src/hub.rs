//! Hub, as the Mac app's: each hub with the machines that sync to it under it, then the
//! machines that sync to none; each hub's remote access; and a machine's page a click away.
//! **Add a Machine** signs this device in, as [`crate::machines`] does.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use herder_client_core::{ConnectionState, Machine, RouteKind, route_kind};
use herder_protocol::{
    CommandBody, CommandResult, DEFAULT_WIREGUARD_PORT, HostId, RemoteAccess, RemoteAccessSettings,
    Role, RouteState, RouteStatus, SessionStatus, WireGuardSettings,
};

use crate::lists;
use crate::machines::{MachineOps, Machines, RemoveAccount};
use crate::session_view::Sender;

/// Hub's structure: each hub with the machines that sync to it, then the machines that sync
/// to none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Structure {
    pub hubs: Vec<HubEntry>,
    /// The machines that sync to no hub.
    pub others: Vec<MachineRow>,
}

/// A hub: its name, this device's connection to it, how far it is reached and what it keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubEntry {
    pub host_id: HostId,
    pub name: String,
    pub owner: bool,
    pub connected: bool,
    /// "Hub · Connected".
    pub state: String,
    /// "Reachable on its network only".
    pub reach: String,
    /// "Keeps copies of 7 sessions, your secrets and provider logins".
    pub keeps: String,
    pub machines: Vec<MachineRow>,
}

/// A machine that runs sessions: its name, how this device reaches it, whether you are a
/// member there, and how many sessions run on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachineRow {
    pub host_id: HostId,
    pub name: String,
    pub reach: String,
    pub member: bool,
    pub running: usize,
}

/// Whether `machine` is a hub, which keeps its machines' sessions rather than running any.
pub fn is_hub(machine: &Machine) -> bool {
    !machine.hosts.is_empty() || machine.hub.is_some()
}

impl Structure {
    pub fn new(machines: &[Machine]) -> Self {
        let hubs: Vec<&Machine> = machines.iter().filter(|m| is_hub(m)).collect();
        // Only a hub connected here says who it hears from now.
        let heard: Vec<&HostId> = hubs
            .iter()
            .filter(|hub| hub.connection == ConnectionState::Connected)
            .flat_map(|hub| hub.hosts.iter().filter(|h| h.online).map(|h| &h.host_id))
            .collect();
        let mut rows: Vec<MachineRow> = machines
            .iter()
            .filter(|m| !is_hub(m))
            .map(|machine| MachineRow {
                host_id: machine.host_id.clone(),
                name: machine.name.clone(),
                reach: reach(machine, heard.contains(&&machine.host_id), machines),
                member: machine.role == Some(Role::Member),
                running: machine
                    .sessions
                    .iter()
                    .filter(|head| head.status == SessionStatus::Running)
                    .count(),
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
                    state: format!("Hub · {}", connection_word(&hub.connection)),
                    reach: reachability(hub),
                    keeps: keeps(hub.sessions.len()),
                    machines: taken,
                }
            })
            .collect();
        Self { hubs, others: rows }
    }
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

/// What carries a connection to `address`: "Local network", "Tailscale", "Through hub".
fn route_name(address: &str, machines: &[Machine]) -> String {
    match route_kind(address.to_owned()) {
        RouteKind::HomeNetwork => "Local network".to_owned(),
        RouteKind::OwnVpn { .. } => "Your VPN".to_owned(),
        RouteKind::Direct => "Internet".to_owned(),
        RouteKind::SystemVpn => "Tailscale".to_owned(),
        RouteKind::HubWireGuard => "Hub WireGuard".to_owned(),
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

/// "Reachable from anywhere, at hub.example.com": how far the hub reaches, through which
/// address. A public address says so only as far as it was seen working.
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
enum Remote {
    Asking,
    Answered(Box<RemoteAccess>),
    Failed(String),
}

/// Hub, with the machine pages it opens. Cheap to clone.
#[derive(Clone)]
pub struct HubPage {
    nav: adw::NavigationView,
    status: gtk::Label,
    page: adw::PreferencesPage,
    machines: Machines,
    state: Rc<RefCell<HubState>>,
}

/// What Hub draws: its structure, and each hub's remote access.
type Drawn = (Structure, Vec<(HostId, Option<Remote>)>);

#[derive(Default)]
struct HubState {
    all: Vec<Machine>,
    /// What the page draws, as last drawn.
    drawn: Option<Drawn>,
    groups: Vec<adw::PreferencesGroup>,
    sender: Option<Sender>,
    add: Option<Rc<dyn Fn()>>,
    /// Each connected hub's remote access, as last asked.
    remote: HashMap<HostId, Remote>,
    /// The machine whose page is open, and the box its card goes in.
    open: Option<(HostId, gtk::Box)>,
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
            .child(&{
                let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                content.append(&gtk::Image::from_icon_name("list-add-symbolic"));
                content.append(&gtk::Label::new(Some("Add a Machine")));
                content
            })
            .build();
        add.add_css_class("header-action");
        let header = adw::HeaderBar::builder().show_title(false).build();
        header.pack_start(&titles);
        header.pack_end(&add);
        let page = adw::PreferencesPage::new();
        let root = adw::ToolbarView::new();
        root.add_top_bar(&header);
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
            state: Rc::default(),
        };
        let adder = this.clone();
        add.connect_clicked(move |_| {
            let add = adder.state.borrow().add.clone();
            if let Some(add) = add {
                add();
            }
        });
        let shown = this.clone();
        this.nav.connect_map(move |_| shown.refresh());
        let closed = this.clone();
        this.nav.connect_popped(move |_, _| {
            closed.state.borrow_mut().open = None;
        });
        this
    }

    pub fn widget(&self) -> &adw::NavigationView {
        &self.nav
    }

    pub fn set_ops(&self, ops: Rc<dyn MachineOps>) {
        self.machines.set_ops(ops);
    }

    pub fn set_sender(&self, sender: Sender) {
        self.state.borrow_mut().sender = Some(sender);
        // Ask again through the new sender.
        self.state.borrow_mut().remote.clear();
        self.refresh();
    }

    /// What the header's Add a Machine does.
    pub fn set_add(&self, add: Rc<dyn Fn()>) {
        self.state.borrow_mut().add = Some(add);
    }

    pub fn set_remove_account(&self, remove: RemoveAccount) {
        self.machines.set_remove_account(remove);
    }

    pub fn add_machine(&self, parent: &impl IsA<gtk::Widget>, opened: &str) {
        self.machines.add_machine(parent, opened);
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
        // Hubs keep sessions rather than run them: the count is of the machines.
        let hosts: Vec<Machine> = machines.iter().filter(|m| !is_hub(m)).cloned().collect();
        self.status.set_label(&lists::fleet_status(&hosts));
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
        let structure = Structure::new(&machines);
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
        let remote: Vec<(HostId, Option<Remote>)> = {
            let state = self.state.borrow();
            structure
                .hubs
                .iter()
                .map(|hub| (hub.host_id.clone(), state.remote.get(&hub.host_id).cloned()))
                .collect()
        };
        let drawn = (structure, remote);
        if self.state.borrow().drawn.as_ref() == Some(&drawn) {
            return;
        }
        self.draw(&drawn.0);
        self.state.borrow_mut().drawn = Some(drawn);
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
                Err(err) => Remote::Failed(explain(&err)),
            };
            page.state.borrow_mut().remote.insert(host_id, remote);
            page.refresh();
        });
    }

    fn draw(&self, structure: &Structure) {
        let groups = std::mem::take(&mut self.state.borrow_mut().groups);
        for group in groups {
            self.page.remove(&group);
        }
        let mut groups = Vec::new();
        for (index, hub) in structure.hubs.iter().enumerate() {
            let group = adw::PreferencesGroup::new();
            if index == 0 {
                group.set_title("Hub and machines");
            }
            group.add(&self.hub_row(hub));
            for row in &hub.machines {
                let row = self.machine_row(row);
                row.add_css_class("under-hub");
                group.add(&row);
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
        let several = structure.hubs.len() > 1;
        for hub in &structure.hubs {
            groups.push(self.remote_group(hub, several));
        }
        for group in &groups {
            self.page.add(group);
        }
        self.state.borrow_mut().groups = groups;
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
        row.add_prefix(&gtk::Image::from_icon_name("network-workgroup-symbolic"));
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        let page = self.clone();
        let host_id = hub.host_id.clone();
        row.connect_activated(move |_| page.open(&host_id));
        row
    }

    fn machine_row(&self, machine: &MachineRow) -> adw::ActionRow {
        let subtitle = if machine.member {
            format!("{} · Member", machine.reach)
        } else {
            machine.reach.clone()
        };
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&machine.name))
            .subtitle(glib::markup_escape_text(&subtitle))
            .activatable(true)
            .build();
        let dot = gtk::Box::builder().valign(gtk::Align::Center).build();
        dot.add_css_class("dot");
        dot.add_css_class(match machine.reach.as_str() {
            "Offline" | "On another network" => "away",
            "Connecting…" => "connecting",
            _ => "connected",
        });
        row.add_prefix(&dot);
        if machine.running > 0 {
            let running = gtk::Label::new(Some(&format!("{} running", machine.running)));
            running.add_css_class("dim-label");
            row.add_suffix(&running);
        }
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        let page = self.clone();
        let host_id = machine.host_id.clone();
        row.connect_activated(move |_| page.open(&host_id));
        row
    }

    /// A hub's remote access: herder's WireGuard on it, which an owner turns on or off and
    /// this device uses or not, and what it runs in Cloudflare.
    fn remote_group(&self, hub: &HubEntry, several: bool) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::builder()
            .title(if several {
                format!("Remote access · {}", hub.name)
            } else {
                "Remote access".to_owned()
            })
            .build();
        let remote = self.state.borrow().remote.get(&hub.host_id).cloned();
        let access = match remote {
            None => {
                group.set_description(Some(&format!("Shows once {} is connected.", hub.name)));
                return group;
            }
            Some(Remote::Asking) => {
                group.set_description(Some(&format!("Asking {}…", hub.name)));
                return group;
            }
            Some(Remote::Failed(why)) => {
                group.set_description(Some(&why));
                return group;
            }
            Some(Remote::Answered(access)) => access,
        };
        let wireguard = adw::ActionRow::builder()
            .title("herder’s WireGuard on the hub")
            .subtitle(glib::markup_escape_text(&wireguard_line(
                &access, hub.owner,
            )))
            .subtitle_lines(0)
            .build();
        if hub.owner {
            let on = access.wireguard.is_some();
            let button = gtk::Button::builder()
                .label(if on { "Turn Off" } else { "Turn On…" })
                .valign(gtk::Align::Center)
                .build();
            if on {
                button.add_css_class("destructive-action");
            }
            let page = self.clone();
            let host_id = hub.host_id.clone();
            let settings = access.settings.clone().unwrap_or_default();
            button.connect_clicked(move |button| {
                if on {
                    let settings = RemoteAccessSettings {
                        wireguard: None,
                        ..settings.clone()
                    };
                    page.set_remote(&host_id, settings);
                } else {
                    page.turn_on(button, &host_id, &settings);
                }
            });
            wireguard.add_suffix(&button);
        }
        group.add(&wireguard);
        if let Some(offer) = &access.wireguard {
            let use_here = adw::SwitchRow::builder()
                .title("Use on this device")
                .active(offer.enrolled)
                .build();
            let page = self.clone();
            let host_id = hub.host_id.clone();
            use_here
                .connect_active_notify(move |row| page.use_wireguard(&host_id, row.is_active()));
            group.add(&use_here);
        }
        for (title, line) in [
            (
                "Cloudflare tunnel",
                route_line(access.tunnel.as_ref(), "Up at", hub.owner, TUNNEL_OFF),
            ),
            (
                "Cloudflare relay",
                route_line(access.relay.as_ref(), "Relaying at", hub.owner, RELAY_OFF),
            ),
        ] {
            group.add(
                &adw::ActionRow::builder()
                    .title(title)
                    .subtitle(glib::markup_escape_text(&line))
                    .subtitle_lines(0)
                    .build(),
            );
        }
        group
    }

    /// Asks for the WireGuard endpoint and port, then turns herder's WireGuard on the hub on.
    fn turn_on(&self, anchor: &gtk::Button, host_id: &HostId, settings: &RemoteAccessSettings) {
        let endpoint = gtk::Entry::builder()
            .placeholder_text(format!(
                "Your router’s public name and port, e.g. home.example.net:{DEFAULT_WIREGUARD_PORT}"
            ))
            .activates_default(true)
            .build();
        let port = gtk::Entry::builder()
            .placeholder_text(format!("UDP port on the hub, {DEFAULT_WIREGUARD_PORT}"))
            .build();
        let fields = gtk::Box::new(gtk::Orientation::Vertical, 6);
        fields.append(&endpoint);
        fields.append(&port);
        let dialog = adw::AlertDialog::builder()
            .heading("herder’s WireGuard on the hub")
            .body(
                "Forward that UDP port on your router to the hub. Only devices you paired get \
                 an answer; to anyone else the port looks closed.",
            )
            .extra_child(&fields)
            .default_response("on")
            .close_response("cancel")
            .build();
        dialog.add_responses(&[("cancel", "Cancel"), ("on", "Turn On")]);
        dialog.set_response_appearance("on", adw::ResponseAppearance::Suggested);
        let page = self.clone();
        let host_id = host_id.clone();
        let settings = settings.clone();
        dialog.connect_response(Some("on"), move |_, _| {
            let endpoint = endpoint.text().trim().to_owned();
            let port = port.text().trim().parse().unwrap_or(DEFAULT_WIREGUARD_PORT);
            if endpoint.is_empty() {
                return;
            }
            page.set_remote(
                &host_id,
                RemoteAccessSettings {
                    wireguard: Some(WireGuardSettings { port, endpoint }),
                    ..settings.clone()
                },
            );
        });
        dialog.present(Some(anchor));
    }

    fn set_remote(&self, host_id: &HostId, settings: RemoteAccessSettings) {
        self.ask(
            host_id,
            CommandBody::SetRemoteAccess {
                settings: Box::new(settings),
            },
        );
    }

    /// Enrolls this device with the hub's WireGuard, or drops it, then asks the hub again.
    fn use_wireguard(&self, host_id: &HostId, on: bool) {
        let Some(ops) = self.machines.ops() else {
            return;
        };
        let page = self.clone();
        let asked = host_id.clone();
        ops.set_hub_wireguard(
            host_id.clone(),
            on,
            Box::new(move |result| {
                if let Err(err) = result {
                    page.state
                        .borrow_mut()
                        .remote
                        .insert(asked.clone(), Remote::Failed(err));
                    page.refresh();
                } else {
                    page.ask(&asked, CommandBody::GetRemoteAccess);
                }
            }),
        );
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
        holder.add_css_class("machine-page");
        self.fill(&holder, &machine);
        let view = adw::ToolbarView::new();
        view.add_top_bar(&adw::HeaderBar::new());
        view.set_content(Some(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .child(
                    &adw::Clamp::builder()
                        .maximum_size(920)
                        .child(&holder)
                        .build(),
                )
                .build(),
        ));
        self.pop_to_root();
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
        holder.append(&self.machines.card(machine));
    }
}

const TUNNEL_OFF: &str =
    "Not set up. The hub creates and runs a Cloudflare Tunnel on a hostname of yours.";
const RELAY_OFF: &str = "Not set up. For no public IP and no domain: the hub deploys a relay to your Cloudflare account.";

/// The hub's WireGuard, in a line.
fn wireguard_line(access: &RemoteAccess, owner: bool) -> String {
    match &access.wireguard {
        None if owner => "Off. One UDP port forwarded to the hub, and every device of yours \
                          reaches every machine through it."
            .to_owned(),
        None => "Off. An owner of the hub turns it on.".to_owned(),
        Some(offer) if offer.enrolled => format!(
            "On, at {} · this device uses it away from home",
            offer.endpoint
        ),
        Some(offer) => format!("On, at {} · not used on this device", offer.endpoint),
    }
}

/// A route the hub runs in Cloudflare, in a line.
fn route_line(status: Option<&RouteStatus>, up: &str, owner: bool, off: &str) -> String {
    let Some(status) = status else {
        return if owner {
            off.to_owned()
        } else {
            "Not set up. An owner of the hub sets it up.".to_owned()
        };
    };
    let host = host(&status.url);
    match status.state {
        RouteState::Up => format!("{up} {host}"),
        RouteState::Failed => format!(
            "Failed: {}",
            status.error.as_deref().unwrap_or("Cloudflare refused it")
        ),
        RouteState::SettingUp => format!("Setting up {host}…"),
    }
}

/// Why a hub could not say what it offers, in a line.
fn explain(error: &str) -> String {
    if error.contains("unsupported") || error.contains("unknown variant") {
        "The hub’s herder is too old for this. Update it.".to_owned()
    } else {
        error.to_owned()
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
        assert_eq!(hub.state, "Hub · Connected");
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
