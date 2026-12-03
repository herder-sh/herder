//! A hub's provider logins, as the Mac app's `HubLogins`, `ProviderLoginsSection` and
//! `AddProviderLoginSheet`: the logins in the CLIProxyAPI next to the hub, for its owners,
//! listed without their tokens with what is left of their limits; added or logged in again
//! through the provider's sign-in in a browser, renamed, marked fallback, and removed. Each
//! change goes to the hub, which drives the proxy on its own machine.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use herder_protocol::{
    CommandBody, CommandResult, HostId, Provider, ProviderLogin, ProviderLoginState, Timestamp,
    UsageWindow,
};

use crate::provider_versions::provider_name;
use crate::session_view::Sender;

/// The providers the proxy signs in to from an app.
const PROVIDERS: [Provider; 2] = [Provider::Claude, Provider::Codex];

/// What the info under Provider logins says.
const ABOUT: &str = "The logins in the CLIProxyAPI next to this hub. Each is an account on every \
                     host the hub serves, under the name you give it here; a fallback one is \
                     used only once the others are out. Their tokens stay on the hub; herder \
                     never sees them.";

/// What is left of a limit window: how much was used, and how long until it resets.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowLeft {
    pub percent_used: f64,
    /// "1h 59m", or empty when the window says no reset to come.
    pub resets: String,
}

impl WindowLeft {
    pub fn percent_left(&self) -> f64 {
        (100.0 - self.percent_used).clamp(0.0, 100.0)
    }
}

/// A window's kind, as the Mac labels it: "Session", "Weekly".
fn usage_label(window: &str) -> &str {
    match window {
        "five_hour" => "Session",
        "seven_day" | "weekly" => "Weekly",
        other => other,
    }
}

/// How long until `at`, as the TUI writes it: "5d 3h", "2h 13m", "40m".
pub fn until(at: Timestamp, now: Timestamp) -> String {
    let minutes = ((at.as_second() - now.as_second()) / 60).max(0);
    let (days, hours) = (minutes / 1440, minutes % 1440 / 60);
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {}m", minutes % 60)
    } else {
        format!("{minutes}m")
    }
}

/// Of the windows labelled `label`, the one that resets last, as the others are older reports
/// of it; the more used one when they reset together.
pub fn latest(label: &str, windows: &[UsageWindow], now: Timestamp) -> Option<WindowLeft> {
    windows
        .iter()
        .filter(|w| usage_label(&w.window) == label)
        .max_by(|a, b| {
            (a.resets_at, a.used_percent)
                .partial_cmp(&(b.resets_at, b.used_percent))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|w| WindowLeft {
            percent_used: w.used_percent,
            // A reset already past says nothing: the next report brings the new one.
            resets: w
                .resets_at
                .filter(|at| *at > now)
                .map(|at| until(at, now))
                .unwrap_or_default(),
        })
}

/// "In use", "Cooling down, back in 59m", ...: whether the proxy can use `login` now.
pub fn state_label(login: &ProviderLogin, now: Timestamp) -> String {
    match login.state {
        ProviderLoginState::Active => "In use".to_owned(),
        ProviderLoginState::CoolingDown => match login.until.filter(|at| *at > now) {
            Some(at) => format!("Cooling down, back in {}", until(at, now)),
            None => "Cooling down".to_owned(),
        },
        ProviderLoginState::NeedsSignIn => "Needs signing in".to_owned(),
        ProviderLoginState::Error => "Failing".to_owned(),
        ProviderLoginState::Disabled => "Turned off".to_owned(),
    }
}

fn state_class(state: ProviderLoginState) -> &'static str {
    match state {
        ProviderLoginState::Active => "state-success",
        ProviderLoginState::CoolingDown => "state-attention",
        ProviderLoginState::NeedsSignIn | ProviderLoginState::Error => "state-error",
        ProviderLoginState::Disabled => "dim-label",
    }
}

/// What the Logins tab says above its list while any login is signed out.
pub fn signed_out_notice(signed_out: &[&ProviderLogin]) -> String {
    let names: Vec<&str> = signed_out
        .iter()
        .map(|l| l.label.as_deref().unwrap_or(&l.name))
        .collect();
    match names.as_slice() {
        [one] => format!(
            "{one} needs signing in again: the provider no longer takes its tokens, so every \
             session on it fails. Log in again below; it stays the same account on every host."
        ),
        _ => format!(
            "{} logins need signing in again: the provider no longer takes their tokens, so \
             every session on them fails. Log each in again below; each stays the same account \
             on every host.",
            names.len()
        ),
    }
}

/// The name the owner gave `login`; empty while it goes by its email.
fn own_name(login: &ProviderLogin) -> String {
    if login.label == login.email {
        String::new()
    } else {
        login.label.clone().unwrap_or_default()
    }
}

/// A login's lines under its title: its provider and email, why it is not in use, what is
/// left of its limits, and why its tokens no longer work.
pub fn lines(login: &ProviderLogin, now: Timestamp) -> String {
    let mut first = vec![provider_name(&login.provider)];
    if let Some(email) = login
        .email
        .as_ref()
        .filter(|e| login.label.as_ref() != Some(*e))
    {
        first.push(email.clone());
    }
    if login.state != ProviderLoginState::Active
        && let Some(message) = &login.message
    {
        first.push(message.clone());
    }
    let mut lines = vec![first.join(" · ")];
    let limits: Vec<String> = [("5-hour", "Session"), ("Weekly", "Weekly")]
        .into_iter()
        .filter_map(|(name, label)| {
            latest(label, &login.usage, now).map(|w| {
                let mut said = format!("{name} {}% left", w.percent_left().round());
                if !w.resets.is_empty() {
                    said.push_str(&format!(" · {}", w.resets));
                }
                said
            })
        })
        .collect();
    if !limits.is_empty() {
        lines.push(limits.join("    "));
    }
    if login.state == ProviderLoginState::NeedsSignIn {
        lines.push(format!(
            "Its tokens no longer work: sessions on it fail until you log in again, as {}.",
            login.email.as_deref().unwrap_or("its own account")
        ));
    }
    lines.join("\n")
}

/// A hub's logins, as last listed. Cheap to clone.
#[derive(Clone)]
pub struct HubLogins {
    state: Rc<RefCell<State>>,
}

struct State {
    hub: HostId,
    sender: Option<Sender>,
    /// `None` while asking.
    list: Option<Result<Vec<ProviderLogin>, String>>,
    /// Why the hub refused the last change to each login, by its name.
    errors: HashMap<String, String>,
    changed: Option<Rc<dyn Fn()>>,
}

impl HubLogins {
    pub fn new(hub: HostId, sender: Option<Sender>) -> Self {
        Self {
            state: Rc::new(RefCell::new(State {
                hub,
                sender,
                list: None,
                errors: HashMap::new(),
                changed: None,
            })),
        }
    }

    /// The logins as last listed: `None` while asking.
    pub fn list(&self) -> Option<Result<Vec<ProviderLogin>, String>> {
        self.state.borrow().list.clone()
    }

    /// What to run when the list or an error changes.
    pub fn set_changed(&self, changed: Rc<dyn Fn()>) {
        self.state.borrow_mut().changed = Some(changed);
    }

    /// What is drawn, to draw it again when it changes.
    pub fn key(&self) -> String {
        let state = self.state.borrow();
        format!("{:?} {:?}", state.list, state.errors)
    }

    fn changed(&self) {
        let changed = self.state.borrow().changed.clone();
        if let Some(changed) = changed {
            changed();
        }
    }

    /// Sends `command` to the hub.
    async fn send(&self, command: CommandBody) -> Result<CommandResult, String> {
        let (sender, hub) = {
            let state = self.state.borrow();
            (state.sender.clone(), state.hub.clone())
        };
        match sender {
            Some(sender) => sender(hub, command).await,
            None => Err("not connected".to_owned()),
        }
    }

    /// Takes a list the hub answered with.
    fn take(&self, result: Result<CommandResult, String>) -> Result<(), String> {
        match result {
            Ok(CommandResult::ProviderLogins { logins }) => {
                self.state.borrow_mut().list = Some(Ok(logins));
                Ok(())
            }
            Ok(_) => Err("the hub did not list its provider logins".to_owned()),
            Err(err) => Err(err),
        }
    }

    /// Asks the hub for its proxy's logins.
    pub fn reload(&self) {
        let logins = self.clone();
        glib::spawn_future_local(async move {
            let result = logins.send(CommandBody::ListProviderLogins).await;
            if let Err(why) = logins.take(result) {
                logins.state.borrow_mut().list = Some(Err(why));
            }
            logins.changed();
        });
    }

    /// Renames `name` on every host, or marks it fallback-only or primary again.
    fn set(&self, name: &str, label: Option<String>, fallback: Option<bool>) {
        let (logins, name) = (self.clone(), name.to_owned());
        glib::spawn_future_local(async move {
            logins.state.borrow_mut().errors.remove(&name);
            let result = logins
                .send(CommandBody::SetProviderLogin {
                    name: name.clone(),
                    label,
                    fallback,
                })
                .await;
            if let Err(why) = logins.take(result) {
                logins.state.borrow_mut().errors.insert(name, why);
            }
            logins.changed();
        });
    }

    /// Has the proxy drop the login `name` and its tokens, on every host at once.
    fn remove(&self, name: &str) {
        let (logins, name) = (self.clone(), name.to_owned());
        glib::spawn_future_local(async move {
            let result = logins
                .send(CommandBody::RemoveProviderLogin { name: name.clone() })
                .await;
            if let Err(why) = result {
                logins.state.borrow_mut().errors.insert(name, why);
            }
            logins.reload();
        });
    }

    /// The hub's provider logins, each with its state, what is left of its limits, its
    /// Fallback switch, Rename and Remove; and Add login.
    // screen: hub-logins
    pub fn section(&self) -> Vec<gtk::Widget> {
        let state = self.state.borrow();
        let count = match &state.list {
            Some(Ok(list)) => list.len(),
            _ => 0,
        };
        let group = adw::PreferencesGroup::builder()
            .title(format!("Provider logins  {count}"))
            .description(ABOUT)
            .build();
        let add = gtk::Button::builder()
            .label("Add login")
            .valign(gtk::Align::Center)
            .build();
        add.add_css_class("suggested-action");
        {
            let logins = self.clone();
            add.connect_clicked(move |button| {
                add_login(button, &logins, None);
            });
        }
        group.set_header_suffix(Some(&add));
        let mut widgets: Vec<gtk::Widget> = Vec::new();
        let now = Timestamp::now();
        match &state.list {
            None => group.add(&gtk::Spinner::builder().spinning(true).build()),
            Some(Err(why)) => {
                let label = caption(why);
                label.add_css_class("error");
                group.add(&label);
            }
            Some(Ok(list)) if list.is_empty() => group.add(&caption(
                "No logins yet. Add one, and hosts' endpoint accounts on this hub run on it.",
            )),
            Some(Ok(list)) => {
                let signed_out: Vec<&ProviderLogin> = list
                    .iter()
                    .filter(|l| l.state == ProviderLoginState::NeedsSignIn)
                    .collect();
                if !signed_out.is_empty() {
                    let notice = caption(&signed_out_notice(&signed_out));
                    notice.add_css_class("logins-notice");
                    widgets.push(notice.upcast());
                }
                for login in list {
                    group.add(&self.row(login, state.errors.get(&login.name), now));
                }
            }
        }
        widgets.push(group.upcast());
        widgets
    }

    fn row(&self, login: &ProviderLogin, error: Option<&String>, now: Timestamp) -> adw::ActionRow {
        let mut subtitle = lines(login, now);
        if let Some(error) = error {
            subtitle.push('\n');
            subtitle.push_str(error);
        }
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(
                login.label.as_deref().unwrap_or(&login.name),
            ))
            .subtitle(glib::markup_escape_text(&subtitle))
            .subtitle_lines(0)
            .build();
        row.add_css_class("provider-login");
        if login.fallback {
            row.add_suffix(&chip("Fallback", None));
        }
        row.add_suffix(&chip(
            &state_label(login, now),
            Some(state_class(login.state)),
        ));
        if login.state == ProviderLoginState::NeedsSignIn {
            let again = gtk::Button::builder()
                .label("Log in again")
                .valign(gtk::Align::Center)
                .build();
            let (logins, login) = (self.clone(), login.clone());
            again.connect_clicked(move |button| {
                add_login(button, &logins, Some(&login));
            });
            row.add_suffix(&again);
        }
        let fallback = gtk::Switch::builder()
            .active(login.fallback)
            .valign(gtk::Align::Center)
            .tooltip_text(
                "A fallback login is used only once every other login of its provider is at its \
                 limit or signed out.",
            )
            .build();
        {
            let (logins, name) = (self.clone(), login.name.clone());
            fallback.connect_state_set(move |switch, on| {
                switch.set_sensitive(false);
                logins.set(&name, None, Some(on));
                glib::Propagation::Proceed
            });
        }
        let fallback_label = gtk::Label::new(Some("Fallback"));
        fallback_label.add_css_class("dim-label");
        row.add_suffix(&fallback_label);
        row.add_suffix(&fallback);
        let rename = icon_button("document-edit-symbolic", "Rename Login");
        {
            let (logins, login) = (self.clone(), login.clone());
            rename.connect_clicked(move |button| logins.rename(button, &login));
        }
        row.add_suffix(&rename);
        let remove = icon_button("user-trash-symbolic", "Remove Login");
        {
            let (logins, login) = (self.clone(), login.clone());
            remove.connect_clicked(move |button| {
                let name = login.label.clone().unwrap_or_else(|| login.name.clone());
                let dialog = adw::AlertDialog::builder()
                    .heading(format!("Remove {name}?"))
                    .body(
                        "The hub's CLIProxyAPI drops the login and its tokens. Sessions on it \
                         move to its other logins.",
                    )
                    .default_response("cancel")
                    .close_response("cancel")
                    .build();
                dialog.add_responses(&[("cancel", "Cancel"), ("remove", "Remove")]);
                dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
                let (logins, removed) = (logins.clone(), login.name.clone());
                dialog.connect_response(Some("remove"), move |_, _| logins.remove(&removed));
                dialog.present(Some(button));
            });
        }
        row.add_suffix(&remove);
        row
    }

    /// Names `login` for every host it is an account on; an empty name goes back to its email.
    fn rename(&self, anchor: &gtk::Button, login: &ProviderLogin) {
        let entry = adw::EntryRow::builder()
            .title(login.email.as_deref().unwrap_or(&login.name))
            .text(own_name(login))
            .build();
        let group = adw::PreferencesGroup::builder()
            .description("Its name on every host the hub serves. Leave it empty for its email.")
            .build();
        group.add(&entry);
        let save = gtk::Button::with_label("Save");
        save.add_css_class("suggested-action");
        let dialog = form("Rename Login", None, &save, &[group]);
        let (logins, name, closing) = (self.clone(), login.name.clone(), dialog.clone());
        let before = own_name(login);
        save.connect_clicked(move |_| {
            let label = entry.text().trim().to_owned();
            if label != before {
                logins.set(&name, Some(label), None);
            }
            closing.close();
        });
        dialog.present(Some(anchor));
    }
}

fn caption(text: &str) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .build();
    label.add_css_class("dim-label");
    label
}

fn chip(text: &str, class: Option<&str>) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.add_css_class("chip");
    if let Some(class) = class {
        label.add_css_class(class);
    }
    label.set_valign(gtk::Align::Center);
    label
}

fn icon_button(icon: &str, tooltip: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(tooltip)
        .valign(gtk::Align::Center)
        .build();
    button.add_css_class("flat");
    button
}

/// A dialog of `groups` under a header with `title`, `subtitle` and `action` at its end.
fn form(
    title: &str,
    subtitle: Option<&str>,
    action: &gtk::Button,
    groups: &[adw::PreferencesGroup],
) -> adw::Dialog {
    let page = adw::PreferencesPage::new();
    for group in groups {
        page.add(group);
    }
    let heading = adw::WindowTitle::builder().title(title).build();
    if let Some(subtitle) = subtitle {
        heading.set_subtitle(subtitle);
    }
    let header = adw::HeaderBar::builder().title_widget(&heading).build();
    header.pack_end(action);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&page));
    adw::Dialog::builder()
        .child(&view)
        .content_width(520)
        .content_height(560)
        .build()
}

/// Adds a login in two steps: pick a provider and start, then sign in in a browser and paste
/// the address it ended on. Or logs `again` in again, as its own provider and account, in
/// place. A login left before it is done is cancelled.
// screen: add-provider-login
pub fn add_login(
    anchor: &impl IsA<gtk::Widget>,
    logins: &HubLogins,
    again: Option<&ProviderLogin>,
) -> adw::Dialog {
    let provider: Rc<RefCell<Provider>> = Rc::new(RefCell::new(
        again.map_or(Provider::Claude, |l| l.provider.clone()),
    ));
    let started: Rc<RefCell<Option<(String, String)>>> = Rc::default();
    let done = Rc::new(RefCell::new(false));
    let pick = adw::PreferencesGroup::builder().title("Provider").build();
    let choices = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    choices.add_css_class("linked");
    choices.set_halign(gtk::Align::Start);
    let mut first: Option<gtk::ToggleButton> = None;
    for choice in PROVIDERS {
        let button = gtk::ToggleButton::builder()
            .label(provider_name(&choice))
            .active(*provider.borrow() == choice)
            .build();
        if let Some(first) = &first {
            button.set_group(Some(first));
        } else {
            first = Some(button.clone());
        }
        let picked = Rc::clone(&provider);
        button.connect_toggled(move |button| {
            if button.is_active() {
                *picked.borrow_mut() = choice.clone();
            }
        });
        choices.append(&button);
    }
    pick.add(&choices);
    let sign_in = adw::PreferencesGroup::builder()
        .title("1. Sign in")
        .description(match again {
            Some(login) => format!(
                "In your browser, as {}; another account is refused.",
                login.email.as_deref().unwrap_or("the login's own account")
            ),
            None => "In your browser, as the account to add.".to_owned(),
        })
        .visible(false)
        .build();
    // The URL is long: one line of it, middle cut; Copy and Open take all of it.
    let url_row = adw::ActionRow::builder().title_lines(1).build();
    let copy = gtk::Button::builder()
        .label("Copy")
        .valign(gtk::Align::Center)
        .build();
    let open = gtk::Button::builder()
        .label("Open sign-in page")
        .valign(gtk::Align::Center)
        .build();
    open.add_css_class("suggested-action");
    url_row.add_suffix(&copy);
    url_row.add_suffix(&open);
    sign_in.add(&url_row);
    let paste = adw::PreferencesGroup::builder()
        .title("2. Paste the address")
        .description(
            "The browser then goes to a localhost page that does not load. Copy its whole \
             address from the address bar.",
        )
        .visible(false)
        .build();
    let address = adw::EntryRow::builder()
        .title("http://localhost:…/callback?code=…")
        .build();
    address.add_css_class("mono");
    paste.add(&address);
    let message = adw::PreferencesGroup::new();
    let error = caption("");
    error.add_css_class("error");
    error.set_visible(false);
    message.add(&error);
    let hint = caption("Its tokens stay on the hub.");
    message.add(&hint);
    let mut groups = Vec::new();
    if again.is_none() {
        groups.push(pick.clone());
    }
    groups.extend([sign_in.clone(), paste.clone(), message]);
    let action = gtk::Button::with_label("Start");
    action.add_css_class("suggested-action");
    let finish = if again.is_some() {
        "Log In Again"
    } else {
        "Add Login"
    };
    let subtitle = match again {
        Some(login) => format!(
            "{}, in place: it stays the same account on every host",
            login.label.as_deref().unwrap_or(&login.name)
        ),
        None => "To the CLIProxyAPI next to this hub".to_owned(),
    };
    let dialog = form(finish, Some(&subtitle), &action, &groups);
    {
        let started = Rc::clone(&started);
        copy.connect_clicked(move |button| {
            if let Some((_, url)) = started.borrow().as_ref() {
                button.clipboard().set_text(url);
            }
        });
    }
    {
        let started = Rc::clone(&started);
        open.connect_clicked(move |button| {
            if let Some((_, url)) = started.borrow().as_ref() {
                let window = button.root().and_downcast::<gtk::Window>();
                gtk::UriLauncher::new(url).launch(window.as_ref(), gio::Cancellable::NONE, |_| {});
            }
        });
    }
    {
        let action_button = action.clone();
        address.connect_changed(move |entry| {
            action_button.set_sensitive(!entry.text().trim().is_empty());
        });
    }
    let again_name = again.map(|l| l.name.clone());
    let (logins_, started_, done_, closing) = (
        logins.clone(),
        Rc::clone(&started),
        Rc::clone(&done),
        dialog.clone(),
    );
    action.connect_clicked(move |button| {
        button.set_sensitive(false);
        error.set_visible(false);
        let (logins, started, done, closing) = (
            logins_.clone(),
            Rc::clone(&started_),
            Rc::clone(&done_),
            closing.clone(),
        );
        let (button, error, address) = (button.clone(), error.clone(), address.clone());
        let (pick, sign_in, paste, url_row, hint) = (
            pick.clone(),
            sign_in.clone(),
            paste.clone(),
            url_row.clone(),
            hint.clone(),
        );
        let provider = provider.borrow().clone();
        let again_name = again_name.clone();
        glib::spawn_future_local(async move {
            let login_id = started.borrow().as_ref().map(|(id, _)| id.clone());
            match login_id {
                None => {
                    let result = logins
                        .send(CommandBody::StartProviderLogin {
                            provider,
                            name: again_name,
                        })
                        .await;
                    match result {
                        Ok(CommandResult::ProviderLoginStarted { login_id, url }) => {
                            url_row.set_title(&glib::markup_escape_text(&url));
                            *started.borrow_mut() = Some((login_id, url));
                            pick.set_sensitive(false);
                            sign_in.set_visible(true);
                            paste.set_visible(true);
                            hint.set_label("The login waits five minutes.");
                            button.set_label(finish);
                            button.set_sensitive(false);
                        }
                        Ok(_) => {
                            crate::mcp::show(&error, "the hub did not start the login", true);
                            button.set_sensitive(true);
                        }
                        Err(why) => {
                            crate::mcp::show(&error, &why, true);
                            button.set_sensitive(true);
                        }
                    }
                }
                Some(login_id) => {
                    let result = logins
                        .send(CommandBody::CompleteProviderLogin {
                            login_id,
                            redirect_url: address.text().trim().to_owned(),
                        })
                        .await;
                    match logins.take(result) {
                        Ok(()) => {
                            *done.borrow_mut() = true;
                            logins.changed();
                            closing.close();
                        }
                        Err(why) => {
                            crate::mcp::show(&error, &why, true);
                            button.set_sensitive(true);
                        }
                    }
                }
            }
        });
    });
    // A login left before it is done is cancelled.
    let logins = logins.clone();
    dialog.connect_closed(move |_| {
        if *done.borrow() {
            return;
        }
        if let Some((login_id, _)) = started.borrow_mut().take() {
            let logins = logins.clone();
            glib::spawn_future_local(async move {
                let _ = logins
                    .send(CommandBody::CancelProviderLogin { login_id })
                    .await;
            });
        }
    });
    dialog.present(Some(anchor));
    dialog
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login(state: &str, usage: serde_json::Value) -> ProviderLogin {
        serde_json::from_value(serde_json::json!({
            "name": "claude-ada.json", "provider": "claude", "label": "Work",
            "email": "ada@example.com", "fallback": false, "usage": usage, "pin": "p1",
            "state": state, "message": "quota exhausted",
        }))
        .expect("a login")
    }

    #[test]
    fn a_logins_lines_say_its_limits_and_why_it_fails() {
        let now: Timestamp = "2026-12-01T12:00:00Z".parse().expect("a time");
        let usage = serde_json::json!([
            { "window": "five_hour", "used_percent": 42.0, "resets_at": "2026-12-01T13:59:00Z" },
            { "window": "seven_day", "used_percent": 81.0, "resets_at": "2026-12-05T15:00:00Z" },
        ]);
        assert_eq!(
            lines(&login("active", usage), now),
            "Claude · ada@example.com\n5-hour 58% left · 1h 59m    Weekly 19% left · 4d 3h"
        );
        let out = login("needs_sign_in", serde_json::json!([]));
        assert_eq!(state_label(&out, now), "Needs signing in");
        assert!(lines(&out, now).ends_with(
            "Its tokens no longer work: sessions on it fail until you log in again, as \
             ada@example.com."
        ));
        assert!(signed_out_notice(&[&out]).starts_with("Work needs signing in again"));
    }
}
