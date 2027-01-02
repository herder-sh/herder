//! Providers, as the Mac's `ProvidersView` and the web's: every machine's accounts grouped by
//! provider and login (the accounts of one provider with the same email share one login, and
//! so its limits), what needs signing in again, and each login's page (`AccountPage`): its
//! limits, the machines it is on, its place in rotation and removing it from a machine.
//!
//! Signing in again runs the provider's own CLI in a login terminal on the machine, as the
//! apps do: this app shows what it prints, the link to open and a field for the code it asks
//! for; the login, and its token, stay in the CLI's config dir on the machine.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use herder_client_core::{ConnectionState, Machine};
use herder_protocol::{Account, AccountId, HostId, Provider, Role, Timestamp};

use crate::design::{self, Kind};
use crate::draft::provider_name;

/// The providers listed first, in this order, as the apps list them.
const ORDER: [&str; 4] = ["claude", "codex", "cursor", "opencode"];

/// What the Providers page says first.
pub const INTRO: &str = "herder moves a session to the next account when one runs out. A hub \
                         login works on every machine of its hub; a machine login only on its \
                         own machine.";

/// One account of a login, on one machine.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub host_id: HostId,
    pub machine: String,
    pub account: Account,
    /// Whether you own the machine: only an owner changes its accounts.
    pub owner: bool,
    pub connected: bool,
}

impl Place {
    /// Whether the provider reported it logged out; an endpoint has no login to sign in to.
    pub fn signed_out(&self) -> bool {
        self.account.needs_login.is_some() && self.account.endpoint.is_none()
    }

    /// Whether you can sign it in again, change or remove it from here.
    pub fn manageable(&self) -> bool {
        self.owner && self.connected
    }

    /// How the login stands on this machine: "Signed in", "Signed out · 3 hr. ago",
    /// "Not connected"; and whether that needs you.
    pub fn state(&self, now: Timestamp) -> (String, bool) {
        if let Some(since) = self.account.needs_login.filter(|_| self.signed_out()) {
            return (
                format!("Signed out · {}", crate::hub_page::ago(since, now)),
                true,
            );
        }
        if !self.connected {
            return ("Not connected".to_owned(), false);
        }
        let word = if self.account.endpoint.is_some() {
            "Ready"
        } else {
            "Signed in"
        };
        (word.to_owned(), false)
    }

    /// Where its login lives there: its config dir, or the provider's default.
    pub fn directory(&self) -> String {
        if self.account.endpoint.is_some() || self.account.hub_login.is_some() {
            return self.account.account_id.to_string();
        }
        self.account
            .config_dir
            .clone()
            .unwrap_or_else(|| "default".to_owned())
    }
}

/// A limit window as a login reports it: its name in words, how much is used, and when it
/// resets.
#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    pub name: String,
    pub used: f64,
    pub resets_at: Option<Timestamp>,
}

/// How a login stands, as a word; only one signed out needs you.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Ready,
    SignedOut,
    AtLimit,
    Fallback,
}

impl State {
    pub fn word(self) -> &'static str {
        match self {
            State::Ready => "Ready",
            State::SignedOut => "Signed out",
            State::AtLimit => "At limit",
            State::Fallback => "Fallback",
        }
    }
}

/// A login: the accounts of one provider with the same email, or else the same label, on
/// every machine that has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Login {
    pub provider: Provider,
    /// The email it is signed in as, else its label.
    pub title: String,
    pub places: Vec<Place>,
}

/// What tells a login apart: its provider and title.
pub type LoginKey = (Provider, String);

impl Login {
    pub fn key(&self) -> LoginKey {
        (self.provider.clone(), self.title.clone())
    }

    /// Its label, when it says more than its title.
    fn label(&self) -> Option<&str> {
        let label = &self.places.first()?.account.label;
        (!label.eq_ignore_ascii_case(&self.title)).then_some(label.as_str())
    }

    /// What kind of login it is: one of a hub's, an API server, or a machine's own.
    pub fn kind(&self) -> &'static str {
        let Some(first) = self.places.first() else {
            return "Machine login";
        };
        if first.account.hub_login.is_some() || first.account.provided_by_hub.is_some() {
            "Hub login"
        } else if first.account.endpoint.is_some() {
            "Endpoint"
        } else {
            "Machine login"
        }
    }

    /// The machines it is on, by name.
    pub fn machines(&self) -> String {
        self.places
            .iter()
            .map(|p| p.machine.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Its row's second line: "Machine login · main · trash-can-01, work-mbp".
    pub fn line(&self) -> String {
        let machines = self.machines();
        [Some(self.kind()), self.label(), Some(machines.as_str())]
            .into_iter()
            .flatten()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// Its page's summary, as the Mac's: "Claude · main · on 2 machines · primary".
    pub fn summary(&self) -> String {
        let on = match self.places.len() {
            1 => "on 1 machine".to_owned(),
            n => format!("on {n} machines"),
        };
        let fallback: Vec<&str> = self
            .places
            .iter()
            .filter(|p| p.account.fallback)
            .map(|p| p.machine.as_str())
            .collect();
        let rotation = if fallback.is_empty() {
            "primary".to_owned()
        } else if fallback.len() == self.places.len() {
            "fallback".to_owned()
        } else {
            format!("fallback on {}", fallback.join(", "))
        };
        let provider = provider_name(&self.provider);
        let kind = match self.kind() {
            "Machine login" => None,
            kind => Some(kind.to_lowercase()),
        };
        [Some(provider.as_str()), self.label(), kind.as_deref()]
            .into_iter()
            .flatten()
            .chain([on.as_str(), rotation.as_str()])
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// Its limit windows, the most used of each across its machines: Session, then Weekly,
    /// then any other.
    pub fn windows(&self) -> Vec<Window> {
        let mut windows: Vec<Window> = Vec::new();
        for usage in self.places.iter().flat_map(|p| &p.account.usage) {
            let name = window_name(&usage.window);
            match windows.iter_mut().find(|w| w.name == name) {
                Some(window) if usage.used_percent > window.used => {
                    window.used = usage.used_percent;
                    window.resets_at = usage.resets_at;
                }
                Some(_) => {}
                None => windows.push(Window {
                    name,
                    used: usage.used_percent,
                    resets_at: usage.resets_at,
                }),
            }
        }
        let rank = |name: &str| match name {
            "Session" => 0,
            "Weekly" => 1,
            _ => 2,
        };
        windows.sort_by_key(|w| rank(&w.name));
        windows
    }

    /// The window closest to its limit.
    pub fn tightest(&self) -> Option<Window> {
        self.windows()
            .into_iter()
            .max_by(|a, b| a.used.total_cmp(&b.used))
    }

    /// The machines it is signed out on.
    pub fn signed_out(&self) -> Vec<&Place> {
        self.places.iter().filter(|p| p.signed_out()).collect()
    }

    /// How it stands: signed out somewhere, out of a window, fallback-only, else ready.
    pub fn state(&self) -> State {
        if !self.signed_out().is_empty() {
            State::SignedOut
        } else if self.tightest().is_some_and(|w| w.used.round() >= 100.0) {
            State::AtLimit
        } else if self.places.iter().any(|p| p.account.fallback) {
            State::Fallback
        } else {
            State::Ready
        }
    }

    /// Whether it is fallback-only on every machine you can change it on.
    pub fn fallback(&self) -> bool {
        let editable: Vec<&Place> = self.editable().collect();
        !editable.is_empty() && editable.iter().all(|p| p.account.fallback)
    }

    /// The places whose settings you can change here: a hub's logins are set on the hub.
    pub fn editable(&self) -> impl Iterator<Item = &Place> {
        self.places
            .iter()
            .filter(|p| p.manageable() && p.account.hub_login.is_none())
    }
}

/// A provider with its logins.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub provider: Provider,
    pub logins: Vec<Login>,
}

/// A usage window's name in words, as the Mac's: "five_hour" is the Session, "seven_day" the
/// Weekly; never the provider's own id.
pub fn window_name(window: &str) -> String {
    match window {
        "five_hour" => "Session".to_owned(),
        "seven_day" | "weekly" => "Weekly".to_owned(),
        "daily" => "Daily".to_owned(),
        other => {
            if let Some(model) = other.strip_prefix("seven_day_") {
                return format!("Weekly · {}", capitalized(&model.replace('_', " ")));
            }
            if let Some(window) = other.strip_prefix("limit.") {
                return format!("{} · limit", window_name(window));
            }
            capitalized(&other.replace('_', " "))
        }
    }
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// How much of a window is used, in the apps' words: "38% used".
pub fn used(percent: f64) -> String {
    format!("{}% used", percent.clamp(0.0, 100.0).round())
}

/// When a window resets, from now: "Resets in 2 h 10 min".
pub fn resets(at: Option<Timestamp>, now: Timestamp) -> String {
    let Some(at) = at else {
        return String::new();
    };
    let seconds = (at.as_second() - now.as_second()).max(0);
    let (days, hours, minutes) = (
        seconds / 86_400,
        seconds % 86_400 / 3600,
        seconds % 3600 / 60,
    );
    let left = if days > 0 {
        format!("{days} d {hours} h")
    } else if hours > 0 {
        format!("{hours} h {minutes} min")
    } else {
        format!("{} min", minutes.max(1))
    };
    format!("Resets in {left}")
}

/// What a signed-out account's callout says: "Claude · ops@example.com is signed out on
/// trash-can-01".
pub fn signed_out_title(login: &Login, place: &Place) -> String {
    format!(
        "{} · {} is signed out on {}",
        provider_name(&login.provider),
        login.title,
        place.machine
    )
}

/// Why it matters: "Sessions there fail until it signs in again · signed out 3 hr. ago".
pub fn signed_out_detail(since: Option<Timestamp>, now: Timestamp) -> String {
    let fails = "Sessions there fail until it signs in again";
    match since {
        Some(since) => format!("{fails} · signed out {}", crate::hub_page::ago(since, now)),
        None => fails.to_owned(),
    }
}

/// Every login of every machine that runs sessions, grouped by provider, Claude, Codex,
/// Cursor and OpenCode first, each login by its title. A machine's proxy to its hub's logins
/// is left out: those are the hub's.
pub fn groups(machines: &[Machine]) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for machine in machines.iter().filter(|m| m.hosts.is_empty()) {
        for account in machine.accounts.iter().filter(|a| !a.hub_proxy) {
            let title = account
                .email
                .clone()
                .filter(|e| !e.is_empty())
                .unwrap_or_else(|| account.label.clone());
            let place = Place {
                host_id: machine.host_id.clone(),
                machine: machine.name.clone(),
                account: account.clone(),
                owner: machine.role == Some(Role::Owner),
                connected: machine.connection == ConnectionState::Connected,
            };
            let at = match groups.iter().position(|g| g.provider == account.provider) {
                Some(at) => at,
                None => {
                    groups.push(Group {
                        provider: account.provider.clone(),
                        logins: Vec::new(),
                    });
                    groups.len() - 1
                }
            };
            let logins = &mut groups[at].logins;
            match logins.iter_mut().find(|l| l.title == title) {
                Some(login) => login.places.push(place),
                None => logins.push(Login {
                    provider: account.provider.clone(),
                    title,
                    places: vec![place],
                }),
            }
        }
    }
    let rank = |provider: &Provider| {
        ORDER
            .iter()
            .position(|p| *p == provider.as_str())
            .unwrap_or(ORDER.len())
    };
    groups.sort_by_key(|g| (rank(&g.provider), g.provider.as_str().to_owned()));
    for group in &mut groups {
        group.logins.sort_by_key(|l| l.title.to_lowercase());
    }
    groups
}

/// The login `key` names, as `machines` list it now.
pub fn find(machines: &[Machine], key: &LoginKey) -> Option<Login> {
    groups(machines)
        .into_iter()
        .flat_map(|g| g.logins)
        .find(|login| &login.key() == key)
}

/// Acts on a place's account, over the widget that asked.
pub type PlaceAction = Rc<dyn Fn(&gtk::Widget, &Place)>;
/// Signs a login's account on a place in again, over the widget that asked.
pub type SignIn = Rc<dyn Fn(&gtk::Widget, &Login, &Place)>;
/// Makes the login of a key fallback-only, or primary.
pub type SetFallback = Rc<dyn Fn(&LoginKey, bool)>;

/// The login holding any of `accounts`, each by its machine and id: how a page follows its
/// login when the login's title changes, as when its email is reported.
pub fn find_holding(machines: &[Machine], accounts: &[(HostId, AccountId)]) -> Option<Login> {
    groups(machines)
        .into_iter()
        .flat_map(|g| g.logins)
        .find(|login| {
            login
                .places
                .iter()
                .any(|p| accounts.contains(&(p.host_id.clone(), p.account.account_id.clone())))
        })
}

impl Login {
    /// Its accounts, each by its machine and id.
    pub fn accounts(&self) -> Vec<(HostId, AccountId)> {
        self.places
            .iter()
            .map(|p| (p.host_id.clone(), p.account.account_id.clone()))
            .collect()
    }
}

/// What Providers and an account's page do.
#[derive(Clone)]
pub struct Actions {
    /// Opens a login's page.
    pub open: Rc<dyn Fn(&LoginKey)>,
    /// Opens a machine's page.
    pub open_machine: Rc<dyn Fn(&HostId)>,
    /// Signs the account of a place in again, over the widget.
    pub sign_in: SignIn,
    /// Asks, then removes the account of a place from its machine.
    pub remove: PlaceAction,
    /// Makes the login fallback-only, or primary, on every machine you can change it on.
    pub set_fallback: SetFallback,
}

/// A usage meter in the neutral grey, then "38% used", as the Mac's `HeadroomMeter`.
fn meter(percent: f64) -> gtk::Box {
    let meter = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    meter.set_valign(gtk::Align::Center);
    let track = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    track.add_css_class("ds-track");
    track.set_size_request(44, 4);
    track.set_valign(gtk::Align::Center);
    let fill = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    fill.add_css_class("ds-fill");
    // Neutral at every level: only what needs you is coloured.
    let clamped = percent.clamp(0.0, 100.0);
    // 44 px at most: the cast cannot truncate.
    #[expect(clippy::cast_possible_truncation, reason = "at most 44")]
    fill.set_size_request((44.0 * clamped / 100.0).round() as i32, 4);
    fill.set_halign(gtk::Align::Start);
    track.append(&fill);
    meter.append(&track);
    let figure = gtk::Label::new(Some(&used(percent)));
    figure.add_css_class("dim-label");
    figure.add_css_class("numeric");
    figure.set_width_chars(9);
    figure.set_xalign(1.0);
    meter.append(&figure);
    meter
}

/// A state's word: the attention dot before it when it needs you, plain grey words otherwise.
fn state_word(word: &str, needs_you: bool) -> gtk::Widget {
    if needs_you {
        design::status(word, design::Tone::Warning).upcast()
    } else {
        let label = gtk::Label::new(Some(word));
        label.add_css_class("dim-label");
        label.set_valign(gtk::Align::Center);
        label.upcast()
    }
}

/// A text action, as a link in a row: "Sign in again".
fn text_action(label: &str) -> gtk::Button {
    let button = design::button(label, Kind::Ghost);
    button.add_css_class("accent");
    button
}

/// A row saying a login is signed out on a machine, with Sign in again for its owner.
fn signed_out_row(
    login: &Login,
    place: &Place,
    actions: &Actions,
    now: Timestamp,
) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(&signed_out_title(login, place)))
        .subtitle(glib::markup_escape_text(&signed_out_detail(
            place.account.needs_login,
            now,
        )))
        .title_lines(0)
        .subtitle_lines(0)
        .build();
    // Only the dot carries the colour; the row stays neutral.
    let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    dot.add_css_class("ds-dot");
    dot.add_css_class("warning");
    dot.set_valign(gtk::Align::Center);
    row.add_prefix(&dot);
    let again = text_action("Sign in again");
    if !place.owner {
        again.set_sensitive(false);
        again.set_tooltip_text(Some("Only the machine’s owner can sign in on it."));
    } else if !place.connected {
        again.set_sensitive(false);
        again.set_tooltip_text(Some(&format!("{} is not connected.", place.machine)));
    }
    let (act, login, place) = (Rc::clone(&actions.sign_in), login.clone(), place.clone());
    again.connect_clicked(move |button| act(button.upcast_ref(), &login, &place));
    row.add_suffix(&again);
    row
}

/// A group's title with its count in the quiet grey: "Claude 3".
pub fn counted(title: &str, count: usize) -> String {
    format!(
        "{} <span alpha=\"55%\">{count}</span>",
        glib::markup_escape_text(title)
    )
}

/// Providers: what it does, what needs you, then each provider's logins.
// screen: providers
pub fn section(machines: &[Machine], actions: &Actions) -> Vec<adw::PreferencesGroup> {
    let now = Timestamp::now();
    let groups = groups(machines);
    let mut out = Vec::new();
    let intro = adw::PreferencesGroup::builder().description(INTRO).build();
    out.push(intro);
    let signed_out: Vec<(&Login, &Place)> = groups
        .iter()
        .flat_map(|g| &g.logins)
        .flat_map(|login| login.signed_out().into_iter().map(move |p| (login, p)))
        .collect();
    if !signed_out.is_empty() {
        let group = adw::PreferencesGroup::builder().title("Needs you").build();
        for (login, place) in signed_out {
            group.add(&signed_out_row(login, place, actions, now));
        }
        out.push(group);
    }
    if groups.is_empty() {
        let group = adw::PreferencesGroup::builder()
            .title("Accounts")
            .description("No accounts yet.")
            .build();
        out.push(group);
    }
    for provider in groups {
        let group = adw::PreferencesGroup::builder()
            .title(counted(
                &provider_name(&provider.provider),
                provider.logins.len(),
            ))
            .build();
        for login in &provider.logins {
            group.add(&login_row(login, actions));
        }
        out.push(group);
    }
    out
}

/// A login on Providers: its provider's logo, its title, what kind of login it is and where,
/// its tightest window and its state. It opens the login's page.
fn login_row(login: &Login, actions: &Actions) -> adw::ActionRow {
    let state = login.state();
    let mut suffixes: Vec<gtk::Widget> = Vec::new();
    if state != State::SignedOut
        && let Some(tightest) = login.tightest()
    {
        let meter = meter(tightest.used);
        meter.set_tooltip_text(Some(&format!("{}: {}", tightest.name, used(tightest.used))));
        suffixes.push(meter.upcast());
    }
    let word = state_word(state.word(), state == State::SignedOut);
    word.set_size_request(80, -1);
    suffixes.push(word);
    let row = design::data_row(
        &login.title,
        &login.line(),
        &design::provider_mark(login.provider.as_str()),
        &suffixes,
        true,
    );
    let (open, key) = (Rc::clone(&actions.open), login.key());
    row.connect_activated(move |_| open(&key));
    row
}

/// A login's page: who it is and how it stands, its limits, the machines it is on (a signed-out
/// one with Sign in again), its place in rotation, and removing it from a machine.
// screen: account-page
pub struct AccountPage;

impl AccountPage {
    pub fn groups(login: &Login, actions: &Actions) -> Vec<adw::PreferencesGroup> {
        let now = Timestamp::now();
        let mut out = Vec::new();

        let top = adw::PreferencesGroup::new();
        let state = login.state();
        let summary = design::data_row(
            &login.title,
            &login.summary(),
            &design::provider_mark(login.provider.as_str()),
            &[state_word(state.word(), state == State::SignedOut)],
            false,
        );
        top.add(&summary);
        out.push(top);

        let limits = design::group("Limits", None);
        let windows = login.windows();
        if windows.is_empty() {
            let row = adw::ActionRow::builder()
                .title("No limits reported yet")
                .build();
            row.add_css_class("dim-label");
            limits.add(&row);
        }
        for window in windows {
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(&window.name))
                .subtitle(resets(window.resets_at, now))
                .build();
            row.add_suffix(&meter(window.used));
            limits.add(&row);
        }
        out.push(limits);

        let machines = adw::PreferencesGroup::builder()
            .title(counted("Machines", login.places.len()))
            .build();
        for place in &login.places {
            let (word, needs_you) = place.state(now);
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(&place.machine))
                .subtitle(glib::markup_escape_text(&place.directory()))
                .activatable(true)
                .build();
            row.add_prefix(&design::mark(Some("computer-symbolic"), ""));
            row.add_suffix(&state_word(&word, needs_you));
            if needs_you && place.manageable() {
                let again = text_action("Sign in again");
                let (act, login, place) =
                    (Rc::clone(&actions.sign_in), login.clone(), place.clone());
                again.connect_clicked(move |button| act(button.upcast_ref(), &login, &place));
                row.add_suffix(&again);
            }
            row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
            let (open, host_id) = (Rc::clone(&actions.open_machine), place.host_id.clone());
            row.connect_activated(move |_| open(&host_id));
            machines.add(&row);
        }
        out.push(machines);

        if login.editable().next().is_some() {
            let settings = design::group("Settings", None);
            let rotation = adw::ComboRow::builder()
                .title("Rotation")
                .subtitle(format!(
                    "A fallback login is picked for new sessions and failover only once every \
                     other {} account is at its limit or signed out.",
                    provider_name(&login.provider)
                ))
                .subtitle_lines(0)
                .model(&gtk::StringList::new(&["Primary", "Fallback"]))
                .selected(u32::from(login.fallback()))
                .build();
            let (set, key) = (Rc::clone(&actions.set_fallback), login.key());
            rotation.connect_selected_notify(move |row| set(&key, row.selected() == 1));
            settings.add(&rotation);
            out.push(settings);
        }

        let removable: Vec<&Place> = login
            .places
            .iter()
            .filter(|p| p.owner && p.account.hub_login.is_none())
            .collect();
        if !removable.is_empty() {
            let danger = adw::PreferencesGroup::new();
            for place in removable {
                let row = adw::ActionRow::builder()
                    .title(if login.places.len() == 1 {
                        "Remove account".to_owned()
                    } else {
                        format!("Remove from {}", place.machine)
                    })
                    .subtitle(format!(
                        "From {}; its config directory stays",
                        place.machine
                    ))
                    .build();
                let button = design::button("Remove…", Kind::Danger);
                button.set_sensitive(place.connected);
                let (remove, place) = (Rc::clone(&actions.remove), place.clone());
                button.connect_clicked(move |button| remove(button.upcast_ref(), &place));
                row.add_suffix(&button);
                danger.add(&row);
            }
            out.push(danger);
        }
        out
    }
}

/// What a login terminal does, as [`crate::machines::MachineOps::log_in_account`] tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginEvent {
    /// Bytes it printed.
    Output(Vec<u8>),
    /// The machine reconnected and replays it from the start: what was shown goes.
    Restart,
    /// It ended with its exit code, or could not run, saying why.
    Ended(Result<Option<i32>, String>),
}

/// What types into a login terminal.
pub type LoginInput = tokio::sync::mpsc::UnboundedSender<Vec<u8>>;

/// A login's printed bytes as plain text: its escape sequences dropped, a lone carriage return
/// a new line.
pub fn login_text(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                // CSI: parameters, then a final byte in @..~.
                Some('[') => {
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                // OSC: up to BEL or ST.
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' || (c == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' => {
                if chars.peek() != Some(&'\n') {
                    out.push('\n');
                }
            }
            '\n' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// The `https://` links in a login's text, each once, in order: where the person signs in.
pub fn links(text: &str) -> Vec<String> {
    let mut links: Vec<String> = Vec::new();
    for word in text.split(|c: char| c.is_whitespace() || c == '"' || c == '<' || c == '>') {
        let Some(at) = word.find("https://") else {
            continue;
        };
        let link = word[at..].trim_end_matches(['.', ',', ')', ']', '\'', ';']);
        if link.len() > "https://".len() && !links.iter().any(|l| l == link) {
            links.push(link.to_owned());
        }
    }
    links
}

/// The title of signing `login` in again on `machine`.
pub fn signing_in_title(login: &Login, machine: &str) -> String {
    format!("Sign in {} again on {machine}", login.title)
}

/// Signing a login in again: the provider's own CLI runs on the machine; this shows what it
/// prints, the links in it, and a field for the code it asks for. Done or Cancel closes it.
pub fn sign_in_dialog(
    login: &Login,
    place: &Place,
    start: impl FnOnce(Box<dyn Fn(LoginEvent)>) -> Option<LoginInput>,
) -> adw::Dialog {
    let title = signing_in_title(login, &place.machine);
    let cancel = gtk::Button::with_label("Cancel");
    let header = adw::HeaderBar::builder()
        .show_start_title_buttons(false)
        .show_end_title_buttons(false)
        .build();
    header.pack_start(&cancel);
    let done = design::button("Done", Kind::Primary);
    header.pack_end(&done);

    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.set_margin_top(12);
    content.set_margin_bottom(18);
    content.set_margin_start(18);
    content.set_margin_end(18);
    let note = gtk::Label::builder()
        .label(
            "The provider’s own CLI runs on the machine. Open its link here, and type the code \
             it asks for; herder never sees the login.",
        )
        .wrap(true)
        .xalign(0.0)
        .build();
    note.add_css_class("dim-label");
    content.append(&note);
    let link_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
    content.append(&link_box);
    let output = gtk::Label::builder()
        .xalign(0.0)
        .yalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .selectable(true)
        .label("Starting…")
        .build();
    output.add_css_class("monospace");
    output.set_margin_top(12);
    output.set_margin_bottom(12);
    output.set_margin_start(12);
    output.set_margin_end(12);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .min_content_height(200)
        .vexpand(true)
        .child(&output)
        .build();
    scroller.add_css_class("card");
    content.append(&scroller);
    let entry = gtk::Entry::builder()
        .placeholder_text("Code, or what the login asks for")
        .hexpand(true)
        .build();
    entry.add_css_class("monospace");
    let send = design::button("Send", Kind::Secondary);
    let typing = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    typing.append(&entry);
    typing.append(&send);
    content.append(&typing);
    // How it ended: a glyph, in the danger colour only when it failed, and one sentence.
    let ended = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .hexpand(true)
        .build();
    let ended_line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    ended_line.append(&ended);
    ended_line.set_visible(false);
    content.append(&ended_line);

    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&content));
    let dialog = adw::Dialog::builder()
        .title(&title)
        .content_width(620)
        .content_height(520)
        .child(&view)
        .build();

    let printed: Rc<RefCell<Vec<u8>>> = Rc::default();
    let (shown, links_shown) = (output.clone(), link_box.clone());
    let (ended_label, typing_row) = (ended.clone(), typing.clone());
    let cancel_label = cancel.clone();
    let on_event: Box<dyn Fn(LoginEvent)> = Box::new(move |event| match event {
        LoginEvent::Output(bytes) => {
            printed.borrow_mut().extend(bytes);
            let text = login_text(&printed.borrow());
            shown.set_label(text.trim_end());
            while let Some(child) = links_shown.first_child() {
                links_shown.remove(&child);
            }
            for link in links(&text) {
                let button = gtk::LinkButton::with_label(&link, &link);
                button.set_halign(gtk::Align::Start);
                links_shown.append(&button);
            }
        }
        LoginEvent::Restart => {
            printed.borrow_mut().clear();
            shown.set_label("");
            while let Some(child) = links_shown.first_child() {
                links_shown.remove(&child);
            }
        }
        LoginEvent::Ended(result) => {
            typing_row.set_visible(false);
            cancel_label.set_visible(false);
            let (text, failed) = match result {
                Ok(Some(0)) => ("Done.".to_owned(), false),
                Ok(Some(code)) => (format!("It exited with {code}; nothing changed."), true),
                Ok(None) => ("It ended; nothing changed.".to_owned(), true),
                Err(err) => (err, true),
            };
            let glyph = gtk::Image::from_icon_name(if failed {
                "dialog-error-symbolic"
            } else {
                "object-select-symbolic"
            });
            glyph.add_css_class(if failed { "error" } else { "dim-label" });
            glyph.set_valign(gtk::Align::Start);
            ended_label.set_label(&text);
            ended_label.add_css_class("dim-label");
            if let Some(line) = ended_label.parent().and_downcast::<gtk::Box>() {
                line.prepend(&glyph);
                line.set_visible(true);
            }
            ended_label.set_visible(true);
        }
    });
    let input: Rc<RefCell<Option<LoginInput>>> = Rc::new(RefCell::new(start(on_event)));
    let typer = Rc::clone(&input);
    let typed = entry.downgrade();
    let submit = move || {
        let Some(typed) = typed.upgrade() else {
            return;
        };
        let mut data = typed.text().to_string().into_bytes();
        typed.set_text("");
        data.push(b'\r');
        if let Some(input) = typer.borrow().as_ref() {
            let _ = input.send(data);
        }
    };
    let submitted = submit.clone();
    entry.connect_activate(move |_| submitted());
    send.connect_clicked(move |_| submit());
    let closer = dialog.downgrade();
    done.connect_clicked(move |_| {
        if let Some(dialog) = closer.upgrade() {
            dialog.close();
        }
    });
    let (closer, stopper) = (dialog.downgrade(), Rc::clone(&input));
    cancel.connect_clicked(move |_| {
        // Ctrl-C stops the login.
        if let Some(input) = stopper.borrow().as_ref() {
            let _ = input.send(vec![0x03]);
        }
        if let Some(dialog) = closer.upgrade() {
            dialog.close();
        }
    });
    // Closing detaches from the login, which runs on there until it ends.
    dialog.connect_closed(move |_| {
        input.borrow_mut().take();
    });
    dialog
}

#[cfg(test)]
mod tests {
    use super::*;
    use herder_protocol::UsageWindow;

    fn account(id: &str, provider: &str, label: &str, email: Option<&str>) -> Account {
        serde_json::from_value(serde_json::json!({
            "account_id": id, "provider": provider, "label": label, "email": email, "usage": [],
        }))
        .expect("an account")
    }

    fn machine(id: &str, accounts: Vec<Account>) -> Machine {
        let mut machine = crate::lists::tests::machine(id, id, Vec::new());
        machine.role = Some(Role::Owner);
        machine.accounts = accounts;
        machine
    }

    fn window(id: &str, used: f64) -> UsageWindow {
        UsageWindow {
            window: id.to_owned(),
            used_percent: used,
            resets_at: None,
        }
    }

    #[test]
    fn logins_group_by_provider_and_email_across_machines() {
        let mut main_can = account("claude-main", "claude", "main", Some("ada@example.com"));
        main_can.usage = vec![window("five_hour", 38.0), window("seven_day", 12.0)];
        let mut main_mbp = account("claude-main", "claude", "main", Some("ada@example.com"));
        main_mbp.usage = vec![window("five_hour", 20.0), window("seven_day", 61.0)];
        let mut proxy = account("hub", "claude", "Hub", None);
        proxy.hub_proxy = true;
        let machines = vec![
            machine(
                "can",
                vec![
                    main_can,
                    account("codex-1", "codex", "codex", Some("ada@example.com")),
                    proxy,
                ],
            ),
            machine(
                "mbp",
                vec![main_mbp, account("claude-ops", "claude", "ops", None)],
            ),
        ];
        let groups = groups(&machines);
        let providers: Vec<&str> = groups.iter().map(|g| g.provider.as_str()).collect();
        assert_eq!(providers, ["claude", "codex"]);
        let titles: Vec<&str> = groups[0].logins.iter().map(|l| l.title.as_str()).collect();
        assert_eq!(titles, ["ada@example.com", "ops"]);
        let main = &groups[0].logins[0];
        assert_eq!(main.places.len(), 2);
        assert_eq!(main.line(), "Machine login · main · can, mbp");
        assert_eq!(main.summary(), "Claude · main · on 2 machines · primary");
        // Each window is the most used across the machines, in words.
        let windows: Vec<(String, f64)> = main
            .windows()
            .into_iter()
            .map(|w| (w.name, w.used))
            .collect();
        assert_eq!(
            windows,
            [("Session".to_owned(), 38.0), ("Weekly".to_owned(), 61.0)]
        );
        assert_eq!(main.tightest().map(|w| w.name).as_deref(), Some("Weekly"));
        assert_eq!(main.state(), State::Ready);
    }

    #[test]
    fn a_hub_lists_no_logins_of_its_own() {
        let mut hub = machine("hub", vec![account("a", "claude", "a", None)]);
        hub.hosts = serde_json::from_value(serde_json::json!([
            { "host_id": "can", "host_name": "can", "online": true, "last_seen": "2026-12-01T00:00:00Z" },
        ]))
        .expect("hosts");
        assert!(groups(&[hub]).is_empty());
    }

    #[test]
    fn usage_reads_as_used_in_words_never_the_window_ids() {
        assert_eq!(window_name("five_hour"), "Session");
        assert_eq!(window_name("seven_day"), "Weekly");
        assert_eq!(window_name("seven_day_opus"), "Weekly · Opus");
        assert_eq!(window_name("limit.five_hour"), "Session · limit");
        assert_eq!(used(38.4), "38% used");
        assert_eq!(used(120.0), "100% used");
    }

    #[test]
    fn a_signed_out_account_needs_you_with_sign_in_again() {
        let mut ops = account("claude-ops", "claude", "ops", Some("ops@example.com"));
        let since = Timestamp::from_second(1_767_000_000).expect("a time");
        ops.needs_login = Some(since);
        let machines = vec![machine("can", vec![ops])];
        let login = &groups(&machines)[0].logins[0];
        assert_eq!(login.state(), State::SignedOut);
        let place = login.signed_out()[0];
        assert_eq!(
            signed_out_title(login, place),
            "Claude · ops@example.com is signed out on can"
        );
        let now = Timestamp::from_second(1_767_000_000 + 3 * 3600).expect("a time");
        assert_eq!(
            signed_out_detail(place.account.needs_login, now),
            "Sessions there fail until it signs in again · signed out 3 hr. ago"
        );
        assert_eq!(
            place.state(now),
            ("Signed out · 3 hr. ago".to_owned(), true)
        );
    }

    #[test]
    fn at_its_limit_or_fallback_a_login_says_so() {
        let mut full = account("a", "claude", "a", None);
        full.usage = vec![window("five_hour", 100.0)];
        let mut spare = account("b", "claude", "b", None);
        spare.fallback = true;
        let machines = vec![machine("can", vec![full, spare])];
        let logins = &groups(&machines)[0].logins;
        assert_eq!(logins[0].state(), State::AtLimit);
        assert_eq!(logins[1].state(), State::Fallback);
        assert!(logins[1].fallback());
    }

    #[test]
    fn a_login_prints_plain_text_and_its_links() {
        let text = login_text(
            b"\x1b[1mOpen\x1b[0m https://claude.ai/oauth?code=1.\r\nPaste code:\x1b]0;t\x07 ",
        );
        assert_eq!(text, "Open https://claude.ai/oauth?code=1.\nPaste code: ");
        assert_eq!(links(&text), ["https://claude.ai/oauth?code=1"]);
    }

    #[test]
    fn a_reset_reads_from_now() {
        let now = Timestamp::from_second(1_767_000_000).expect("a time");
        let at = Timestamp::from_second(1_767_000_000 + 2 * 3600 + 600).expect("a time");
        assert_eq!(resets(Some(at), now), "Resets in 2 h 10 min");
        assert_eq!(resets(None, now), "");
    }
}
