//! Remote access, as the Mac app's `RemoteAccessPage`: how the fleet is reached from outside
//! home in a line, which opens the hub's public address and each machine's routes to rank or
//! pin, then a tab per way in, each a card per route with its state, its facts and how to set
//! it up. Hub shows the same line as a card that opens the page. Forms the Mac shows inline
//! open as dialogs here, so the page redraws as machines change without losing what is typed.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use herder_client_core::{Machine, RouteChoice};
use herder_protocol::{
    CloudflareSettings, CommandBody, CommandResult, HostId, Role, SecretRef, SecretValue,
    Timestamp, WireGuardSettings,
};

use crate::hub::{Remote, is_hub};
use crate::machines::MachineOps;
use crate::remote::{
    self, DEFAULT_PORT, Interface, MachineRoutes, Options, Reach, Sightings, State, TOKEN_NAME,
    TOKEN_SET, Tunnel, headers_summary, joined, takes_headers,
};
use crate::session_view::Sender;

/// What the page and Hub's card read a hub's reach from, and remember between them: the names
/// looked up, and what was seen working from outside.
#[derive(Clone, Default)]
pub struct Reader {
    state: Rc<RefCell<ReaderState>>,
}

#[derive(Default)]
struct ReaderState {
    resolved: HashMap<String, Vec<String>>,
    looking_up: HashSet<String>,
    sightings: Sightings,
    /// Run when a name lookup comes back.
    changed: Option<Rc<dyn Fn()>>,
}

impl Reader {
    /// Keeps what is seen working in `sightings`, such as a file of the app's.
    pub fn set_sightings(&self, sightings: Sightings) {
        self.state.borrow_mut().sightings = sightings;
    }

    pub fn set_changed(&self, changed: Rc<dyn Fn()>) {
        self.state.borrow_mut().changed = Some(changed);
    }

    /// The fleet's reach through `hub`: what it said of its remote access, this device's
    /// WireGuard configs and interfaces, and what was seen before. Looks the hub's public
    /// name up the first time, and remembers what works now.
    pub fn reach(
        &self,
        machines: &[Machine],
        hub: Option<&HostId>,
        said: Option<&Remote>,
        ops: Option<&Rc<dyn MachineOps>>,
    ) -> Reach {
        let picked = hub.and_then(|hub| machines.iter().find(|m| &m.host_id == hub));
        let mut options = Options {
            hub: picked.map(|m| m.host_id.clone()),
            owner: picked.is_some_and(|m| m.role == Some(Role::Owner)),
            tunnels: ops
                .map(|ops| ops.wireguard_tunnels().iter().map(Tunnel::of).collect())
                .unwrap_or_default(),
            ..Options::default()
        };
        match said {
            Some(Remote::Answered(offer)) => options.read(offer),
            Some(Remote::Failed(why)) => options.problem = Some(why.clone()),
            _ => {}
        }
        let now = Timestamp::now();
        let reach = {
            let state = self.state.borrow();
            Reach::new(
                machines,
                hub,
                &state.resolved,
                &Interface::current(),
                &state.sightings,
                options,
                now,
            )
        };
        self.state
            .borrow_mut()
            .sightings
            .record(&reach.sightings, now);
        if let Some(name) = reach.hub.lookup() {
            self.look_up(name);
        }
        reach
    }

    fn look_up(&self, name: String) {
        {
            let mut state = self.state.borrow_mut();
            if state.resolved.contains_key(&name) || !state.looking_up.insert(name.clone()) {
                return;
            }
        }
        let reader = self.clone();
        gio::Resolver::default().lookup_by_name_async(
            &name.clone(),
            gio::Cancellable::NONE,
            move |found| {
                let addresses = found
                    .map(|found| found.iter().map(|ip| ip.to_str().to_string()).collect())
                    .unwrap_or_default();
                let changed = {
                    let mut state = reader.state.borrow_mut();
                    state.looking_up.remove(&name);
                    state.resolved.insert(name, addresses);
                    state.changed.clone()
                };
                if let Some(changed) = changed {
                    changed();
                }
            },
        );
    }
}

/// Sends a remote access command to a hub.
pub type Ask = Rc<dyn Fn(&HostId, CommandBody)>;
/// Uses herder's WireGuard on a hub on this device, or stops.
pub type UseWireGuard = Rc<dyn Fn(&HostId, bool)>;

/// What the page does, beyond the client: Hub asks its hubs and keeps their answers.
#[derive(Clone)]
pub struct Actions {
    pub ops: Option<Rc<dyn MachineOps>>,
    pub sender: Option<Sender>,
    /// Sends a remote access command to the hub, keeping its answer.
    pub ask: Ask,
    /// Uses herder's WireGuard on the hub on this device, or stops.
    pub use_wireguard: UseWireGuard,
    pub open_machine: Rc<dyn Fn(&HostId)>,
    /// Draws again after a change only this device knows of, such as a config imported.
    pub changed: Rc<dyn Fn()>,
}

/// "Remote access", or with several hubs "Remote access · draugelis".
pub fn title(machines: &[Machine], hub: Option<&HostId>) -> String {
    let hubs: Vec<&Machine> = machines.iter().filter(|m| is_hub(m)).collect();
    match hubs.iter().find(|m| Some(&m.host_id) == hub) {
        Some(named) if hubs.len() > 1 => format!("Remote access · {}", named.name),
        _ => "Remote access".to_owned(),
    }
}

/// A way in from outside home: the page's tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    OwnVpn,
    HubWireGuard,
    Cloudflare,
    Others,
}

impl Tab {
    const ALL: [Self; 4] = [
        Self::OwnVpn,
        Self::HubWireGuard,
        Self::Cloudflare,
        Self::Others,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::OwnVpn => "Your VPN",
            Self::HubWireGuard => "Hub WireGuard",
            Self::Cloudflare => "Cloudflare",
            Self::Others => "Tailscale & others",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::OwnVpn => "own-vpn",
            Self::HubWireGuard => "hub-wireguard",
            Self::Cloudflare => "cloudflare",
            Self::Others => "others",
        }
    }

    /// How the tab's way in stands: its best route.
    pub fn state(self, reach: &Reach) -> State {
        let options = &reach.options;
        match self {
            Self::OwnVpn => options.own_vpn_state(),
            Self::HubWireGuard => options.hub_wireguard_state(),
            Self::Cloudflare => State::best(&[
                options.tunnel_state(),
                options.relay_state(),
                reach.front_door_state(),
            ]),
            Self::Others => State::best(&[
                reach.tailscale_state,
                reach.router_state,
                reach.direct_state(),
            ]),
        }
    }

    /// The tab the page opens on: the first way in that works, else the first set up, else
    /// Your VPN.
    pub fn first(reach: &Reach) -> Self {
        Self::ALL
            .into_iter()
            .find(|tab| tab.state(reach) == State::Working)
            .or_else(|| {
                Self::ALL
                    .into_iter()
                    .find(|tab| matches!(tab.state(reach), State::Unseen | State::Idle))
            })
            .unwrap_or(Self::OwnVpn)
    }
}

/// One way to set a route up: its name and a few numbered steps, in Markdown.
pub struct SetupOption {
    pub title: &'static str,
    pub steps: Vec<String>,
}

const NEEDS_HUB: &str =
    "Needs a hub. A hub keeps session copies and relays to every machine that syncs to it.";

const FOOTNOTE: &str = "Every connection is end-to-end encrypted to the machine, whatever carries \
                        it. None of these is required: use any, or none.";

fn first_a_hub() -> SetupOption {
    SetupOption {
        title: "First, a hub",
        steps: vec![
            "Add one with **Add a Machine › Kubernetes**, or turn a machine that is always on \
             into one."
                .to_owned(),
        ],
    }
}

/// "**Public addresses** on herder-hub-0’s page".
fn addresses_on(reach: &Reach) -> String {
    format!(
        "**Public addresses** on {}’s page",
        reach.hub.name.as_deref().unwrap_or("the hub")
    )
}

fn own_vpn_steps(reach: &Reach) -> Vec<SetupOption> {
    let subnets = if reach.home_subnets.is_empty() {
        String::new()
    } else {
        format!(" (`{}`)", reach.home_subnets.join(", "))
    };
    vec![SetupOption {
        title: "Import your WireGuard server’s config",
        steps: vec![
            "On your WireGuard server, add a client for this device: on a UniFi gateway, \
             **Settings › VPN › VPN Server**; on any other, the peer config it exports."
                .to_owned(),
            "Click **Import a WireGuard Config…**, then **Choose File…** for its `.conf`, or \
             paste the config’s text."
                .to_owned(),
            format!(
                "That’s all: when your machines’ home addresses{subnets} don’t answer directly, \
                 herder reaches them through it. Only herder’s connections use it, so another \
                 VPN here stays on."
            ),
        ],
    }]
}

fn hub_wireguard_steps(reach: &Reach) -> Vec<SetupOption> {
    let name = reach.hub.name.as_deref().unwrap_or("the hub");
    let port = reach.options.wireguard_port.unwrap_or(DEFAULT_PORT);
    vec![SetupOption {
        title: "Turn it on",
        steps: vec![
            "An owner enters your router’s public name or IP (a dynamic DNS name is fine) and \
             the port, then **Turn On**."
                .to_owned(),
            format!(
                "On your router, forward UDP port `{port}` to {name}. A hub in Kubernetes has it \
                 on its Service already."
            ),
            "On each device, turn on **Use on this device**.".to_owned(),
        ],
    }]
}

fn cloudflare_steps(reach: &Reach) -> Vec<SetupOption> {
    let name = reach.hub.name.as_deref().unwrap_or("the hub");
    vec![
        SetupOption {
            title: "Set up by the hub",
            steps: vec![
                "In Cloudflare, **My Profile › API Tokens**, create a token with Workers \
                 Scripts, Cloudflare Tunnel and DNS edit."
                    .to_owned(),
                "**Set Up…** above with your account ID and the token. Give a hostname on your \
                 zone for a tunnel, or turn on **Relay** for no public IP and no domain."
                    .to_owned(),
                "Every device picks the new address up when it next connects.".to_owned(),
            ],
        },
        SetupOption {
            title: "Or run your own Cloudflare Tunnel",
            steps: vec![
                format!(
                    "Give {name} a tunnel listener: `tunnel = \"127.0.0.1:7448\"` in its \
                     `daemon.toml`, then restart it."
                ),
                "Run `cloudflared tunnel create hub` and `cloudflared tunnel route dns hub \
                 hub.example.com`, its ingress pointed at `http://127.0.0.1:7448`."
                    .to_owned(),
                format!(
                    "Add `https://hub.example.com` under {}.",
                    addresses_on(reach)
                ),
            ],
        },
    ]
}

fn front_door_steps(reach: &Reach) -> Vec<SetupOption> {
    let host = reach
        .hub
        .address
        .as_deref()
        .filter(|address| takes_headers(address))
        .map_or("hub.example.com".to_owned(), remote::host_of);
    vec![SetupOption {
        title: "Cloudflare Access",
        steps: vec![
            format!(
                "In Zero Trust, **Access › Applications › Add an application › Self-hosted**, \
                 for `{host}`."
            ),
            "Add a policy that **Allow**s the people who may sign in: their emails, a domain or \
             a group."
                .to_owned(),
            "On each device, **Sign In…** shows here once the login asks for it.".to_owned(),
        ],
    }]
}

fn tailscale_steps() -> Vec<SetupOption> {
    vec![SetupOption {
        title: "Tailscale",
        steps: vec![
            "Install Tailscale on each machine and on this device, signed in to the same \
             tailnet."
                .to_owned(),
            "A machine that listens on every interface lists its Tailscale address by itself. \
             Otherwise add `name.tailnet.ts.net:7447` under its addresses."
                .to_owned(),
        ],
    }]
}

fn direct_steps(reach: &Reach) -> Vec<SetupOption> {
    let name = reach.hub.name.as_deref().unwrap_or("the hub");
    let mut options = vec![
        SetupOption {
            title: "Port forward",
            steps: vec![
                format!(
                    "On your router, forward a TCP port to {name}’s port: 7448 for a hub \
                     `herder hub install` set up."
                ),
                format!(
                    "Give it a fixed public IP or a dynamic DNS name, and add it as \
                     `home.example.net:7448` under {}.",
                    addresses_on(reach)
                ),
            ],
        },
        SetupOption {
            title: "Reverse proxy",
            steps: vec![
                format!(
                    "Pass TCP through to {name} without ending TLS (an nginx `stream` block, \
                     HAProxy in `mode tcp`, a LoadBalancer Service)."
                ),
                format!("Add the proxy’s `host:port` under {}.", addresses_on(reach)),
            ],
        },
    ];
    if reach.hub.name.is_none() {
        options.insert(0, first_a_hub());
    }
    options
}

/// A step's Markdown as Pango markup: `**bold**` and `` `code` ``.
pub fn markup(step: &str) -> String {
    let escaped = glib::markup_escape_text(step).to_string();
    let mut out = String::new();
    let (mut bold, mut code) = (false, false);
    let mut rest = escaped.as_str();
    while !rest.is_empty() {
        if !code && let Some(after) = rest.strip_prefix("**") {
            out.push_str(if bold { "</b>" } else { "<b>" });
            bold = !bold;
            rest = after;
        } else if let Some(after) = rest.strip_prefix('`') {
            out.push_str(if code { "</tt>" } else { "<tt>" });
            code = !code;
            rest = after;
        } else {
            let mut chars = rest.chars();
            if let Some(c) = chars.next() {
                out.push(c);
            }
            rest = chars.as_str();
        }
    }
    out
}

/// A route's state as a small mark: a green dot when it works, a dashed ring when set up and
/// unseen, a ring when not set up, a grey dot when idle, an amber triangle only when it
/// cannot work. Never red: a route not set up is a choice.
pub fn mark(state: State) -> gtk::Widget {
    if state == State::WontWork {
        let image = gtk::Image::from_icon_name("dialog-warning-symbolic");
        image.set_pixel_size(10);
        image.add_css_class("state-attention");
        image.set_valign(gtk::Align::Center);
        return image.upcast();
    }
    let dot = gtk::Box::builder()
        .valign(gtk::Align::Center)
        .halign(gtk::Align::Center)
        .build();
    dot.add_css_class("route-mark");
    dot.add_css_class(state.class());
    dot.upcast()
}

/// A route's symbol on a tile, tinted green when it works, amber when it won't.
fn tile(icon: &str, state: State) -> gtk::Image {
    let image = gtk::Image::from_icon_name(icon);
    image.add_css_class("route-tile");
    image.add_css_class(state.class());
    image.set_valign(gtk::Align::Start);
    image
}

fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .build();
    for class in classes {
        label.add_css_class(class);
    }
    label
}

/// A label kept on one line: a value beside a title, a step's number.
fn unwrapped(text: &str, classes: &[&str]) -> gtk::Label {
    let label = label(text, classes);
    label.set_wrap(false);
    label
}

/// A row holding `child`, inside a group's list.
fn row(child: &impl IsA<gtk::Widget>) -> adw::PreferencesRow {
    let row = adw::PreferencesRow::builder()
        .activatable(false)
        .child(child)
        .build();
    row.add_css_class("route-row");
    row
}

/// A label and its value: an ActionRow with the value at its end.
fn fact(title: &str, value: &str, mono: bool) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(title))
        .build();
    let value = gtk::Label::builder()
        .label(value)
        .xalign(1.0)
        .justify(gtk::Justification::Right)
        .selectable(true)
        .build();
    if mono {
        value.add_css_class("mono");
    }
    row.add_suffix(&value);
    row
}

fn error_row(error: &str) -> adw::PreferencesRow {
    row(&label(error, &["error", "caption"]))
}

/// Hub's Remote access card: the hub's reach in a line, each route's mark under it; named,
/// the hub's name leads. It opens the page.
pub fn card(reach: &Reach, named: bool, open: Rc<dyn Fn()>) -> adw::PreferencesRow {
    let line = if named {
        format!(
            "{} · {}",
            reach.hub.name.as_deref().unwrap_or("Hub"),
            reach.summary()
        )
    } else {
        reach.summary()
    };
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    content.add_css_class("route-header");
    let icon = tile("web-browser-symbolic", reach.overall());
    icon.set_valign(gtk::Align::Center);
    content.append(&icon);
    let text = gtk::Box::new(gtk::Orientation::Vertical, 4);
    text.set_hexpand(true);
    text.append(&label(&line, &["heading"]));
    let routes = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    for (name, state) in reach.routes() {
        let route = gtk::Box::new(gtk::Orientation::Horizontal, 5);
        route.append(&mark(state));
        route.append(&label(name, &["caption", "dim-label"]));
        routes.append(&route);
    }
    text.append(&routes);
    content.append(&text);
    let chevron = gtk::Image::from_icon_name("go-next-symbolic");
    chevron.set_valign(gtk::Align::Center);
    content.append(&chevron);
    let row = adw::PreferencesRow::builder()
        .activatable(true)
        .child(&content)
        .title(format!("Remote access, {line}"))
        .build();
    row.add_css_class("remote-card");
    // Clicked, and by the keyboard.
    let click = gtk::GestureClick::new();
    {
        let open = Rc::clone(&open);
        click.connect_released(move |_, _, _, _| open());
    }
    row.add_controller(click);
    row.connect_activate(move |_| open());
    row
}

/// The open page: its hub and what it shows, kept across redraws.
// screen: remote-access
#[derive(Clone)]
pub struct RemotePage {
    root: gtk::Box,
    state: Rc<RefCell<PageState>>,
}

struct PageState {
    hub: Option<HostId>,
    reader: Reader,
    actions: Actions,
    machines: Vec<Machine>,
    said: Option<Remote>,
    /// What is drawn, as a key of its inputs.
    drawn: Option<String>,
    tab: Option<Tab>,
    summary_open: bool,
    machine_open: Option<HostId>,
    /// Each card's How to set it up, by its title, once opened or closed.
    steps_open: HashMap<String, bool>,
    /// Each card's last error, by its title.
    errors: HashMap<&'static str, String>,
    /// The config Try It Now is reconnecting through.
    trying: Option<String>,
    signing_in: bool,
}

impl RemotePage {
    /// The page for `hub`; `None` with no hub.
    pub fn new(hub: Option<HostId>, reader: Reader, actions: Actions) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 24);
        root.add_css_class("remote-access");
        Self {
            root,
            state: Rc::new(RefCell::new(PageState {
                hub,
                reader,
                actions,
                machines: Vec::new(),
                said: None,
                drawn: None,
                tab: None,
                summary_open: false,
                machine_open: None,
                steps_open: HashMap::new(),
                errors: HashMap::new(),
                trying: None,
                signing_in: false,
            })),
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    pub fn hub(&self) -> Option<HostId> {
        self.state.borrow().hub.clone()
    }

    /// Takes the machines and what the hub said, redrawing when what is drawn changed.
    pub fn show(&self, machines: &[Machine], said: Option<&Remote>) {
        {
            let mut state = self.state.borrow_mut();
            state.machines = machines.to_vec();
            state.said = said.cloned();
        }
        self.redraw(false);
    }

    fn redraw(&self, force: bool) {
        let (reach, routes) = {
            let state = self.state.borrow();
            let reach = state.reader.reach(
                &state.machines,
                state.hub.as_ref(),
                state.said.as_ref(),
                state.actions.ops.as_ref(),
            );
            let routes: Vec<MachineRoutes> = state
                .machines
                .iter()
                .map(|m| MachineRoutes::new(m, &state.machines))
                .collect();
            (reach, routes)
        };
        let key = {
            let state = self.state.borrow();
            let mut seen = reach.clone();
            seen.now = Timestamp::UNIX_EPOCH;
            format!(
                "{seen:?} {routes:?} {:?} {:?} {}",
                state.errors, state.trying, state.signing_in
            )
        };
        if !force && self.state.borrow().drawn.as_ref() == Some(&key) {
            return;
        }
        self.state.borrow_mut().drawn = Some(key);
        while let Some(child) = self.root.first_child() {
            self.root.remove(&child);
        }
        self.root.append(&self.summary(&reach, &routes));
        self.root.append(&self.tabs(&reach));
        self.root
            .append(&label(FOOTNOTE, &["caption", "dim-label"]));
    }

    fn set_error(&self, card: &'static str, error: Option<String>) {
        {
            let mut state = self.state.borrow_mut();
            match error {
                Some(error) => state.errors.insert(card, error),
                None => state.errors.remove(card),
            };
        }
        self.redraw(false);
    }

    fn error(&self, card: &str) -> Option<String> {
        self.state.borrow().errors.get(card).cloned()
    }

    fn actions(&self) -> Actions {
        self.state.borrow().actions.clone()
    }

    /// How the fleet is reached now, in a line, and every machine's route in another; open,
    /// the hub's public address and each machine's routes, to rank or pin.
    fn summary(&self, reach: &Reach, routes: &[MachineRoutes]) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::new();
        let summary = adw::ExpanderRow::builder()
            .title(glib::markup_escape_text(&reach.summary()))
            .subtitle(glib::markup_escape_text(&MachineRoutes::summary(routes)))
            .subtitle_lines(0)
            .title_lines(0)
            .expanded(self.state.borrow().summary_open)
            .build();
        summary.add_css_class("remote-summary");
        summary.add_prefix(&tile("web-browser-symbolic", reach.overall()));
        let hub = &reach.hub;
        if let (Some(host_id), Some(name)) = (&hub.host_id, &hub.name) {
            summary.add_row(&fact(
                "Public address",
                hub.host().as_deref().unwrap_or("None, which is fine"),
                hub.host().is_some(),
            ));
            if hub.address.is_some() {
                summary.add_row(&fact("Checked", &reach.checked(), false));
            }
            if hub.address.as_deref().is_some_and(takes_headers) {
                summary.add_row(&fact(
                    "Proxy headers",
                    headers_summary(&hub.front_door)
                        .as_deref()
                        .unwrap_or("None, which is fine"),
                    false,
                ));
            }
            if !hub.relays.is_empty() {
                summary.add_row(&fact("Relays to", &joined(&hub.relays), false));
            }
            let open = adw::ActionRow::builder()
                .subtitle(glib::markup_escape_text(&format!(
                    "Public addresses and proxy headers are set on {name}’s page."
                )))
                .subtitle_lines(0)
                .build();
            let button = gtk::Button::builder()
                .label(format!("Open {name}"))
                .valign(gtk::Align::Center)
                .build();
            let actions = self.actions();
            let host_id = host_id.clone();
            button.connect_clicked(move |_| (actions.open_machine)(&host_id));
            open.add_suffix(&button);
            summary.add_row(&open);
        }
        let page = self.clone();
        summary.connect_expanded_notify(move |row| {
            page.state.borrow_mut().summary_open = row.is_expanded();
        });
        group.add(&summary);
        for machine in routes {
            let row = self.machine_routes(machine);
            summary
                .bind_property("expanded", &row, "visible")
                .sync_create()
                .build();
            group.add(&row);
        }
        group
    }

    /// A machine's row: its route in use and round trip; open, its routes in the order they
    /// are tried, each to pin, disable or move.
    fn machine_routes(&self, machine: &MachineRoutes) -> adw::ExpanderRow {
        let row = adw::ExpanderRow::builder()
            .title(glib::markup_escape_text(&machine.name))
            .expanded(self.state.borrow().machine_open.as_ref() == Some(&machine.host_id))
            .build();
        row.add_css_class("machine-routes");
        row.add_prefix(&mark(if machine.route.is_some() {
            State::Working
        } else {
            State::NotSetUp
        }));
        let line = label(&machine.line(), &["dim-label", "numeric"]);
        line.set_wrap(false);
        line.set_ellipsize(gtk::pango::EllipsizeMode::End);
        row.add_suffix(&line);
        let addresses: Vec<String> = machine.entries.iter().map(|e| e.address.clone()).collect();
        for (index, entry) in machine.entries.iter().enumerate() {
            let route = adw::ActionRow::builder()
                .title(glib::markup_escape_text(&entry.name))
                .subtitle(glib::markup_escape_text(&entry.address))
                .build();
            route.add_css_class("route-entry");
            if entry.choice == RouteChoice::Disabled {
                route.add_css_class("dim-label");
            }
            let number = unwrapped(&(index + 1).to_string(), &["dim-label", "numeric"]);
            route.add_prefix(&number);
            if entry.in_use {
                route.add_suffix(&label("In use", &["success", "caption"]));
            }
            route.add_suffix(&self.route_menu(machine, &addresses, index, entry.choice));
            row.add_row(&route);
        }
        row.add_row(&row_caption(
            "Routes are tried in this order when a connection starts, after a drop or a \
             network change; never moved mid-use.",
        ));
        if let Some(error) = self.error("routes") {
            row.add_row(&error_row(&error));
        }
        let page = self.clone();
        let host_id = machine.host_id.clone();
        row.connect_expanded_notify(move |row| {
            let mut state = page.state.borrow_mut();
            if row.is_expanded() {
                state.machine_open = Some(host_id.clone());
            } else if state.machine_open.as_ref() == Some(&host_id) {
                state.machine_open = None;
            }
        });
        row
    }

    /// A route's choice: In the race, Only this route or Never, then Try Earlier and Try
    /// Later.
    fn route_menu(
        &self,
        machine: &MachineRoutes,
        addresses: &[String],
        index: usize,
        choice: RouteChoice,
    ) -> gtk::MenuButton {
        let group = gio::SimpleActionGroup::new();
        let now = match choice {
            RouteChoice::Auto => "auto",
            RouteChoice::Pinned => "pinned",
            RouteChoice::Disabled => "disabled",
        };
        let pick = gio::SimpleAction::new_stateful(
            "choice",
            Some(glib::VariantTy::STRING),
            &now.to_variant(),
        );
        {
            let page = self.clone();
            let (host_id, address) = (machine.host_id.clone(), addresses[index].clone());
            pick.connect_activate(move |_, picked| {
                let choice = match picked.and_then(|p| p.get::<String>()).as_deref() {
                    Some("pinned") => RouteChoice::Pinned,
                    Some("disabled") => RouteChoice::Disabled,
                    _ => RouteChoice::Auto,
                };
                let Some(ops) = page.actions().ops else {
                    return;
                };
                let result = ops.set_route(host_id.clone(), address.clone(), choice);
                page.set_error("routes", result.err());
            });
        }
        group.add_action(&pick);
        for (name, by) in [("earlier", -1isize), ("later", 1)] {
            let action = gio::SimpleAction::new(name, None);
            action.set_enabled(if by < 0 {
                index > 0
            } else {
                index + 1 < addresses.len()
            });
            let page = self.clone();
            let host_id = machine.host_id.clone();
            let moved = remote::moving(addresses, index, by);
            action.connect_activate(move |_, _| {
                let Some(ops) = page.actions().ops else {
                    return;
                };
                let result = ops.set_addresses(host_id.clone(), moved.clone());
                page.set_error("routes", result.err());
            });
            group.add_action(&action);
        }
        let menu = gio::Menu::new();
        let choices = gio::Menu::new();
        for (title, value) in [
            ("In the race", "auto"),
            ("Only this route", "pinned"),
            ("Never", "disabled"),
        ] {
            choices.append(Some(title), Some(&format!("route.choice::{value}")));
        }
        menu.append_section(None, &choices);
        let moves = gio::Menu::new();
        moves.append(Some("Try Earlier"), Some("route.earlier"));
        moves.append(Some("Try Later"), Some("route.later"));
        menu.append_section(None, &moves);
        let button = gtk::MenuButton::builder()
            .label(match choice {
                RouteChoice::Auto => "Auto",
                RouteChoice::Pinned => "Only this",
                RouteChoice::Disabled => "Never",
            })
            .menu_model(&menu)
            .valign(gtk::Align::Center)
            .tooltip_text("How this route is used")
            .build();
        button.add_css_class("flat");
        button.insert_action_group("route", Some(&group));
        button
    }

    /// The tabs, as a switcher over a stack.
    fn tabs(&self, reach: &Reach) -> gtk::Box {
        let stack = gtk::Stack::builder()
            .vhomogeneous(false)
            .hhomogeneous(false)
            .transition_type(gtk::StackTransitionType::Crossfade)
            .build();
        for tab in Tab::ALL {
            let content = gtk::Box::new(gtk::Orientation::Vertical, 24);
            match tab {
                Tab::OwnVpn => content.append(&self.own_vpn(reach)),
                Tab::HubWireGuard => content.append(&self.hub_wireguard(reach)),
                Tab::Cloudflare => {
                    content.append(&self.cloudflare(reach));
                    content.append(&self.front_door(reach));
                }
                Tab::Others => {
                    content.append(&label(
                        "These carry herder by themselves once they reach your machines: \
                         nothing to set up here.",
                        &["dim-label"],
                    ));
                    for card in self.others(reach) {
                        content.append(&card);
                    }
                }
            }
            stack.add_titled(&content, Some(tab.name()), tab.title());
        }
        let tab = *self
            .state
            .borrow_mut()
            .tab
            .get_or_insert_with(|| Tab::first(reach));
        stack.set_visible_child_name(tab.name());
        let page = self.clone();
        stack.connect_visible_child_name_notify(move |stack| {
            let shown = stack.visible_child_name();
            if let Some(tab) = Tab::ALL
                .into_iter()
                .find(|tab| shown.as_deref() == Some(tab.name()))
            {
                page.state.borrow_mut().tab = Some(tab);
            }
        });
        let switcher = gtk::StackSwitcher::builder()
            .stack(&stack)
            .halign(gtk::Align::Start)
            .build();
        switcher.add_css_class("remote-tabs");
        let tabs = gtk::Box::new(gtk::Orientation::Vertical, 18);
        tabs.append(&switcher);
        tabs.append(&stack);
        tabs
    }

    /// A route's card: its name over a group with its tile, state and line, its facts, and
    /// How to set it up when it has steps, open while the route does not work yet unless
    /// told not to.
    #[allow(clippy::too_many_arguments)] // The Mac's RouteCard's own fields, one by one.
    fn route_card(
        &self,
        title: &str,
        icon: &str,
        state: State,
        line: &str,
        options: Vec<SetupOption>,
        opens_steps: bool,
        facts: Vec<adw::PreferencesRow>,
    ) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::builder()
            .title(glib::markup_escape_text(title))
            .build();
        group.add_css_class("route-card");
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        header.add_css_class("route-header");
        header.append(&tile(icon, state));
        let text = gtk::Box::new(gtk::Orientation::Vertical, 4);
        text.set_hexpand(true);
        let said = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        said.append(&mark(state));
        said.append(&label(state.label(), &["caption-heading", "dim-label"]));
        text.append(&said);
        text.append(&label(line, &[]));
        header.append(&text);
        group.add(&row(&header));
        for fact in facts {
            group.add(&fact);
        }
        if !options.is_empty() {
            let open = self
                .state
                .borrow()
                .steps_open
                .get(title)
                .copied()
                .unwrap_or(opens_steps && state != State::Working);
            let steps = adw::ExpanderRow::builder()
                .title("How to set it up")
                .expanded(open)
                .build();
            steps.add_css_class("setup-steps");
            for option in &options {
                steps.add_row(&steps_row(option));
            }
            let page = self.clone();
            let title = title.to_owned();
            steps.connect_expanded_notify(move |row| {
                page.state
                    .borrow_mut()
                    .steps_open
                    .insert(title.clone(), row.is_expanded());
            });
            group.add(&steps);
        }
        group
    }

    // The tabs.

    fn own_vpn(&self, reach: &Reach) -> adw::PreferencesGroup {
        let options = &reach.options;
        let mut facts = Vec::new();
        for tunnel in options.imported() {
            facts.push(self.tunnel_row(reach, tunnel).upcast());
        }
        let imported = !options.imported().is_empty();
        let import = gtk::Button::builder()
            .label(if imported {
                "Import Another…"
            } else {
                "Import a WireGuard Config…"
            })
            .halign(gtk::Align::Start)
            .build();
        if !imported {
            import.add_css_class("suggested-action");
        }
        let page = self.clone();
        import.connect_clicked(move |button| page.import_config(button));
        facts.push(row(&import));
        if let Some(error) = self.error("own-vpn") {
            facts.push(error_row(&error));
        }
        self.route_card(
            "WireGuard configs",
            "dialog-password-symbolic",
            options.own_vpn_state(),
            &options.own_vpn_line(),
            own_vpn_steps(reach),
            true,
            facts,
        )
    }

    /// An imported config's row: its mark, name, status, endpoint, Try It Now while a
    /// machine it reaches is connected over another route, and Remove.
    fn tunnel_row(&self, reach: &Reach, tunnel: &Tunnel) -> adw::ActionRow {
        let working = tunnel.up
            || reach
                .tunnel_uses
                .get(&tunnel.id)
                .is_some_and(|uses| uses.iter().any(|u| u.carried));
        let status = reach.status(tunnel);
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&tunnel.name))
            .subtitle(format!(
                "{}\n<tt>{} · {}</tt>",
                glib::markup_escape_text(&status),
                glib::markup_escape_text(&tunnel.endpoint),
                glib::markup_escape_text(&tunnel.reaches()),
            ))
            .subtitle_lines(0)
            .build();
        row.add_prefix(&mark(if working { State::Working } else { State::Idle }));
        if let Some(used) = reach.tryable(tunnel) {
            let trying = self.state.borrow().trying.clone();
            let button = gtk::Button::builder()
                .label(if trying.as_ref() == Some(&tunnel.id) {
                    "Trying…"
                } else {
                    "Try It Now"
                })
                .sensitive(trying.is_none())
                .valign(gtk::Align::Center)
                .build();
            let page = self.clone();
            let id = tunnel.id.clone();
            button.connect_clicked(move |_| page.try_now(&id, &used.host_id, &used.address));
            row.add_suffix(&button);
        }
        let remove = gtk::Button::builder()
            .label("Remove")
            .valign(gtk::Align::Center)
            .build();
        remove.add_css_class("flat");
        let page = self.clone();
        let id = tunnel.id.clone();
        remove.connect_clicked(move |_| {
            let Some(ops) = page.actions().ops else {
                return;
            };
            let result = ops.remove_wireguard(id.clone());
            page.set_error("own-vpn", result.err());
            (page.actions().changed)();
        });
        row.add_suffix(&remove);
        row
    }

    fn try_now(&self, id: &str, host_id: &HostId, address: &str) {
        let Some(ops) = self.actions().ops else {
            return;
        };
        self.state.borrow_mut().trying = Some(id.to_owned());
        self.redraw(false);
        let page = self.clone();
        ops.connect_through(
            host_id.clone(),
            address.to_owned(),
            Box::new(move |result| {
                page.state.borrow_mut().trying = None;
                page.set_error("own-vpn", result.err());
                (page.actions().changed)();
            }),
        );
    }

    /// The form that imports a config: its name and text, from a file or pasted.
    fn import_config(&self, anchor: &gtk::Button) {
        let name = adw::EntryRow::builder()
            .title("Name, e.g. Home router")
            .build();
        let names = adw::PreferencesGroup::new();
        names.add(&name);
        let text = gtk::TextView::builder()
            .monospace(true)
            .wrap_mode(gtk::WrapMode::WordChar)
            .top_margin(8)
            .bottom_margin(8)
            .left_margin(8)
            .right_margin(8)
            .build();
        text.add_css_class("card");
        text.set_size_request(-1, 160);
        text.update_property(&[gtk::accessible::Property::Placeholder(
            "[Interface]\nPrivateKey = …\n\n[Peer]\nEndpoint = …",
        )]);
        let config = adw::PreferencesGroup::builder()
            .title("Config")
            .description(
                "The config’s private key stays on this device. herder carries only its own \
                 connections through it, so another VPN here stays on.",
            )
            .build();
        let choose = gtk::Button::builder().label("Choose File…").build();
        choose.add_css_class("flat");
        config.set_header_suffix(Some(&choose));
        config.add(&text);
        let message = label("", &["error"]);
        message.set_visible(false);
        config.add(&message);
        let import = gtk::Button::builder()
            .label("Import")
            .sensitive(false)
            .build();
        import.add_css_class("suggested-action");
        {
            let import = import.clone();
            text.buffer().connect_changed(move |buffer| {
                let typed = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
                import.set_sensitive(!typed.trim().is_empty());
            });
        }
        {
            let (buffer, name) = (text.buffer(), name.clone());
            choose.connect_clicked(move |choose| {
                let dialog = gtk::FileDialog::builder()
                    .title("Choose a WireGuard Config")
                    .build();
                let (buffer, name) = (buffer.clone(), name.clone());
                let window = choose.root().and_downcast::<gtk::Window>();
                dialog.open(window.as_ref(), gio::Cancellable::NONE, move |picked| {
                    let Ok(file) = picked else {
                        return;
                    };
                    if let Ok((bytes, _)) = file.load_contents(gio::Cancellable::NONE) {
                        buffer.set_text(&String::from_utf8_lossy(&bytes));
                    }
                    if name.text().is_empty()
                        && let Some(stem) = file
                            .path()
                            .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
                    {
                        name.set_text(&stem);
                    }
                });
            });
        }
        let page_content = adw::PreferencesPage::new();
        page_content.add(&names);
        page_content.add(&config);
        let dialog = sheet("Import a WireGuard Config", None, &page_content, &import);
        let page = self.clone();
        let closing = dialog.clone();
        import.connect_clicked(move |_| {
            let buffer = text.buffer();
            let typed = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
            let Some(ops) = page.actions().ops else {
                return;
            };
            let named = name.text().trim().to_owned();
            let named = if named.is_empty() {
                "WireGuard".to_owned()
            } else {
                named
            };
            match ops.import_wireguard(named, typed.to_string()) {
                Ok(()) => {
                    closing.close();
                    page.set_error("own-vpn", None);
                    (page.actions().changed)();
                }
                Err(err) => crate::mcp::show(&message, &err, true),
            }
        });
        dialog.present(Some(anchor));
    }

    fn hub_wireguard(&self, reach: &Reach) -> adw::PreferencesGroup {
        let options = &reach.options;
        let (Some(hub), Some(_)) = (&options.hub, &reach.hub.name) else {
            return self.route_card(
                "herder’s WireGuard on the hub",
                "network-vpn-symbolic",
                State::NotSetUp,
                NEEDS_HUB,
                vec![first_a_hub()],
                true,
                Vec::new(),
            );
        };
        let mut facts: Vec<adw::PreferencesRow> = Vec::new();
        if options.hub_wireguard.is_some() {
            let use_here = adw::SwitchRow::builder()
                .title("Use on this device")
                .active(options.enrolled)
                .build();
            let actions = self.actions();
            let hub = hub.clone();
            use_here
                .connect_active_notify(move |row| (actions.use_wireguard)(&hub, row.is_active()));
            facts.push(use_here.upcast());
        }
        if options.owner && options.answered {
            let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            buttons.set_halign(gtk::Align::End);
            if options.hub_wireguard.is_some() {
                let off = gtk::Button::with_label("Turn Off");
                off.add_css_class("destructive-action");
                let (page, hub, settings) =
                    (self.clone(), hub.clone(), options.with_wireguard(None));
                off.connect_clicked(move |_| page.set_settings(&hub, settings.clone()));
                buttons.append(&off);
            }
            let change = gtk::Button::with_label(if options.hub_wireguard.is_some() {
                "Change…"
            } else {
                "Turn On…"
            });
            if options.hub_wireguard.is_none() {
                change.add_css_class("suggested-action");
            }
            let (page, hub, options) = (self.clone(), hub.clone(), options.clone());
            change.connect_clicked(move |button| page.wireguard_form(button, &hub, &options));
            buttons.append(&change);
            facts.push(row(&buttons));
        }
        if let Some(error) = self.error("hub-wireguard") {
            facts.push(error_row(&error));
        }
        self.route_card(
            "herder’s WireGuard on the hub",
            "network-vpn-symbolic",
            options.hub_wireguard_state(),
            &options.hub_wireguard_line(),
            hub_wireguard_steps(reach),
            true,
            facts,
        )
    }

    /// The hub's WireGuard endpoint and port, then Turn On, or Save once on.
    fn wireguard_form(&self, anchor: &gtk::Button, hub: &HostId, options: &Options) {
        let endpoint = adw::EntryRow::builder()
            .title(format!(
                "Your router’s public name and port, e.g. home.example.net:{DEFAULT_PORT}"
            ))
            .text(&options.wireguard_endpoint)
            .build();
        endpoint.add_css_class("mono");
        let port = adw::EntryRow::builder()
            .title(format!("UDP port on the hub, {DEFAULT_PORT}"))
            .text(
                options
                    .wireguard_port
                    .map(|p| p.to_string())
                    .unwrap_or_default(),
            )
            .build();
        let group = adw::PreferencesGroup::builder()
            .description(
                "Forward that UDP port on your router to the hub. Only devices you paired get an \
                 answer; to anyone else the port looks closed.",
            )
            .build();
        group.add(&endpoint);
        group.add(&port);
        let content = adw::PreferencesPage::new();
        content.add(&group);
        let on = options.hub_wireguard.is_some();
        let save = gtk::Button::builder()
            .label(if on { "Save" } else { "Turn On" })
            .sensitive(options.wireguard_endpoint.contains(':'))
            .build();
        save.add_css_class("suggested-action");
        {
            let save = save.clone();
            endpoint.connect_changed(move |entry| save.set_sensitive(entry.text().contains(':')));
        }
        let dialog = sheet("herder’s WireGuard on the hub", None, &content, &save);
        let (page, hub, options, closing) =
            (self.clone(), hub.clone(), options.clone(), dialog.clone());
        save.connect_clicked(move |_| {
            let settings = WireGuardSettings {
                port: port.text().trim().parse().unwrap_or(DEFAULT_PORT),
                endpoint: endpoint.text().trim().to_owned(),
            };
            page.set_settings(&hub, options.with_wireguard(Some(settings)));
            closing.close();
        });
        dialog.present(Some(anchor));
    }

    fn set_settings(&self, hub: &HostId, settings: herder_protocol::RemoteAccessSettings) {
        (self.actions().ask)(
            hub,
            CommandBody::SetRemoteAccess {
                settings: Box::new(settings),
            },
        );
    }

    fn cloudflare(&self, reach: &Reach) -> adw::PreferencesGroup {
        let options = &reach.options;
        let Some(hub) = &options.hub else {
            return self.route_card(
                "Set up by the hub",
                "weather-overcast-symbolic",
                State::NotSetUp,
                NEEDS_HUB,
                vec![first_a_hub()],
                true,
                Vec::new(),
            );
        };
        let mut facts: Vec<adw::PreferencesRow> = Vec::new();
        for (name, status) in [("Tunnel", &options.tunnel), ("Relay", &options.relay)] {
            let Some(status) = status else {
                continue;
            };
            let row = adw::ActionRow::builder().title(name).build();
            let value = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            value.append(&mark(status.state));
            value.append(&unwrapped(
                &if status.state == State::WontWork {
                    status.error.clone().unwrap_or_else(|| "Failed".to_owned())
                } else {
                    status.host()
                },
                &[],
            ));
            row.add_suffix(&value);
            facts.push(row.upcast());
        }
        if options.owner && options.answered {
            let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            buttons.set_halign(gtk::Align::End);
            let set_up = options.cloudflare().is_some();
            if set_up {
                let remove = gtk::Button::with_label("Remove");
                remove.add_css_class("destructive-action");
                let (page, hub, settings) =
                    (self.clone(), hub.clone(), options.with_cloudflare(None));
                remove.connect_clicked(move |_| page.set_settings(&hub, settings.clone()));
                buttons.append(&remove);
            }
            let change = gtk::Button::with_label(if set_up { "Change…" } else { "Set Up…" });
            if !set_up {
                change.add_css_class("suggested-action");
            }
            let (page, hub, options) = (self.clone(), hub.clone(), options.clone());
            change.connect_clicked(move |button| page.cloudflare_form(button, &hub, &options));
            buttons.append(&change);
            facts.push(row(&buttons));
        }
        if let Some(error) = self.error("cloudflare") {
            facts.push(error_row(&error));
        }
        self.route_card(
            "Relay and tunnel, set up by the hub",
            "weather-overcast-symbolic",
            options.cloudflare_state(),
            &options.cloudflare_line(),
            cloudflare_steps(reach),
            true,
            facts,
        )
    }

    /// The Cloudflare account and API token, then the tunnel's hostname and the relay.
    fn cloudflare_form(&self, anchor: &gtk::Button, hub: &HostId, options: &Options) {
        let account = adw::EntryRow::builder()
            .title("Cloudflare account ID")
            .text(&options.cloudflare_account)
            .build();
        let token = adw::PasswordEntryRow::builder()
            .title(if options.cloudflare_token.is_none() {
                "API token"
            } else {
                "API token (kept; type to replace)"
            })
            .build();
        let keys = adw::PreferencesGroup::builder()
            .description(
                "The token stays on the hub, as a secret no device or machine reads back. It \
                 needs Workers Scripts, Cloudflare Tunnel and DNS edit.",
            )
            .build();
        keys.add(&account);
        keys.add(&token);
        let hostname = adw::EntryRow::builder()
            .title("Tunnel hostname on your zone, e.g. hub.example.com (optional)")
            .text(&options.tunnel_hostname)
            .build();
        let relay = adw::SwitchRow::builder()
            .title("Relay")
            .subtitle("For no public IP and no domain: on workers.dev")
            .active(options.relay_on)
            .build();
        let routes = adw::PreferencesGroup::new();
        routes.add(&hostname);
        routes.add(&relay);
        let content = adw::PreferencesPage::new();
        content.add(&keys);
        content.add(&routes);
        let save = gtk::Button::with_label("Set Up");
        save.add_css_class("suggested-action");
        let kept = options.cloudflare_token.is_some();
        let complete: Rc<dyn Fn()> = {
            let (account, token, hostname, relay, save) = (
                account.clone(),
                token.clone(),
                hostname.clone(),
                relay.clone(),
                save.clone(),
            );
            Rc::new(move || {
                save.set_sensitive(
                    !account.text().trim().is_empty()
                        && (!token.text().is_empty() || kept)
                        && (relay.is_active() || !hostname.text().trim().is_empty()),
                );
            })
        };
        complete();
        for entry in [&account, &hostname] {
            let complete = Rc::clone(&complete);
            entry.connect_changed(move |_| complete());
        }
        {
            let complete = Rc::clone(&complete);
            token.connect_changed(move |_| complete());
        }
        relay.connect_active_notify(move |_| complete());
        let dialog = sheet("Cloudflare", None, &content, &save);
        let (page, hub, options, closing) =
            (self.clone(), hub.clone(), options.clone(), dialog.clone());
        save.connect_clicked(move |_| {
            let host = hostname.text().trim().to_owned();
            let settings = CloudflareSettings {
                account_id: account.text().trim().to_owned(),
                api_token: options.cloudflare_token.clone().unwrap_or(SecretRef {
                    set: Some(TOKEN_SET.to_owned()),
                    name: TOKEN_NAME.to_owned(),
                }),
                relay: relay.is_active(),
                tunnel_hostname: (!host.is_empty()).then_some(host),
            };
            let typed = token.text().trim().to_owned();
            page.put_then_set(&hub, typed, options.with_cloudflare(Some(settings)));
            closing.close();
        });
        dialog.present(Some(anchor));
    }

    /// Keeps `token` as the hub's Cloudflare API token, in its own set (created when the hub
    /// lacks it), then sets `settings`. The token is never read back.
    fn put_then_set(
        &self,
        hub: &HostId,
        token: String,
        settings: herder_protocol::RemoteAccessSettings,
    ) {
        let Some(sender) = self.actions().sender else {
            return;
        };
        let page = self.clone();
        let hub = hub.clone();
        glib::spawn_future_local(async move {
            if !token.is_empty() {
                let put = async {
                    let Ok(CommandResult::Secrets { sets, .. }) =
                        sender(hub.clone(), CommandBody::ListSecrets).await
                    else {
                        return Err("the hub did not list its secrets".to_owned());
                    };
                    if !sets.iter().any(|set| set.name == TOKEN_SET) {
                        sender(
                            hub.clone(),
                            CommandBody::CreateSecretSet {
                                set: TOKEN_SET.to_owned(),
                                assertion: None,
                            },
                        )
                        .await?;
                    }
                    let value = SecretValue::new(token)
                        .ok_or_else(|| "That token is too long.".to_owned())?;
                    sender(
                        hub.clone(),
                        CommandBody::PutSecret {
                            set: TOKEN_SET.to_owned(),
                            name: TOKEN_NAME.to_owned(),
                            description: "Cloudflare API token the hub sets up its relay and \
                                          tunnel with"
                                .to_owned(),
                            value,
                            assertion: None,
                        },
                    )
                    .await
                    .map(|_| ())
                };
                if let Err(err) = put.await {
                    page.set_error("cloudflare", Some(err));
                    return;
                }
            }
            page.set_error("cloudflare", None);
            page.set_settings(&hub, settings);
        });
    }

    /// The browser sign-in: Sign In… while the login in front of the hub's tunnel asks for
    /// one, opening it in the browser.
    fn front_door(&self, reach: &Reach) -> adw::PreferencesGroup {
        let mut facts: Vec<adw::PreferencesRow> = Vec::new();
        if let (Some(title), Some(address), Some(hub)) =
            (&reach.hub.sign_in, &reach.hub.address, &reach.hub.host_id)
        {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            let signing_in = self.state.borrow().signing_in;
            let waiting = label(
                if signing_in {
                    "Waiting for you to sign in in the browser…"
                } else {
                    ""
                },
                &["dim-label", "caption"],
            );
            waiting.set_hexpand(true);
            line.append(&waiting);
            let button = gtk::Button::builder()
                .label(title)
                .sensitive(!signing_in)
                .build();
            button.add_css_class("suggested-action");
            let (page, hub, address) = (self.clone(), hub.clone(), address.clone());
            button.connect_clicked(move |button| page.sign_in(button, &hub, &address));
            line.append(&button);
            facts.push(row(&line));
        }
        if let Some(error) = self.error("front-door") {
            facts.push(error_row(&error));
        }
        self.route_card(
            "Browser sign-in",
            "avatar-default-symbolic",
            reach.front_door_state(),
            &reach.front_door_line(),
            front_door_steps(reach),
            true,
            facts,
        )
    }

    fn sign_in(&self, anchor: &gtk::Button, hub: &HostId, address: &str) {
        let Some(ops) = self.actions().ops else {
            return;
        };
        self.state.borrow_mut().signing_in = true;
        self.set_error("front-door", None);
        let window = anchor.root().and_downcast::<gtk::Window>();
        let page = self.clone();
        ops.front_door_sign_in(
            hub.clone(),
            address.to_owned(),
            Box::new(move |url| {
                gtk::UriLauncher::new(&url).launch(window.as_ref(), gio::Cancellable::NONE, |_| {});
            }),
            Box::new(move |result| {
                page.state.borrow_mut().signing_in = false;
                page.set_error("front-door", result.err());
            }),
        );
    }

    fn others(&self, reach: &Reach) -> Vec<adw::PreferencesGroup> {
        let tailscale: Vec<adw::PreferencesRow> = reach
            .tailscale
            .iter()
            .map(|machine| {
                let row = adw::ActionRow::builder()
                    .title(glib::markup_escape_text(&machine.name))
                    .build();
                let value = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                value.append(&mark(if machine.answering || machine.last_seen.is_some() {
                    State::Working
                } else {
                    State::Unseen
                }));
                value.append(&unwrapped(&reach.tailscale_label(machine), &[]));
                row.add_suffix(&value);
                row.upcast()
            })
            .collect();
        let router = if reach.router_state == State::Working {
            vec![fact("Home subnets", &reach.router_subnets.join(", "), true).upcast()]
        } else {
            Vec::new()
        };
        vec![
            self.route_card(
                "Tailscale",
                "security-high-symbolic",
                reach.tailscale_state,
                &reach.tailscale_line(),
                tailscale_steps(),
                false,
                tailscale,
            ),
            self.route_card(
                "Another VPN on this device",
                "go-home-symbolic",
                reach.router_state,
                &reach.router_line(),
                Vec::new(),
                true,
                router,
            ),
            self.route_card(
                "Port forward or proxy",
                "network-wired-symbolic",
                reach.direct_state(),
                &reach.direct_line(),
                direct_steps(reach),
                false,
                Vec::new(),
            ),
        ]
    }
}

/// A caption inside a group's list.
fn row_caption(text: &str) -> adw::PreferencesRow {
    row(&label(text, &["caption", "dim-label"]))
}

/// An option's name and its numbered steps, commands in monospace.
fn steps_row(option: &SetupOption) -> adw::PreferencesRow {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    content.append(&label(option.title, &["heading"]));
    for (index, step) in option.steps.iter().enumerate() {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let number = unwrapped(
            &format!("{}.", index + 1),
            &["caption", "dim-label", "numeric"],
        );
        number.set_valign(gtk::Align::Start);
        line.append(&number);
        let text = label("", &["caption"]);
        text.set_markup(&markup(step));
        text.set_selectable(true);
        text.set_hexpand(true);
        line.append(&text);
        content.append(&line);
    }
    row(&content)
}

/// A dialog with a header bar holding `title`, an optional subtitle, and `action` at its end.
fn sheet(
    title: &str,
    subtitle: Option<&str>,
    content: &impl IsA<gtk::Widget>,
    action: &gtk::Button,
) -> adw::Dialog {
    let header = adw::HeaderBar::builder()
        .title_widget(
            &adw::WindowTitle::builder()
                .title(title)
                .subtitle(subtitle.unwrap_or_default())
                .build(),
        )
        .build();
    header.pack_end(action);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(content));
    adw::Dialog::builder()
        .child(&view)
        .content_width(520)
        .build()
}

/// Sets the headers one of a machine's tunnel addresses sends on its upgrade. The values set
/// are not shown: typing replaces them all, and Remove drops them.
// screen: address-headers
pub fn address_headers(
    anchor: &impl IsA<gtk::Widget>,
    ops: Rc<dyn MachineOps>,
    host_id: &HostId,
    address: &str,
    names: &[String],
) -> adw::Dialog {
    let text = gtk::TextView::builder()
        .monospace(true)
        .wrap_mode(gtk::WrapMode::WordChar)
        .top_margin(8)
        .bottom_margin(8)
        .left_margin(8)
        .right_margin(8)
        .build();
    text.add_css_class("card");
    text.set_size_request(-1, 96);
    text.update_property(&[gtk::accessible::Property::Placeholder(
        "CF-Access-Client-Id: …",
    )]);
    let headers = adw::PreferencesGroup::builder()
        .title("Headers")
        .description(markup(
            "One per line, as `Name: value`; for Cloudflare Access, `CF-Access-Client-Id` and \
             `CF-Access-Client-Secret` of a service token.",
        ))
        .build();
    headers.add(&text);
    if let Some(sent) = headers_summary(names) {
        headers.add(&label(
            &format!("{sent} now. Saving replaces them."),
            &["dim-label", "caption", "headers-now"],
        ));
    }
    let message = label("", &["error"]);
    message.set_visible(false);
    headers.add(&message);
    let footer = adw::PreferencesGroup::new();
    let foot = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    foot.append(&{
        let hint = label(
            "Kept on this device only, never sent to the machine.",
            &["dim-label", "caption"],
        );
        hint.set_hexpand(true);
        hint
    });
    let remove = gtk::Button::with_label("Remove");
    remove.set_visible(!names.is_empty());
    foot.append(&remove);
    footer.add(&foot);
    let content = adw::PreferencesPage::new();
    content.add(&headers);
    content.add(&footer);
    let save = gtk::Button::with_label("Save");
    save.add_css_class("suggested-action");
    let dialog = sheet("Proxy headers", Some(address), &content, &save);
    let save_with: Rc<dyn Fn(HashMap<String, String>)> = {
        let (ops, host_id, address, message, dialog) = (
            ops,
            host_id.clone(),
            address.to_owned(),
            message.clone(),
            dialog.clone(),
        );
        Rc::new(move |headers| {
            match ops.set_address_headers(host_id.clone(), address.clone(), headers) {
                Ok(()) => {
                    dialog.close();
                }
                Err(err) => crate::mcp::show(&message, &err, true),
            }
        })
    };
    {
        let save_with = Rc::clone(&save_with);
        remove.connect_clicked(move |_| save_with(HashMap::new()));
    }
    save.connect_clicked(move |_| {
        let buffer = text.buffer();
        let typed = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
        match remote::parse_headers(&typed) {
            Ok(headers) => save_with(headers),
            Err(err) => crate::mcp::show(&message, &err, true),
        }
    });
    dialog.present(Some(anchor));
    dialog
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_read_as_markup() {
        assert_eq!(
            markup("Run `a <b>` then **Set Up…** & go"),
            "Run <tt>a &lt;b&gt;</tt> then <b>Set Up…</b> &amp; go"
        );
        // Stars inside code stay.
        assert_eq!(markup("`**x**`"), "<tt>**x**</tt>");
    }
}
