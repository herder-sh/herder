//! Integrations, for the owners of a machine, as the Mac app's: the machines' Slack and
//! Telegram bots as what is installed, each opening its page, then the catalog, where Slack
//! and Telegram install through Add Bot, web artifacts open each owned hub's settings
//! (`web_artifacts`), and the rest are coming soon (docs/integrations.md).
//! The logos are the Mac app's files, under their licences
//! (`apple/HerderKit/Sources/HerderKit/Resources/IntegrationLogos/NOTICE.md`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gdk, glib};
use herder_client_core::{ConnectionState, Machine};
use herder_protocol::{
    Bot, BotDefaults, BotId, BotKind, BotState, BotStatus, BotUser, CommandBody, CommandResult,
    HostId, PermissionMode, Provider, Role, SecretRef, SecretValue, WebArtifacts,
};

use crate::hub::is_hub;
use crate::session_view::Sender;

/// An integration of the catalog.
pub struct Integration {
    pub name: &'static str,
    pub summary: &'static str,
    /// Its logo, by its file among the Mac app's.
    pub logo: &'static str,
    /// The bot it installs as; `None` for one that is coming soon, which has no action.
    pub installs: Option<BotKind>,
}

pub const CATALOG: &[Integration] = &[
    Integration {
        name: "Slack",
        summary: "Talk to sessions from Slack: DMs, channels and threads, approvals with a tap.",
        logo: "slack",
        installs: Some(BotKind::Slack),
    },
    Integration {
        name: "Telegram",
        summary: "A Telegram bot for your sessions, for the phone in your pocket.",
        logo: "telegram",
        installs: Some(BotKind::Telegram),
    },
    Integration {
        name: "GitHub",
        summary: "Start a session from an issue or a failed check; agents comment on pull requests.",
        logo: "github",
        installs: None,
    },
    Integration {
        name: "Linear",
        summary: "Assign an issue to herder and a session picks it up.",
        logo: "linear",
        installs: None,
    },
    Integration {
        name: "Jira",
        summary: "Start sessions from Jira issues and keep their status in step.",
        logo: "jira",
        installs: None,
    },
    Integration {
        name: "Sentry",
        summary: "Agents look up issues, stack traces and releases while they fix a bug.",
        logo: "sentry",
        installs: None,
    },
    Integration {
        name: "Discord",
        summary: "A Discord bot for your sessions, in the channels you pick.",
        logo: "discord",
        installs: None,
    },
    Integration {
        name: "Playwright",
        summary: "A browser agents drive: open pages, click, take screenshots.",
        logo: "playwright",
        installs: None,
    },
    Integration {
        name: "Figma",
        summary: "Agents read frames and design tokens to build what was drawn.",
        logo: "figma",
        installs: None,
    },
    Integration {
        name: "Postgres",
        summary: "Read-only SQL against a database you name, for agents that debug data.",
        logo: "postgresql",
        installs: None,
    },
    Integration {
        name: "PagerDuty",
        summary: "An incident opens a session with its alerts and runbook.",
        logo: "pagerduty",
        installs: None,
    },
];

macro_rules! logos {
    ($($name:literal),*) => {
        &[$(($name, include_bytes!(concat!(
            "../../apple/HerderKit/Sources/HerderKit/Resources/IntegrationLogos/", $name, ".svg"
        )))),*]
    };
}

/// The logos' SVG files, the Mac app's.
const LOGOS: &[(&str, &[u8])] = logos!(
    "slack",
    "telegram",
    "github",
    "linear",
    "jira",
    "sentry",
    "discord",
    "playwright",
    "figma",
    "postgresql",
    "pagerduty"
);

/// The logo of the integration a bot of `kind` belongs to.
fn kind_logo(kind: BotKind) -> Option<&'static str> {
    CATALOG
        .iter()
        .find(|integration| integration.installs == Some(kind))
        .map(|integration| integration.logo)
}

/// An integration's tile: its logo in white on its brand's colour (`logo-<name>` in
/// style.css); a neutral symbol for a chat with no logo.
pub fn logo(name: Option<&str>, size: i32) -> gtk::Widget {
    tile(name, "chat-bubbles-symbolic", size)
}

/// An integration's tile, with `icon` on the neutral tile when it has no logo.
fn tile(name: Option<&str>, icon: &str, size: i32) -> gtk::Widget {
    let tile = gtk::Box::builder()
        .width_request(size)
        .height_request(size)
        .valign(gtk::Align::Center)
        .halign(gtk::Align::Center)
        .build();
    tile.add_css_class("logo-tile");
    let mark = name
        .and_then(|name| LOGOS.iter().find(|(logo, _)| *logo == name))
        .and_then(|(name, svg)| {
            tile.add_css_class(&format!("logo-{name}"));
            white(svg, size * 3 / 5)
        });
    let image = match mark {
        Some(texture) => gtk::Image::from_paintable(Some(&texture)),
        None => {
            // No brand colour under it: the glyph takes the text's, to read in light mode too.
            tile.add_css_class("logo-neutral");
            gtk::Image::from_icon_name(icon)
        }
    };
    image.set_pixel_size(size * 3 / 5);
    image.set_halign(gtk::Align::Center);
    image.set_valign(gtk::Align::Center);
    image.set_hexpand(true);
    tile.append(&image);
    // The image fills the tile, which keeps to its size in the row.
    tile.set_hexpand(false);
    tile.upcast()
}

/// `svg` drawn in white at `size` pixels, twice over for a sharp tile on a HiDPI screen.
fn white(svg: &[u8], size: i32) -> Option<gdk::Texture> {
    let svg = String::from_utf8_lossy(svg).replacen("<svg ", "<svg fill=\"#ffffff\" ", 1);
    let loader = gtk::gdk_pixbuf::PixbufLoader::with_type("svg").ok()?;
    loader.set_size(size * 2, size * 2);
    loader.write(svg.as_bytes()).ok()?;
    loader.close().ok()?;
    loader
        .pixbuf()
        .map(|pixbuf| gdk::Texture::for_pixbuf(&pixbuf))
}

/// A chat's name.
pub fn kind_label(kind: BotKind) -> &'static str {
    match kind {
        BotKind::Slack => "Slack",
        BotKind::Telegram => "Telegram",
        BotKind::Unknown => "Chat",
    }
}

/// A bot's connection, in a word or two.
pub fn state_label(state: BotState) -> &'static str {
    match state {
        BotState::Connecting => "Connecting",
        BotState::Connected => "Connected",
        BotState::WaitingForHub => "Waiting for the hub",
        BotState::TokenRejected => "Token rejected",
        BotState::Unsupported => "Not supported here",
        BotState::Unknown => "Unknown",
    }
}

/// What to do about a bot's connection, in a few words, when anything; [`state_fix`] says why.
fn state_action(state: BotState) -> Option<&'static str> {
    match state {
        BotState::WaitingForHub => Some("Check the hub"),
        BotState::TokenRejected => Some("Add the bot again with new tokens"),
        BotState::Unsupported => Some("Update herder on this machine"),
        BotState::Connecting | BotState::Connected | BotState::Unknown => None,
    }
}

/// What to do about a bot's connection, when anything.
fn state_fix(state: BotState) -> Option<&'static str> {
    match state {
        BotState::WaitingForHub => Some(
            "The machine cannot read the bot’s tokens from its hub. It retries; check the hub \
             is up and its set is granted to the machine.",
        ),
        BotState::TokenRejected => {
            Some("The chat refused the bot’s tokens. Add the bot again with new ones.")
        }
        BotState::Unsupported => Some("This machine’s herder cannot run bots of this kind yet."),
        BotState::Connecting | BotState::Connected | BotState::Unknown => None,
    }
}

/// The machines whose bots this device lists: connected daemons it owns, not hubs.
pub fn bot_machines(machines: &[Machine]) -> Vec<&Machine> {
    machines
        .iter()
        .filter(|m| {
            m.role == Some(Role::Owner) && m.connection == ConnectionState::Connected && !is_hub(m)
        })
        .collect()
}

/// Whether this device owns a machine, the only ones who see Integrations: installing one
/// keeps its tokens on a machine.
pub fn shows_integrations(machines: &[Machine]) -> bool {
    machines.iter().any(|m| m.role == Some(Role::Owner))
}

/// A machine's bots, as it last listed them.
#[derive(Clone, Debug, Default, PartialEq)]
struct MachineBots {
    /// `None` while asking.
    bots: Option<Result<Vec<Bot>, String>>,
    statuses: HashMap<BotId, BotStatus>,
}

impl MachineBots {
    fn list(&self) -> &[Bot] {
        match &self.bots {
            Some(Ok(bots)) => bots,
            _ => &[],
        }
    }
}

/// A bot as an installed integration: one this device manages opens as its page; one it
/// can't says why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledBot {
    pub host_id: HostId,
    pub bot_id: BotId,
    pub kind: BotKind,
    pub name: String,
    pub machine: String,
    pub state: Option<BotState>,
    pub people: Option<usize>,
    pub reason: Option<String>,
}

impl InstalledBot {
    /// "Slack · studio · 2 people", or why this device can't manage it.
    pub fn detail(&self) -> String {
        if let Some(reason) = &self.reason {
            return reason.clone();
        }
        let mut parts = vec![kind_label(self.kind).to_owned(), self.machine.clone()];
        if let Some(people) = self.people {
            parts.push(people_count(people));
        }
        parts.join(" · ")
    }
}

fn people_count(people: usize) -> String {
    if people == 1 {
        "1 person".to_owned()
    } else {
        format!("{people} people")
    }
}

/// The bots of the machines this device lists bots of, by name; then each bot the sessions
/// name as theirs that this device can't manage, with why: its machine is offline, owned by
/// someone else or reached only through a hub, or no longer has it.
fn installed(machines: &[Machine], bots: &HashMap<HostId, MachineBots>) -> Vec<InstalledBot> {
    let mut managed: Vec<InstalledBot> = bot_machines(machines)
        .into_iter()
        .flat_map(|machine| {
            let list = bots.get(&machine.host_id).cloned().unwrap_or_default();
            list.list()
                .iter()
                .map(|bot| InstalledBot {
                    host_id: machine.host_id.clone(),
                    bot_id: bot.bot_id.clone(),
                    kind: bot.kind,
                    name: bot.name.clone(),
                    machine: machine.name.clone(),
                    state: list.statuses.get(&bot.bot_id).map(|status| status.state),
                    people: Some(bot.allow.len()),
                    reason: None,
                })
                .collect::<Vec<_>>()
        })
        .collect();
    managed.sort_by(|a, b| (&a.name, &a.machine).cmp(&(&b.name, &b.machine)));
    // The bots the sessions came from, each once, by its host.
    let mut seen: Vec<(HostId, BotId, BotKind)> = Vec::new();
    for machine in machines {
        for head in &machine.sessions {
            if let Some(origin) = &head.origin {
                let host = head.host_id.clone().unwrap_or(machine.host_id.clone());
                if !seen
                    .iter()
                    .any(|(h, b, _)| h == &host && b == &origin.bot_id)
                {
                    seen.push((host, origin.bot_id.clone(), origin.kind));
                }
            }
        }
    }
    seen.sort_by(|a, b| (&a.1, &a.0).cmp(&(&b.1, &b.0)));
    let unmanaged = seen.into_iter().filter_map(|(host_id, bot_id, kind)| {
        let paired = machines.iter().find(|m| m.host_id == host_id && !is_hub(m));
        let name = paired.map(|m| m.name.clone()).unwrap_or_else(|| {
            machines
                .iter()
                .flat_map(|m| &m.hosts)
                .find(|h| h.host_id == host_id)
                .map_or_else(|| host_id.to_string(), |h| h.host_name.clone())
        });
        let reason = match paired {
            Some(m) if m.connection != ConnectionState::Connected => format!("{name} is offline."),
            Some(m) if m.role != Some(Role::Owner) => {
                format!("Only {name}’s owners manage its bots.")
            }
            Some(_) => match bots.get(&host_id).and_then(|b| b.bots.as_ref()) {
                Some(Ok(list)) if !list.iter().any(|b| b.bot_id == bot_id) => {
                    format!("{name} no longer has this bot.")
                }
                _ => return None,
            },
            None => format!(
                "This device reaches {name} only through a hub; add {name} to manage its bots."
            ),
        };
        Some(InstalledBot {
            name: bots
                .get(&host_id)
                .and_then(|b| b.list().iter().find(|b| b.bot_id == bot_id))
                .map_or_else(|| bot_id.to_string(), |b| b.name.clone()),
            host_id,
            bot_id,
            kind,
            machine: name,
            state: None,
            people: None,
            reason: Some(reason),
        })
    });
    managed.extend(unmanaged);
    managed
}

/// Shows a refusal over the window.
pub type Toast = Rc<dyn Fn(&str)>;

/// What Integrations draws: the installed bots, the notes of machines that can't list theirs,
/// whether any is still being asked, and each owned hub's web artifacts row.
#[derive(PartialEq)]
struct Drawn {
    installed: Vec<InstalledBot>,
    notes: Vec<String>,
    asking: bool,
    web: Vec<WebRow>,
}

/// An owned hub's web artifacts, as their row says: the hub, its name when there are several
/// to tell apart, and whether they are on. On, they are installed; else available.
#[derive(Clone, PartialEq)]
struct WebRow {
    hub: HostId,
    name: Option<String>,
    status: String,
    on: bool,
}

/// Integrations, with the bot pages it opens. Cheap to clone.
// screen: integrations
#[derive(Clone)]
pub struct IntegrationsPage {
    nav: adw::NavigationView,
    status: gtk::Label,
    page: adw::PreferencesPage,
    state: Rc<RefCell<State>>,
}

#[derive(Default)]
struct State {
    machines: Vec<Machine>,
    bots: HashMap<HostId, MachineBots>,
    sender: Option<Sender>,
    /// What the page draws, as last drawn.
    drawn: Option<Drawn>,
    /// Each owned hub's web artifacts, as last asked; `None` while asking.
    web: HashMap<HostId, Option<Result<WebArtifacts, String>>>,
    groups: Vec<adw::PreferencesGroup>,
    /// The bot whose page is open, and the page its groups go in.
    open: Option<(HostId, BotId, adw::PreferencesPage)>,
    /// Why the last change to the open bot failed.
    error: Option<String>,
    /// What each bot remembers, as last asked.
    memory: HashMap<(HostId, BotId), crate::bots::Facts>,
    toast: Option<Toast>,
}

impl IntegrationsPage {
    pub fn new() -> Self {
        let title = gtk::Label::builder()
            .label("Integrations")
            .xalign(0.0)
            .build();
        title.add_css_class("page-title");
        let status = gtk::Label::builder().xalign(0.0).build();
        status.add_css_class("meta");
        let titles = gtk::Box::new(gtk::Orientation::Vertical, 0);
        titles.set_valign(gtk::Align::Center);
        titles.append(&title);
        titles.append(&status);
        let header = adw::HeaderBar::builder().show_title(false).build();
        header.pack_start(&titles);
        let page = adw::PreferencesPage::new();
        let root = adw::ToolbarView::new();
        root.add_top_bar(&header);
        root.set_content(Some(&page));
        let nav = adw::NavigationView::new();
        nav.add(
            &adw::NavigationPage::builder()
                .title("Integrations")
                .tag("integrations")
                .child(&root)
                .build(),
        );
        let this = Self {
            nav,
            status,
            page,
            state: Rc::default(),
        };
        let shown = this.clone();
        this.nav.connect_map(move |_| shown.reload());
        let closed = this.clone();
        this.nav.connect_popped(move |_, _| {
            closed.state.borrow_mut().open = None;
        });
        // Statuses change with no event, so they are asked again while the page shows.
        let polled = this.clone();
        glib::timeout_add_local(Duration::from_secs(5), move || {
            if polled.nav.is_mapped() {
                polled.reload_status();
            }
            glib::ControlFlow::Continue
        });
        this
    }

    pub fn widget(&self) -> &adw::NavigationView {
        &self.nav
    }

    pub fn set_sender(&self, sender: Sender) {
        self.state.borrow_mut().sender = Some(sender);
    }

    /// Where a change's refusal shows.
    pub fn set_toast(&self, toast: Toast) {
        self.state.borrow_mut().toast = Some(toast);
    }

    pub fn pop_to_root(&self) {
        self.nav.pop_to_tag("integrations");
    }

    /// Takes the machines: asks those newly listable for their bots while the page shows, and
    /// drops the rest.
    pub fn show(&self, machines: &[Machine]) {
        if self.state.borrow().machines == machines {
            return;
        }
        let listed: Vec<HostId> = bot_machines(machines)
            .iter()
            .map(|m| m.host_id.clone())
            .collect();
        let hubs: Vec<HostId> = crate::web_artifacts::hubs(machines)
            .iter()
            .map(|m| m.host_id.clone())
            .collect();
        let (fresh, fresh_hubs): (Vec<HostId>, Vec<HostId>) = {
            let mut state = self.state.borrow_mut();
            state.machines = machines.to_vec();
            state.bots.retain(|host_id, _| listed.contains(host_id));
            state.web.retain(|hub, _| hubs.contains(hub));
            (
                listed
                    .into_iter()
                    .filter(|host_id| !state.bots.contains_key(host_id))
                    .collect(),
                hubs.into_iter()
                    .filter(|hub| !state.web.contains_key(hub))
                    .collect(),
            )
        };
        // Asked only while Integrations shows, as the Mac app does.
        if self.nav.is_mapped() {
            for host_id in fresh {
                self.ask_bots(&host_id);
            }
            for hub in fresh_hubs {
                self.ask_web(&hub);
            }
        }
        self.redraw();
    }

    /// Asks every machine whose bots this device lists for them again.
    pub fn reload(&self) {
        let (hosts, hubs): (Vec<HostId>, Vec<HostId>) = {
            let state = self.state.borrow();
            (
                bot_machines(&state.machines)
                    .iter()
                    .map(|m| m.host_id.clone())
                    .collect(),
                crate::web_artifacts::hubs(&state.machines)
                    .iter()
                    .map(|m| m.host_id.clone())
                    .collect(),
            )
        };
        for host_id in hosts {
            self.ask_bots(&host_id);
        }
        for hub in hubs {
            self.ask_web(&hub);
        }
    }

    /// Asks `hub` whether its web artifacts are on, for its row.
    pub(crate) fn ask_web(&self, hub: &HostId) {
        self.state
            .borrow_mut()
            .web
            .entry(hub.clone())
            .or_insert(None);
        let Some(reply) = self.send(hub, CommandBody::GetWebArtifacts) else {
            return;
        };
        let page = self.clone();
        let hub = hub.clone();
        glib::spawn_future_local(async move {
            let web = match reply.await {
                Ok(CommandResult::WebArtifacts { web_artifacts }) => Ok(*web_artifacts),
                Ok(other) => Err(format!("The hub answered {other:?}")),
                Err(err) => Err(err),
            };
            page.state.borrow_mut().web.insert(hub, Some(web));
            page.redraw();
        });
    }

    /// Shows `message` over the window.
    pub(crate) fn toast(&self, message: &str) {
        let toast = self.state.borrow().toast.clone();
        if let Some(toast) = toast {
            toast(message);
        }
    }

    /// Opens the web artifacts of `hub`, as its row does.
    pub fn open_web_artifacts(&self, hub: &HostId) {
        let name = self.machine_name(hub);
        self.pop_to_root();
        crate::web_artifacts::WebArtifactsPage::open(self, &self.nav, hub, &name);
    }

    fn reload_status(&self) {
        let hosts: Vec<HostId> = self.state.borrow().bots.keys().cloned().collect();
        for host_id in hosts {
            self.ask_status(&host_id);
        }
    }

    pub(crate) fn send(
        &self,
        host_id: &HostId,
        command: CommandBody,
    ) -> Option<crate::session_view::Reply> {
        let sender = self.state.borrow().sender.clone()?;
        Some(sender(host_id.clone(), command))
    }

    /// Asks `host_id` for its bots, then how each one's connection stands.
    fn ask_bots(&self, host_id: &HostId) {
        self.state
            .borrow_mut()
            .bots
            .entry(host_id.clone())
            .or_default();
        let Some(reply) = self.send(host_id, CommandBody::ListBots) else {
            return;
        };
        let page = self.clone();
        let host_id = host_id.clone();
        glib::spawn_future_local(async move {
            let bots = match reply.await {
                Ok(CommandResult::Bots { bots }) => Ok(bots),
                Ok(other) => Err(format!("The machine answered {other:?}")),
                Err(err) => Err(err),
            };
            let listed = bots.is_ok();
            if let Some(entry) = page.state.borrow_mut().bots.get_mut(&host_id) {
                entry.bots = Some(bots);
            }
            page.redraw();
            if listed {
                page.ask_status(&host_id);
            }
        });
    }

    fn ask_status(&self, host_id: &HostId) {
        let Some(reply) = self.send(host_id, CommandBody::GetBotStatus) else {
            return;
        };
        let page = self.clone();
        let host_id = host_id.clone();
        glib::spawn_future_local(async move {
            if let Ok(CommandResult::BotStatus { bots }) = reply.await
                && let Some(entry) = page.state.borrow_mut().bots.get_mut(&host_id)
            {
                entry.statuses = bots
                    .into_iter()
                    .map(|status| (status.bot_id.clone(), status))
                    .collect();
            }
            page.redraw();
        });
    }

    /// Redraws the list, and the open bot's page, when what they show changed.
    fn redraw(&self) {
        let (installed, notes, asking, status) = {
            let state = self.state.borrow();
            let installed = installed(&state.machines, &state.bots);
            let notes: Vec<String> = bot_machines(&state.machines)
                .iter()
                .filter_map(|m| match state.bots.get(&m.host_id)?.bots.as_ref()? {
                    Err(why) => Some(format!("{}: {why}", m.name)),
                    Ok(_) => None,
                })
                .collect();
            let asking = state.bots.values().any(|b| b.bots.is_none());
            let status = status_line(&state.bots, &installed, asking);
            (installed, notes, asking, status)
        };
        self.status.set_label(&status);
        self.redraw_open();
        let drawn = Drawn {
            installed,
            notes,
            asking,
            web: self.web_rows(),
        };
        if self.state.borrow().drawn.as_ref() == Some(&drawn) {
            return;
        }
        self.draw(&drawn);
        self.state.borrow_mut().drawn = Some(drawn);
    }

    /// Each owned hub's web artifacts row. A hub whose herder is too old to serve them has none:
    /// the catalog lists what the fleet can use, not each machine that can't.
    fn web_rows(&self) -> Vec<WebRow> {
        let state = self.state.borrow();
        let hubs: Vec<_> = crate::web_artifacts::hubs(&state.machines)
            .into_iter()
            .map(|hub| (hub, state.web.get(&hub.host_id).and_then(Option::as_ref)))
            .filter(|(_, web)| !matches!(web, Some(Err(why)) if why == crate::app::NEWER_HERDER))
            .collect();
        hubs.iter()
            .map(|(hub, web)| WebRow {
                hub: hub.host_id.clone(),
                name: (hubs.len() > 1).then(|| hub.name.clone()),
                status: web.map(crate::web_artifacts::status).unwrap_or_default(),
                on: matches!(web, Some(Ok(web)) if web.settings.enabled),
            })
            .collect()
    }

    fn draw(&self, drawn: &Drawn) {
        let Drawn {
            installed,
            notes,
            asking,
            web,
        } = drawn;
        let asking = *asking;
        let groups = std::mem::take(&mut self.state.borrow_mut().groups);
        for group in groups {
            self.page.remove(&group);
        }
        let mut groups = Vec::new();
        let (on, off): (Vec<&WebRow>, Vec<&WebRow>) = web.iter().partition(|entry| entry.on);
        if !installed.is_empty() || !on.is_empty() || asking || !notes.is_empty() {
            let group = adw::PreferencesGroup::builder().title("Installed").build();
            if !notes.is_empty() {
                group.set_description(Some(&notes.join("\n")));
            }
            if installed.is_empty() && on.is_empty() && asking {
                group.add(
                    &adw::ActionRow::builder()
                        .title("Asking your machines…")
                        .build(),
                );
            }
            for bot in installed {
                group.add(&self.installed_row(bot));
            }
            for entry in &on {
                group.add(&self.web_row(entry));
            }
            groups.push(group);
        }
        let available = adw::PreferencesGroup::builder().title("Available").build();
        let can_install = !bot_machines(&self.state.borrow().machines).is_empty();
        for integration in CATALOG {
            let Some(kind) = integration.installs else {
                continue;
            };
            let row = adw::ActionRow::builder()
                .title(integration.name)
                .subtitle(integration.summary)
                .build();
            row.add_prefix(&logo(Some(integration.logo), 34));
            let install = crate::design::button("Install", crate::design::Kind::Secondary);
            install.set_valign(gtk::Align::Center);
            install.set_sensitive(can_install);
            let page = self.clone();
            install.connect_clicked(move |button| page.add_bot(button, kind));
            row.add_suffix(&install);
            available.add(&row);
        }
        for entry in off {
            available.add(&self.web_row(entry));
        }
        // The rest of the catalog is not ready: its names, in one quiet line.
        let soon: Vec<String> = CATALOG
            .iter()
            .filter(|i| i.installs.is_none())
            .map(|i| i.name.to_owned())
            .collect();
        if !soon.is_empty() {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            line.set_margin_top(12);
            let title = gtk::Label::builder()
                .label("Coming soon")
                .valign(gtk::Align::Start)
                .build();
            title.add_css_class("heading");
            let names = gtk::Label::builder()
                .label(crate::skills::join_names(&soon))
                .wrap(true)
                .xalign(0.0)
                .valign(gtk::Align::Start)
                .build();
            names.add_css_class("dim-label");
            line.append(&title);
            line.append(&names);
            available.add(&line);
        }
        groups.push(available);
        for group in &groups {
            self.page.add(group);
        }
        self.state.borrow_mut().groups = groups;
    }

    /// Web artifacts on a hub: a link glyph, whether they are on and where, opening their
    /// settings.
    fn web_row(&self, entry: &WebRow) -> adw::ActionRow {
        let status = if entry.status == "Off" {
            "Off: public links for the files agents publish"
        } else {
            &entry.status
        };
        let subtitle: Vec<&str> = [entry.name.as_deref(), Some(status)]
            .into_iter()
            .flatten()
            .filter(|part| !part.is_empty())
            .collect();
        let row = adw::ActionRow::builder()
            .title("Web artifacts")
            .subtitle(glib::markup_escape_text(&subtitle.join(" · ")))
            .activatable(true)
            .build();
        row.add_prefix(&tile(None, "herder-link-symbolic", 34));
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        let page = self.clone();
        let hub = entry.hub.clone();
        row.connect_activated(move |_| page.open_web_artifacts(&hub));
        row
    }

    fn installed_row(&self, bot: &InstalledBot) -> adw::ActionRow {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&bot.name))
            .subtitle(glib::markup_escape_text(&bot.detail()))
            .subtitle_lines(if bot.reason.is_some() { 0 } else { 1 })
            .activatable(bot.reason.is_none())
            .build();
        row.add_prefix(&logo(kind_logo(bot.kind), 34));
        if let Some(state) = bot.state {
            let label = gtk::Label::new(Some(state_label(state)));
            label.add_css_class("dim-label");
            row.add_suffix(&label);
        }
        if bot.reason.is_none() {
            row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
            let page = self.clone();
            let (host_id, bot_id) = (bot.host_id.clone(), bot.bot_id.clone());
            row.connect_activated(move |_| page.open(&host_id, &bot_id));
        }
        row
    }

    /// Opens the bot's page.
    pub fn open(&self, host_id: &HostId, bot_id: &BotId) {
        let page = adw::PreferencesPage::new();
        let view = adw::ToolbarView::new();
        let header = adw::HeaderBar::new();
        let reload = gtk::Button::builder()
            .icon_name("view-refresh-symbolic")
            .tooltip_text("Reload")
            .build();
        let reloaded = self.clone();
        let asked = host_id.clone();
        reload.connect_clicked(move |_| reloaded.ask_bots(&asked));
        header.pack_end(&reload);
        view.add_top_bar(&header);
        view.set_content(Some(&page));
        let name = self
            .bot(host_id, bot_id)
            .map_or_else(|| bot_id.to_string(), |bot| bot.name);
        self.pop_to_root();
        self.nav.push(
            &adw::NavigationPage::builder()
                .title(&name)
                .tag("bot")
                .child(&view)
                .build(),
        );
        {
            let mut state = self.state.borrow_mut();
            state.open = Some((host_id.clone(), bot_id.clone(), page));
            state.error = None;
        }
        self.redraw_open();
        crate::bots::reload_memory(self, host_id, bot_id);
    }

    /// What the bot remembers, as last asked; `None` until asked.
    pub(crate) fn memory(&self, host_id: &HostId, bot_id: &BotId) -> crate::bots::Facts {
        self.state
            .borrow()
            .memory
            .get(&(host_id.clone(), bot_id.clone()))
            .cloned()
            .flatten()
    }

    pub(crate) fn set_memory(&self, host_id: &HostId, bot_id: &BotId, facts: crate::bots::Facts) {
        self.state
            .borrow_mut()
            .memory
            .insert((host_id.clone(), bot_id.clone()), facts);
        self.redraw_open();
    }

    /// The machine `host_id`'s name, or its id once it is gone.
    pub(crate) fn machine_name(&self, host_id: &HostId) -> String {
        self.state
            .borrow()
            .machines
            .iter()
            .find(|m| &m.host_id == host_id)
            .map_or_else(|| host_id.to_string(), |m| m.name.clone())
    }

    pub(crate) fn bot(&self, host_id: &HostId, bot_id: &BotId) -> Option<Bot> {
        self.state
            .borrow()
            .bots
            .get(host_id)?
            .list()
            .iter()
            .find(|bot| &bot.bot_id == bot_id)
            .cloned()
    }

    /// Draws the open bot's page afresh: what it shows changes with each change made there.
    fn redraw_open(&self) {
        let Some((host_id, bot_id, page)) = self.state.borrow().open.clone() else {
            return;
        };
        let groups: Vec<adw::PreferencesGroup> = {
            let mut found = Vec::new();
            let mut child = page.first_child();
            // A preferences page keeps its groups deep inside; collect them to remove.
            fn walk(widget: &gtk::Widget, out: &mut Vec<adw::PreferencesGroup>) {
                if let Some(group) = widget.downcast_ref::<adw::PreferencesGroup>() {
                    out.push(group.clone());
                    return;
                }
                let mut child = widget.first_child();
                while let Some(widget) = child {
                    walk(&widget, out);
                    child = widget.next_sibling();
                }
            }
            while let Some(widget) = child {
                walk(&widget, &mut found);
                child = widget.next_sibling();
            }
            found
        };
        for group in groups {
            page.remove(&group);
        }
        let machine = self
            .state
            .borrow()
            .machines
            .iter()
            .find(|m| m.host_id == host_id)
            .cloned();
        let Some(machine) = machine else {
            return;
        };
        let Some(bot) = self.bot(&host_id, &bot_id) else {
            let gone = adw::PreferencesGroup::builder()
                .description("The machine no longer runs this bot.")
                .build();
            page.add(&gone);
            return;
        };
        let status = self
            .state
            .borrow()
            .bots
            .get(&host_id)
            .and_then(|b| b.statuses.get(&bot_id).cloned());
        for group in BotPage::groups(self, &machine, &bot, status.as_ref()) {
            page.add(&group);
        }
    }

    /// Applies `change` to the bot as the machine has it, then lists the bots again.
    pub(crate) fn change(&self, host_id: &HostId, bot_id: &BotId, change: impl FnOnce(&mut Bot)) {
        let Some(mut bot) = self.bot(host_id, bot_id) else {
            return;
        };
        change(&mut bot);
        self.put(host_id, bot);
    }

    fn put(&self, host_id: &HostId, bot: Bot) {
        // Shown at once; the machine's list replaces it.
        if let Some(entry) = self.state.borrow_mut().bots.get_mut(host_id)
            && let Some(Ok(list)) = entry.bots.as_mut()
            && let Some(at) = list.iter().position(|b| b.bot_id == bot.bot_id)
        {
            list[at] = bot.clone();
        }
        self.redraw_open();
        let Some(reply) = self.send(host_id, CommandBody::PutBot { bot: Box::new(bot) }) else {
            return;
        };
        let page = self.clone();
        let host_id = host_id.clone();
        glib::spawn_future_local(async move {
            if let Err(err) = reply.await {
                page.state.borrow_mut().error = Some(err);
            } else {
                page.state.borrow_mut().error = None;
            }
            page.ask_bots(&host_id);
        });
    }

    fn remove(&self, host_id: &HostId, bot_id: &BotId) {
        let Some(reply) = self.send(
            host_id,
            CommandBody::RemoveBot {
                bot_id: bot_id.clone(),
            },
        ) else {
            return;
        };
        let page = self.clone();
        let host_id = host_id.clone();
        glib::spawn_future_local(async move {
            match reply.await {
                Ok(_) => page.pop_to_root(),
                Err(err) => {
                    let toast = page.state.borrow().toast.clone();
                    if let Some(toast) = toast {
                        toast(&err);
                    }
                }
            }
            page.ask_bots(&host_id);
        });
    }

    /// Adding a bot of `kind`: its machine, name and tokens. Saving puts the tokens into the
    /// machine's hub as machine-level secrets, in a set of the bot's own granted to the
    /// machine for its own use, then the bot on the machine. A device without a passkey has
    /// the hub ask your other devices to approve the secrets.
    // screen: add-bot
    pub fn add_bot(&self, anchor: &gtk::Button, kind: BotKind) {
        let machines = self.state.borrow().machines.clone();
        let targets: Vec<(HostId, String)> = bot_machines(&machines)
            .iter()
            .map(|m| (m.host_id.clone(), m.name.clone()))
            .collect();
        let names: Vec<&str> = targets.iter().map(|(_, name)| name.as_str()).collect();
        let machine = adw::ComboRow::builder()
            .title("Machine")
            .model(&gtk::StringList::new(&names))
            .build();
        let kinds = gtk::StringList::new(&["Slack", "Telegram"]);
        let chat = adw::ComboRow::builder()
            .title("Chat")
            .model(&kinds)
            .selected(u32::from(kind == BotKind::Telegram))
            .build();
        let name = adw::EntryRow::builder()
            .title("Name, as the chat shows it")
            .build();
        let token = adw::PasswordEntryRow::builder().title("Bot token").build();
        let app_token = adw::PasswordEntryRow::builder()
            .title("App-level token")
            .build();
        let fields = adw::PreferencesGroup::new();
        for row in [
            machine.upcast_ref::<gtk::Widget>(),
            chat.upcast_ref(),
            name.upcast_ref(),
            token.upcast_ref(),
            app_token.upcast_ref(),
        ] {
            fields.add(row);
        }
        let help = gtk::Label::builder()
            .wrap(true)
            .xalign(0.0)
            .use_markup(true)
            .build();
        help.add_css_class("dim-label");
        let message = gtk::Label::builder()
            .wrap(true)
            .xalign(0.0)
            .selectable(true)
            .visible(false)
            .build();
        let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
        content.append(&fields);
        content.append(&help);
        content.append(&message);
        let slack_help = "Create a Slack app at <a href=\"https://api.slack.com/apps?new_app=1\">\
                          api.slack.com/apps</a> with Socket Mode, install it to your \
                          workspace, then paste its bot token (xoxb-) and an app-level token \
                          (xapp-).";
        let telegram_help = "Ask <a href=\"https://t.me/BotFather\">BotFather</a> for a new bot, \
                             then paste the token it gives.";
        let kind_of = |chat: &adw::ComboRow| {
            if chat.selected() == 1 {
                BotKind::Telegram
            } else {
                BotKind::Slack
            }
        };
        let sync = {
            let (help, app_token) = (help.clone(), app_token.clone());
            move |chat: &adw::ComboRow| {
                let slack = kind_of(chat) == BotKind::Slack;
                help.set_label(if slack { slack_help } else { telegram_help });
                app_token.set_visible(slack);
            }
        };
        sync(&chat);
        chat.connect_selected_notify(move |chat| sync(chat));
        let dialog = adw::AlertDialog::builder()
            .heading(format!("Add a {} Bot", kind_label(kind)))
            .body(
                "The tokens go to the machine’s hub as its secrets, never shown again. Your \
                 other devices may ask you to approve it.",
            )
            .extra_child(&content)
            .default_response("add")
            .close_response("cancel")
            .build();
        dialog.add_responses(&[("cancel", "Cancel"), ("add", "Add bot")]);
        dialog.set_response_appearance("add", adw::ResponseAppearance::Suggested);
        let page = self.clone();
        dialog.connect_response(Some("add"), move |dialog, _| {
            dialog.set_can_close(false);
            let target = targets.get(machine.selected() as usize).cloned();
            let setup = BotSetup {
                kind: kind_of(&chat),
                name: name.text().trim().to_owned(),
                machine: target.clone().map(|(_, name)| name).unwrap_or_default(),
                token: token.text().trim().to_owned(),
                app_token: app_token.text().trim().to_owned(),
            };
            // The tokens leave the form before anything is sent.
            token.set_text("");
            app_token.set_text("");
            let (Some((host_id, _)), Ok(bot)) = (target, setup.bot()) else {
                let why = setup
                    .bot()
                    .err()
                    .unwrap_or_else(|| "Pick the machine that runs the bot.".to_owned());
                show(&message, &why, true);
                dialog.set_can_close(true);
                return;
            };
            show(&message, "Saving the tokens on the hub…", false);
            dialog.set_response_enabled("add", false);
            let page = page.clone();
            let dialog = dialog.clone();
            let message = message.clone();
            glib::spawn_future_local(async move {
                match page.save_bot(&host_id, bot, &setup).await {
                    Ok(()) => {
                        dialog.set_can_close(true);
                        dialog.force_close();
                        page.ask_bots(&host_id);
                    }
                    Err(err) => {
                        show(&message, &err, true);
                        dialog.set_can_close(true);
                        dialog.set_response_enabled("add", true);
                    }
                }
            });
        });
        dialog.present(Some(anchor));
    }

    /// Puts the bot's tokens on the hub that keeps `host_id`'s secrets, grants their set to
    /// it, then puts the bot on it.
    async fn save_bot(&self, host_id: &HostId, bot: Bot, setup: &BotSetup) -> Result<(), String> {
        let ask = |host: &HostId, command: CommandBody| {
            let reply = self.send(host, command);
            async move {
                match reply {
                    Some(reply) => reply.await,
                    None => Err("not connected".to_owned()),
                }
            }
        };
        let hub = self.secrets_hub(host_id, &ask(host_id, CommandBody::GetHubLink).await?)?;
        let CommandResult::Secrets { sets, .. } = ask(&hub, CommandBody::ListSecrets).await? else {
            return Err("the hub did not list its secrets".to_owned());
        };
        let set = setup.secret_set();
        if !sets.iter().any(|s| s.name == set) {
            ask(
                &hub,
                CommandBody::CreateSecretSet {
                    set: set.clone(),
                    assertion: None,
                },
            )
            .await?;
        }
        for (secret, value, what) in setup.tokens() {
            let value = SecretValue::new(value).ok_or("A token is empty or too long.")?;
            ask(
                &hub,
                CommandBody::PutSecret {
                    set: set.clone(),
                    name: secret.to_owned(),
                    description: format!(
                        "{} {what} token of the bot {}",
                        kind_label(setup.kind),
                        bot.name
                    ),
                    value,
                    assertion: None,
                },
            )
            .await?;
        }
        ask(
            &hub,
            CommandBody::GrantSecretSet {
                set,
                host_id: host_id.clone(),
                host_use: true,
                assertion: None,
            },
        )
        .await?;
        ask(host_id, CommandBody::PutBot { bot: Box::new(bot) }).await?;
        Ok(())
    }

    /// The paired hub that keeps `host_id`'s secrets, which this device owns.
    fn secrets_hub(&self, host_id: &HostId, link: &CommandResult) -> Result<HostId, String> {
        let CommandResult::HubLink { is_hub, hub, .. } = link else {
            return Err("the machine did not say where it backs up".to_owned());
        };
        if *is_hub {
            return Err("A hub runs no bots.".to_owned());
        }
        let Some(hub) = hub else {
            return Err(
                "The machine is linked to no hub, which keeps the bot’s tokens. Link it to one \
                 from the herder app on your Mac or iPhone."
                    .to_owned(),
            );
        };
        if !hub.secrets {
            return Err(
                "The machine fetches no secrets from its hub. Turn on Secrets for it \
                        from the herder app on your Mac or iPhone."
                    .to_owned(),
            );
        }
        let state = self.state.borrow();
        state
            .machines
            .iter()
            .find(|m| {
                m.fingerprint.eq_ignore_ascii_case(&hub.fingerprint)
                    && m.role == Some(Role::Owner)
                    && &m.host_id != host_id
            })
            .map(|m| m.host_id.clone())
            .ok_or_else(|| "Pair this device with the machine’s hub as its owner.".to_owned())
    }
}

/// "2 bots · 1 waiting for the hub": how many, then how many stand each way but connected;
/// empty while asking.
fn status_line(
    bots: &HashMap<HostId, MachineBots>,
    installed: &[InstalledBot],
    asking: bool,
) -> String {
    if asking {
        return String::new();
    }
    let elsewhere = installed.iter().filter(|b| b.reason.is_some()).count();
    let states: Vec<Option<BotState>> = bots
        .values()
        .flat_map(|list| {
            list.list()
                .iter()
                .map(|bot| list.statuses.get(&bot.bot_id).map(|s| s.state))
        })
        .collect();
    let mut parts = Vec::new();
    match states.len() {
        // With no bots it says nothing: Integrations is more than bots.
        0 => {}
        1 => parts.push("1 bot".to_owned()),
        n => parts.push(format!("{n} bots")),
    }
    for state in [
        BotState::Connecting,
        BotState::WaitingForHub,
        BotState::TokenRejected,
        BotState::Unsupported,
    ] {
        let count = states.iter().filter(|s| **s == Some(state)).count();
        if count > 0 {
            parts.push(format!("{count} {}", state_label(state).to_lowercase()));
        }
    }
    if elsewhere > 0 {
        parts.push(format!("{elsewhere} not managed from here"));
    }
    parts.join(" · ")
}

/// A bot being added, from the Add Bot form.
struct BotSetup {
    kind: BotKind,
    name: String,
    /// The machine's name, the bot's when it has none.
    machine: String,
    token: String,
    app_token: String,
}

impl BotSetup {
    const BOT_TOKEN: &str = "BOT_TOKEN";
    const APP_TOKEN: &str = "APP_TOKEN";

    fn bot_name(&self) -> &str {
        if self.name.is_empty() {
            &self.machine
        } else {
            &self.name
        }
    }

    /// The bot's id, from its name: lowercase letters, digits and single hyphens.
    fn bot_id(&self) -> String {
        let lower = self.bot_name().to_lowercase();
        let words: Vec<&str> = lower
            .split(|c: char| !c.is_ascii_lowercase() && !c.is_ascii_digit())
            .filter(|word| !word.is_empty())
            .collect();
        words.join("-").chars().take(48).collect()
    }

    fn secret_set(&self) -> String {
        format!("bot-{}", self.bot_id())
    }

    fn tokens(&self) -> Vec<(&'static str, String, &'static str)> {
        let mut tokens = vec![(Self::BOT_TOKEN, self.token.clone(), "bot")];
        if self.kind == BotKind::Slack {
            tokens.push((Self::APP_TOKEN, self.app_token.clone(), "app-level"));
        }
        tokens
    }

    /// The bot to put, or what is wrong with the form.
    fn bot(&self) -> Result<Bot, String> {
        if self.bot_id().is_empty() {
            return Err("Name the bot, as the chat shows it, such as trash-can.".to_owned());
        }
        if self.kind == BotKind::Slack {
            if !self.token.starts_with("xoxb-") {
                return Err("The bot token starts with xoxb-.".to_owned());
            }
            if !self.app_token.starts_with("xapp-") {
                return Err("The app-level token starts with xapp-.".to_owned());
            }
        } else if self.token.is_empty() {
            return Err("Enter the bot’s token.".to_owned());
        }
        let set = self.secret_set();
        Ok(Bot {
            bot_id: BotId::new(self.bot_id()),
            kind: self.kind,
            name: self.bot_name().to_owned(),
            token: SecretRef {
                set: Some(set.clone()),
                name: Self::BOT_TOKEN.to_owned(),
            },
            app_token: (self.kind == BotKind::Slack).then(|| SecretRef {
                set: Some(set.clone()),
                name: Self::APP_TOKEN.to_owned(),
            }),
            allow: Vec::new(),
            defaults: BotDefaults::default(),
            channel_bindings: Vec::new(),
            instructions: None,
        })
    }
}

fn show(message: &gtk::Label, text: &str, error: bool) {
    message.set_label(text);
    message.set_visible(true);
    if error {
        message.add_css_class("error");
    } else {
        message.remove_css_class("error");
    }
}

/// What a person may do with a bot, as a preset of [`BotUser`]'s five switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BotRole {
    Driver,
    Owner,
    Approver,
    Watcher,
    Custom,
}

impl BotRole {
    const PRESETS: [BotRole; 4] = [Self::Driver, Self::Owner, Self::Approver, Self::Watcher];

    /// The preset's switches: DM, channels, approve, notify, owner.
    fn switches(self) -> Option<(bool, bool, bool, bool, bool)> {
        match self {
            Self::Driver => Some((true, true, false, false, false)),
            Self::Owner => Some((true, true, true, false, true)),
            Self::Approver => Some((true, true, true, false, false)),
            Self::Watcher => Some((false, false, false, true, false)),
            Self::Custom => None,
        }
    }

    pub fn of(user: &BotUser) -> Self {
        let switches = (
            user.dm,
            user.channels,
            user.approve,
            user.notify,
            user.owner,
        );
        Self::PRESETS
            .into_iter()
            .find(|role| role.switches() == Some(switches))
            .unwrap_or(Self::Custom)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Driver => "Driver",
            Self::Owner => "Owner",
            Self::Approver => "Approver",
            Self::Watcher => "Watcher",
            Self::Custom => "Custom",
        }
    }

    fn apply(self, user: &mut BotUser) {
        if let Some((dm, channels, approve, notify, owner)) = self.switches() {
            user.dm = dm;
            user.channels = channels;
            user.approve = approve;
            user.notify = notify;
            user.owner = owner;
        }
    }
}

const LEGEND: &str = "Driver: starts sessions in DMs and channels. Approver: a driver who may \
                      also press Allow. Owner: an approver who also manages the bot from chat, \
                      binding channels and changing its memory. Watcher: only gets notified. \
                      Custom: any mix of a person's switches.";

/// Removing `bot` from `machine`, stated in full: what goes with it from the machine's config.
/// Its tokens stay in the hub and its sessions on the machine.
/// What removing a bot loses for good.
const BOT_REMOVAL_LOSS: &str = "herder deletes its settings. To bring it back, add the bot again and set up its people and channels anew.";

pub(crate) fn bot_removal(bot: &Bot, machine: &str) -> crate::design::DestructiveAction {
    let channels = bot.channel_bindings.len();
    let mut settings = Vec::new();
    if !bot.allow.is_empty() {
        settings.push(format!("its {}", people_count(bot.allow.len())));
    }
    match channels {
        0 => {}
        1 => settings.push("1 channel".to_owned()),
        n => settings.push(format!("{n} channels")),
    }
    if bot.instructions.is_some() {
        settings.push("its instructions".to_owned());
    }
    settings.push("its defaults for new threads".to_owned());
    let settings = match settings.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, [first])) => format!("{first} and {last}"),
        Some((last, rest)) => format!("{}, and {last}", rest.join(", ")),
        None => String::new(),
    };
    let kind = kind_label(bot.kind);
    crate::design::DestructiveAction {
        verb: "Remove".to_owned(),
        object: format!("{kind} bot"),
        identity: bot.name.clone(),
        detail: String::new(),
        scope: crate::design::Scope::Machine(machine.to_owned()),
        preposition: "from".to_owned(),
        consequences: vec![
            format!("It stops answering in {kind} now."),
            format!("Its settings: {settings}."),
        ],
        recovery: None,
        irreversible: Some(BOT_REMOVAL_LOSS.to_owned()),
    }
}

/// What a person may do, in a few words: "DMs, channels, approves".
fn abilities(user: &BotUser) -> String {
    let parts: Vec<&str> = [
        (user.dm, "DMs"),
        (user.channels, "channels"),
        (user.approve, "approves"),
        (user.notify, "notified"),
        (user.owner, "manages"),
    ]
    .into_iter()
    .filter_map(|(on, what)| on.then_some(what))
    .collect();
    match parts.as_slice() {
        [] => "Nothing yet".to_owned(),
        ["DMs"] => "DMs only".to_owned(),
        _ => {
            let line = parts.join(", ");
            let mut chars = line.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect())
                .unwrap_or_default()
        }
    }
}

/// A bot's page, in the settings pattern: what needs fixing, a row per person with their
/// role, what new threads run on, about it, then removing it. Each change applies as made.
// screen: bot-page
struct BotPage;

impl BotPage {
    fn groups(
        integrations: &IntegrationsPage,
        machine: &Machine,
        bot: &Bot,
        status: Option<&BotStatus>,
    ) -> Vec<adw::PreferencesGroup> {
        let mut groups = Vec::new();
        let host_id = machine.host_id.clone();
        let bot_id = bot.bot_id.clone();

        let top = adw::PreferencesGroup::new();
        let summary = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&bot.name))
            .subtitle(glib::markup_escape_text(&format!(
                "{} bot on {} · {}",
                kind_label(bot.kind),
                machine.name,
                people_count(bot.allow.len())
            )))
            .build();
        summary.add_prefix(&logo(kind_logo(bot.kind), 36));
        if let Some(status) = status {
            let state = gtk::Label::new(Some(state_label(status.state)));
            state.add_css_class("dim-label");
            summary.add_suffix(&state);
        }
        top.add(&summary);
        // The summary says the state; the row says what to do, and why.
        if let Some(status) = status
            && let (Some(action), Some(fix)) = (state_action(status.state), state_fix(status.state))
        {
            let attention = adw::ActionRow::builder()
                .title(action)
                .subtitle(fix)
                .subtitle_lines(0)
                .build();
            // Only the glyph carries the colour; the row stays neutral.
            let glyph = gtk::Image::from_icon_name("dialog-warning-symbolic");
            glyph.add_css_class("warning");
            attention.add_prefix(&glyph);
            top.add(&attention);
        }
        if let Some(error) = integrations.state.borrow().error.clone() {
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(&error))
                .title_lines(0)
                .build();
            row.add_css_class("error");
            top.add(&row);
        }
        groups.push(top);

        // People.
        let add = crate::design::button("Add…", crate::design::Kind::Secondary);
        add.set_tooltip_text(Some("Add person"));
        let page = integrations.clone();
        let (host, id) = (host_id.clone(), bot_id.clone());
        add.connect_clicked(move |button| page.add_person(button, &host, &id));
        let people = crate::design::group("People", Some(&add));
        if bot.allow.is_empty() {
            let row = adw::ActionRow::builder()
                .title("No one yet. The bot answers only the people listed here.")
                .title_lines(0)
                .build();
            row.add_css_class("dim-label");
            people.add(&row);
        } else if !bot.allow.iter().any(|user| user.owner) {
            let row = adw::ActionRow::builder()
                .title("No owner")
                .subtitle(
                    "Anyone driving the bot can rebind its channels and change its memory. Make \
                     someone an owner.",
                )
                .subtitle_lines(0)
                .build();
            // Only the glyph carries the colour; the row stays neutral.
            let glyph = gtk::Image::from_icon_name("dialog-warning-symbolic");
            glyph.add_css_class("warning");
            row.add_prefix(&glyph);
            people.add(&row);
        }
        for user in &bot.allow {
            let role = BotRole::of(user);
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(&user.display_name))
                .subtitle(if role == BotRole::Custom {
                    abilities(user)
                } else {
                    String::new()
                })
                .activatable(true)
                .build();
            let page = integrations.clone();
            let (host, id, person) = (
                host_id.clone(),
                bot_id.clone(),
                user.external_user_id.clone(),
            );
            row.connect_activated(move |row| {
                if let Some(sheet) = crate::bots::person_sheet(&page, &host, &id, &person) {
                    sheet.present(Some(row));
                }
            });
            let mut labels: Vec<&str> = BotRole::PRESETS.iter().map(|r| r.label()).collect();
            if role == BotRole::Custom {
                labels.push(BotRole::Custom.label());
            }
            let pick = gtk::DropDown::from_strings(&labels);
            pick.set_valign(gtk::Align::Center);
            pick.set_tooltip_text(Some(&format!("Role of {}\n\n{LEGEND}", user.display_name)));
            pick.set_selected(
                BotRole::PRESETS
                    .iter()
                    .position(|r| *r == role)
                    .unwrap_or(BotRole::PRESETS.len()) as u32,
            );
            let page = integrations.clone();
            let (host, id, person) = (
                host_id.clone(),
                bot_id.clone(),
                user.external_user_id.clone(),
            );
            pick.connect_selected_notify(move |pick| {
                let Some(role) = BotRole::PRESETS.get(pick.selected() as usize).copied() else {
                    return;
                };
                if role == BotRole::of_id(&page, &host, &id, &person) {
                    return;
                }
                page.change(&host, &id, |bot| {
                    if let Some(user) = bot.allow.iter_mut().find(|u| u.external_user_id == person)
                    {
                        role.apply(user);
                    }
                });
            });
            row.add_suffix(&pick);
            row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
            people.add(&row);
        }
        groups.push(people);

        let knowledge = adw::PreferencesGroup::builder()
            .title("Instructions &amp; memory")
            .build();
        let rows = [
            (
                "Instructions",
                crate::bots::instructions_summary(bot.instructions.as_deref()),
            ),
            (
                "Memory",
                crate::bots::memory_summary(&integrations.memory(&host_id, &bot_id)),
            ),
        ];
        for (title, value) in rows {
            let row = adw::ActionRow::builder()
                .title(title)
                .activatable(true)
                .build();
            let value = gtk::Label::builder()
                .label(&value)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(36)
                .build();
            value.add_css_class("dim-label");
            row.add_suffix(&value);
            row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
            let page = integrations.clone();
            let (host, id) = (host_id.clone(), bot_id.clone());
            row.connect_activated(move |row| {
                if let Some(sheet) = crate::bots::KnowledgeSheet::open(&page, &host, &id) {
                    sheet.present(Some(row));
                }
            });
            knowledge.add(&row);
        }
        groups.push(knowledge);

        groups.push(Self::new_threads(integrations, machine, bot));

        // About.
        let about = adw::PreferencesGroup::builder().title("About").build();
        let mut facts = vec![
            ("Bot id", bot.bot_id.to_string()),
            ("Machine", machine.name.clone()),
            ("Bot token", bot.token.to_string()),
        ];
        if let Some(app) = &bot.app_token {
            facts.push(("App token", app.to_string()));
        }
        if let Some(error) = status.and_then(|status| status.last_error.as_ref()) {
            facts.push(("Last error", error.message.clone()));
        }
        for (label, value) in facts {
            let row = adw::ActionRow::builder()
                .title(label)
                .subtitle(glib::markup_escape_text(&value))
                .subtitle_selectable(true)
                .subtitle_lines(0)
                .build();
            row.add_css_class("property");
            about.add(&row);
        }
        groups.push(about);

        let danger = adw::PreferencesGroup::new();
        let remove = adw::ActionRow::builder()
            .title("Remove bot")
            .subtitle(format!("The {} app stays installed", kind_label(bot.kind)))
            .build();
        let button = crate::design::button("Remove…", crate::design::Kind::Danger);
        let page = integrations.clone();
        let (host, id) = (host_id.clone(), bot_id.clone());
        let (removed, machine_name) = (bot.clone(), machine.name.clone());
        button.connect_clicked(move |button| {
            let page = page.clone();
            let (host, id) = (host.clone(), id.clone());
            crate::design::confirm_destructive(
                button,
                &bot_removal(&removed, &machine_name),
                move || page.remove(&host, &id),
            );
        });
        remove.add_suffix(&button);
        danger.add(&remove);
        groups.push(danger);
        groups
    }

    /// What a new thread runs on: its project, provider, model and permissions, each "as new
    /// sessions pick" when unset.
    fn new_threads(
        integrations: &IntegrationsPage,
        machine: &Machine,
        bot: &Bot,
    ) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::builder()
            .title("New threads")
            .build();
        let defaults = bot.defaults.clone();
        let host_id = machine.host_id.clone();
        let bot_id = bot.bot_id.clone();

        let combo = |title: &str, subtitle: Option<&str>, labels: &[String], at: usize| {
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            let row = adw::ComboRow::builder()
                .title(title)
                .model(&gtk::StringList::new(&labels))
                .selected(at as u32)
                .build();
            if let Some(subtitle) = subtitle {
                row.set_subtitle(subtitle);
            }
            row
        };

        // Project.
        let projects: Vec<_> = machine.projects.clone();
        let mut labels = vec!["None, a chat".to_owned()];
        labels.extend(projects.iter().map(|p| p.name.clone()));
        let at = defaults
            .project_id
            .as_ref()
            .and_then(|id| projects.iter().position(|p| &p.project_id == id))
            .map_or(0, |at| at + 1);
        let project = combo(
            "Project",
            Some("When the channel has none of its own"),
            &labels,
            at,
        );
        let page = integrations.clone();
        let (host, id) = (host_id.clone(), bot_id.clone());
        project.connect_selected_notify(move |row| {
            let picked = (row.selected() as usize)
                .checked_sub(1)
                .and_then(|at| projects.get(at))
                .map(|p| p.project_id.clone());
            page.change(&host, &id, |bot| bot.defaults.project_id = picked);
        });
        group.add(&project);

        // Provider.
        let mut providers: Vec<Provider> = Vec::new();
        for account in &machine.accounts {
            if !providers.contains(&account.provider) {
                providers.push(account.provider.clone());
            }
        }
        if let Some(provider) = &defaults.provider
            && !providers.contains(provider)
        {
            providers.push(provider.clone());
        }
        let mut labels = vec!["Default".to_owned()];
        labels.extend(providers.iter().map(provider_name));
        let at = defaults
            .provider
            .as_ref()
            .and_then(|p| providers.iter().position(|q| q == p))
            .map_or(0, |at| at + 1);
        let provider = combo("Provider", None, &labels, at);
        let page = integrations.clone();
        let (host, id) = (host_id.clone(), bot_id.clone());
        let picks = providers.clone();
        provider.connect_selected_notify(move |row| {
            let picked = (row.selected() as usize)
                .checked_sub(1)
                .and_then(|at| picks.get(at))
                .cloned();
            page.change(&host, &id, |bot| {
                bot.defaults.provider = picked;
                bot.defaults.account_ids.clear();
                bot.defaults.model = None;
            });
        });
        group.add(&provider);

        // Model, of the provider's catalog.
        let models: Vec<(String, String)> = defaults
            .provider
            .as_ref()
            .and_then(herder_client_core::catalog_entry)
            .map(|entry| {
                entry
                    .models
                    .iter()
                    .map(|m| (m.id.to_owned(), m.name.to_owned()))
                    .collect()
            })
            .unwrap_or_default();
        let mut models = models;
        if let Some(model) = &defaults.model
            && !models.iter().any(|(id, _)| id == model)
        {
            models.push((model.clone(), model.clone()));
        }
        let mut labels = vec!["Provider’s default".to_owned()];
        labels.extend(models.iter().map(|(_, name)| name.clone()));
        let at = defaults
            .model
            .as_ref()
            .and_then(|m| models.iter().position(|(id, _)| id == m))
            .map_or(0, |at| at + 1);
        let model = combo("Model", None, &labels, at);
        model.set_sensitive(defaults.provider.is_some());
        let page = integrations.clone();
        let (host, id) = (host_id.clone(), bot_id.clone());
        model.connect_selected_notify(move |row| {
            let picked = (row.selected() as usize)
                .checked_sub(1)
                .and_then(|at| models.get(at))
                .map(|(id, _)| id.clone());
            page.change(&host, &id, |bot| bot.defaults.model = picked);
        });
        group.add(&model);

        // Permissions.
        const MODES: [PermissionMode; 4] = [
            PermissionMode::ReadOnly,
            PermissionMode::Ask,
            PermissionMode::AutoEdit,
            PermissionMode::FullAccess,
        ];
        let mut labels = vec!["Default".to_owned()];
        labels.extend(MODES.iter().map(|m| mode_label(*m).to_owned()));
        let at = defaults
            .permission_mode
            .and_then(|m| MODES.iter().position(|n| *n == m))
            .map_or(0, |at| at + 1);
        let mode = combo(
            "Permissions",
            Some("What agents may do without asking"),
            &labels,
            at,
        );
        let page = integrations.clone();
        let (host, id) = (host_id, bot_id);
        mode.connect_selected_notify(move |row| {
            let picked = (row.selected() as usize)
                .checked_sub(1)
                .and_then(|at| MODES.get(at))
                .copied();
            page.change(&host, &id, |bot| bot.defaults.permission_mode = picked);
        });
        group.add(&mode);
        group
    }
}

impl BotRole {
    /// The role of `person` on the bot as the page has it now.
    fn of_id(page: &IntegrationsPage, host_id: &HostId, bot_id: &BotId, person: &str) -> Self {
        page.bot(host_id, bot_id)
            .and_then(|bot| {
                bot.allow
                    .iter()
                    .find(|u| u.external_user_id == person)
                    .map(Self::of)
            })
            .unwrap_or(Self::Custom)
    }
}

impl IntegrationsPage {
    /// Adds a person to the bot: their member ID, which the chat does not list for the bot,
    /// and name. They start as an approver, and an owner when they are the bot's first.
    fn add_person(&self, anchor: &impl IsA<gtk::Widget>, host_id: &HostId, bot_id: &BotId) {
        let member = adw::EntryRow::builder().title("Member ID").build();
        member.add_css_class("monospace");
        let name = adw::EntryRow::builder()
            .title("Name")
            .activates_default(true)
            .build();
        let rows = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .build();
        rows.add_css_class("boxed-list");
        rows.append(&member);
        rows.append(&name);
        let message = gtk::Label::builder()
            .wrap(true)
            .xalign(0.0)
            .visible(false)
            .build();
        let fields = gtk::Box::new(gtk::Orientation::Vertical, 6);
        fields.append(&rows);
        fields.append(&message);
        let dialog = adw::AlertDialog::builder()
            .heading("Add person")
            .body("In Slack, open their profile, then ⋯ › Copy member ID.")
            .extra_child(&fields)
            .default_response("add")
            .close_response("cancel")
            .build();
        dialog.add_responses(&[("cancel", "Cancel"), ("add", "Add")]);
        dialog.set_response_appearance("add", adw::ResponseAppearance::Suggested);
        let page = self.clone();
        let (host, id) = (host_id.clone(), bot_id.clone());
        dialog.connect_response(Some("add"), move |dialog, _| {
            let people = page
                .bot(&host, &id)
                .map(|bot| bot.allow)
                .unwrap_or_default();
            match person(&member.text(), &name.text(), &people) {
                Ok(user) => page.change(&host, &id, |bot| bot.allow.push(user)),
                Err(why) => {
                    dialog.set_can_close(false);
                    show(&message, &why, true);
                    let dialog = dialog.clone();
                    glib::idle_add_local_once(move || dialog.set_can_close(true));
                }
            }
        });
        dialog.present(Some(anchor));
    }
}

/// The person a member ID and name make: every switch but Notify on, and Owner too when they
/// are the bot's first.
fn person(member: &str, name: &str, people: &[BotUser]) -> Result<BotUser, String> {
    let id = member.trim().to_uppercase();
    let name = name.trim();
    if id.is_empty() || name.is_empty() {
        return Err("Give their member ID and name.".to_owned());
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    {
        return Err(
            "A member ID is letters and digits, such as U012AB3CD: Slack shows it in their \
             profile, under ⋯ › Copy member ID."
                .to_owned(),
        );
    }
    if people.iter().any(|u| u.external_user_id == id) {
        return Err(format!("{id} is on the list already."));
    }
    Ok(BotUser {
        external_user_id: id,
        display_name: name.to_owned(),
        dm: true,
        channels: true,
        approve: true,
        notify: false,
        owner: people.is_empty(),
        user_id: None,
    })
}

fn provider_name(provider: &Provider) -> String {
    herder_client_core::catalog_entry(provider).map_or_else(
        || provider.as_str().to_owned(),
        |e| e.display_name.to_owned(),
    )
}

pub fn mode_label(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::ReadOnly => "Read only",
        PermissionMode::Ask => "Ask",
        PermissionMode::AutoEdit => "Auto edit",
        PermissionMode::FullAccess => "Full access",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bots_id_comes_from_its_name_and_its_tokens_are_checked() {
        let mut setup = BotSetup {
            kind: BotKind::Slack,
            name: "Trash Can!".to_owned(),
            machine: "studio".to_owned(),
            token: "xoxb-1".to_owned(),
            app_token: "nope".to_owned(),
        };
        assert_eq!(setup.bot_id(), "trash-can");
        assert_eq!(
            setup.bot().err().as_deref(),
            Some("The app-level token starts with xapp-.")
        );
        setup.app_token = "xapp-1".to_owned();
        let bot = setup.bot().expect("a bot");
        assert_eq!(bot.token.to_string(), "bot-trash-can/BOT_TOKEN");
        assert_eq!(
            bot.app_token.map(|t| t.to_string()).as_deref(),
            Some("bot-trash-can/APP_TOKEN")
        );
        setup.name.clear();
        assert_eq!(setup.bot_id(), "studio");
    }

    #[test]
    fn removing_a_bot_says_its_settings_are_lost_for_good() {
        let setup = BotSetup {
            kind: BotKind::Slack,
            name: "trash-can".to_owned(),
            machine: "studio".to_owned(),
            token: "xoxb-1".to_owned(),
            app_token: "xapp-1".to_owned(),
        };
        let mut bot = setup.bot().expect("a bot");
        bot.bot_id = BotId::new("bot-01");
        bot.channel_bindings.push(herder_protocol::ChannelBinding {
            channel_id: "C04WEB0001".to_owned(),
            project_id: herder_protocol::ProjectId::new("web"),
        });
        let removal = bot_removal(&bot, "studio");
        assert_eq!(removal.title(), "Remove this Slack bot?");
        assert_eq!(removal.irreversible_message(), BOT_REMOVAL_LOSS);
        // Its id is internal: the dialog names it by name alone.
        assert_eq!(removal.detail, "");
        assert_eq!(
            removal.consequences[1],
            "Its settings: 1 channel and its defaults for new threads."
        );
    }

    #[test]
    fn a_persons_switches_read_as_a_role() {
        let mut user = person("u012", "Sam", &[]).expect("a person");
        assert_eq!(BotRole::of(&user), BotRole::Owner);
        BotRole::Watcher.apply(&mut user);
        assert_eq!(BotRole::of(&user), BotRole::Watcher);
        user.dm = true;
        assert_eq!(BotRole::of(&user), BotRole::Custom);
        assert_eq!(abilities(&user), "DMs, notified");
        assert!(person("U012", "Kim", std::slice::from_ref(&user)).is_err());
    }
}
