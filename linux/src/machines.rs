//! A machine's page, as Hub opens it: its connection, its address, what runs on it and its
//! herder, and what to do with it (reconnect, rename, forget); a hub's hosts under it. **Add a
//! Machine** signs this device in to the machines
//! of a `herder://fleet` link an app of yours shares, or to one machine by its address and
//! fingerprint, as `herder login` does: an app of yours approves this device with its passkey.
//! Each card lists the machine's provider accounts; an owner removes one there, unless the
//! machine's hub gives it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::str::FromStr;

use adw::prelude::*;
use gtk::glib;
use herder_client_core::{
    ConnectionState, FleetLink, FleetMachine, LoginUri, Machine, RouteChoice, WireGuardTunnel,
};
use herder_protocol::{Account, AccountId, HostId, Role, SessionStatus};

use crate::destructive::{self, Removal, Scope};
use crate::lists;

/// What Hub and the machines' pages do to the profile; the app's client, a fake in tests.
pub trait MachineOps {
    /// Connects to the machine again now.
    fn reconnect(&self, host_id: HostId);
    /// Shows the machine by `name` on this device.
    fn rename(&self, host_id: HostId, name: String) -> Result<(), String>;
    /// Removes the machine from this device.
    fn forget(&self, host_id: HostId) -> Result<(), String>;
    /// Signs this device in to `machine`: `shown` gets the code an app of yours approves,
    /// `done` the machine's name, or why it failed.
    fn log_in(
        &self,
        machine: FleetMachine,
        shown: Box<dyn Fn(String)>,
        done: Box<dyn FnOnce(Result<String, String>)>,
    );
    /// Turns herder's WireGuard on the hub `host_id` on or off for this device; `done` says
    /// how it went.
    fn set_hub_wireguard(
        &self,
        host_id: HostId,
        enabled: bool,
        done: Box<dyn FnOnce(Result<(), String>)>,
    );
    /// Sets the machine's addresses, in the order they are tried.
    fn set_addresses(&self, host_id: HostId, addresses: Vec<String>) -> Result<(), String>;
    /// Puts `address` first and reconnects through it now; `done` says why when it failed or
    /// another address answered.
    fn connect_through(
        &self,
        host_id: HostId,
        address: String,
        done: Box<dyn FnOnce(Result<(), String>)>,
    );
    /// Pins `address`, one of the machine's, as the only one dialled, never dials it, or puts
    /// it back in the race.
    fn set_route(
        &self,
        host_id: HostId,
        address: String,
        choice: RouteChoice,
    ) -> Result<(), String>;
    /// The WireGuard configs herder's connections may run through: imported, then the hubs'.
    fn wireguard_tunnels(&self) -> Vec<WireGuardTunnel>;
    /// Imports a WireGuard config's text as `name`.
    fn import_wireguard(&self, name: String, config: String) -> Result<(), String>;
    fn remove_wireguard(&self, id: String) -> Result<(), String>;
    /// Sends `headers` on the upgrade of `address`, one of the machine's tunnels; none
    /// removes them.
    fn set_address_headers(
        &self,
        host_id: HostId,
        address: String,
        headers: HashMap<String, String>,
    ) -> Result<(), String>;
    /// Signs in with a browser to the login proxy in front of `address`, one of the
    /// machine's tunnels: `open` gets the page to open, `done` how it went.
    fn front_door_sign_in(
        &self,
        host_id: HostId,
        address: String,
        open: Box<dyn FnOnce(String)>,
        done: Box<dyn FnOnce(Result<(), String>)>,
    );
}

/// A machine's page and what it does to the profile: its card, and adding a machine.
/// Cheap to clone.
#[derive(Clone, Default)]
pub struct Machines {
    state: Rc<RefCell<State>>,
}

#[derive(Default)]
struct State {
    ops: Option<Rc<dyn MachineOps>>,
    remove_account: Option<RemoveAccount>,
}

/// Removes an account from a machine; a refusal shows where commands' refusals do.
pub type RemoveAccount = Rc<dyn Fn(HostId, AccountId)>;

impl Machines {
    pub fn set_ops(&self, ops: Rc<dyn MachineOps>) {
        self.state.borrow_mut().ops = Some(ops);
    }

    pub fn ops(&self) -> Option<Rc<dyn MachineOps>> {
        self.state.borrow().ops.clone()
    }

    /// What a confirmed Remove Account does.
    pub fn set_remove_account(&self, remove: RemoveAccount) {
        self.state.borrow_mut().remove_account = Some(remove);
    }

    /// The machine's page: its connection, address, what runs on it and its herder, what to
    /// do with it, a hub's hosts and the machine's accounts.
    // screen: machine-page
    pub fn card(&self, machine: &Machine) -> gtk::Box {
        let card = gtk::Box::new(gtk::Orientation::Vertical, 6);
        card.add_css_class("machine-card");
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let dot = gtk::Box::builder().valign(gtk::Align::Center).build();
        dot.add_css_class("dot");
        dot.add_css_class(crate::window::connection_class(&machine.connection));
        top.append(&dot);
        let name = gtk::Label::builder()
            .label(&machine.name)
            .xalign(0.0)
            .build();
        name.add_css_class("row-title");
        top.append(&name);
        if !machine.hosts.is_empty() {
            let hub = gtk::Label::new(Some("Hub"));
            hub.add_css_class("chip");
            top.append(&hub);
        }
        if let Some(role) = machine.role {
            let role = gtk::Label::new(Some(match role {
                Role::Owner => "Owner",
                Role::Member => "Member",
            }));
            role.add_css_class("chip");
            top.append(&role);
        }
        let spacer = gtk::Box::builder().hexpand(true).build();
        top.append(&spacer);
        for (icon, tooltip, act) in [
            ("view-refresh-symbolic", "Reconnect", Act::Reconnect),
            ("document-edit-symbolic", "Rename…", Act::Rename),
            ("user-trash-symbolic", "Forget…", Act::Forget),
        ] {
            let button = gtk::Button::builder()
                .icon_name(icon)
                .tooltip_text(tooltip)
                .build();
            button.add_css_class("flat");
            let page = self.clone();
            let host_id = machine.host_id.clone();
            let name = machine.name.clone();
            button.connect_clicked(move |button| page.act(button, act, &host_id, &name));
            top.append(&button);
        }
        card.append(&top);

        let address = machine
            .address
            .clone()
            .or_else(|| machine.addresses.first().cloned())
            .unwrap_or_default();
        let address = gtk::Label::builder()
            .label(&address)
            .xalign(0.0)
            .selectable(true)
            .build();
        address.add_css_class("branch");
        card.append(&address);

        let mut facts = vec![connection_words(machine)];
        let running = machine
            .sessions
            .iter()
            .filter(|head| head.status == SessionStatus::Running)
            .count();
        facts.push(match (machine.sessions.len(), running) {
            (1, _) => "1 session".to_owned(),
            (total, 0) => format!("{total} sessions"),
            (total, running) => format!("{running} running · {total} sessions"),
        });
        if let Some(version) = &machine.herder_version {
            facts.push(format!("herder {version}"));
        }
        if let Some(resources) = &machine.resources {
            facts.push(format!("CPU {:.0}%", resources.cpu_percent));
        }
        let facts = gtk::Label::builder()
            .label(facts.join(" · "))
            .xalign(0.0)
            .wrap(true)
            .build();
        facts.add_css_class("meta");
        card.append(&facts);
        for host in &machine.hosts {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            line.set_margin_start(18);
            let dot = gtk::Box::builder().valign(gtk::Align::Center).build();
            dot.add_css_class("dot");
            dot.add_css_class(if host.online { "connected" } else { "offline" });
            line.append(&dot);
            let name = gtk::Label::builder()
                .label(format!(
                    "{} · {}",
                    host.host_name,
                    if host.online { "online" } else { "offline" }
                ))
                .xalign(0.0)
                .build();
            name.add_css_class("meta");
            line.append(&name);
            card.append(&line);
        }
        if !machine.accounts.is_empty() {
            let heading = gtk::Label::builder()
                .label("Accounts")
                .xalign(0.0)
                .margin_top(6)
                .build();
            heading.add_css_class("meta");
            card.append(&heading);
            let owner = machine.role == Some(Role::Owner);
            for account in &machine.accounts {
                card.append(&self.account_row(machine, account, owner));
            }
        }
        card
    }

    /// An account of `machine`: its label, provider and login, and for an owner a remove
    /// button, which a hub's login has not: it is removed on the hub.
    fn account_row(&self, machine: &Machine, account: &Account, owner: bool) -> gtk::Box {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        line.set_margin_start(18);
        let label = gtk::Label::builder()
            .label(&account.label)
            .xalign(0.0)
            .build();
        line.append(&label);
        let mut about = vec![account.provider.as_str().to_owned()];
        if let Some(email) = &account.email {
            about.push(email.clone());
        }
        let about = gtk::Label::builder()
            .label(about.join(" · "))
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        about.add_css_class("meta");
        line.append(&about);
        if account.hub_login.is_some() {
            let hub = gtk::Label::new(Some("Hub"));
            hub.add_css_class("chip");
            line.append(&hub);
        }
        line.append(&gtk::Box::builder().hexpand(true).build());
        if owner && account.hub_login.is_none() {
            let remove = gtk::Button::builder()
                .icon_name("user-trash-symbolic")
                .tooltip_text("Remove Account…")
                .build();
            remove.add_css_class("flat");
            let page = self.clone();
            let host_id = machine.host_id.clone();
            let machine = machine.name.clone();
            let account = account.clone();
            remove.connect_clicked(move |button| {
                page.remove_account(button, &host_id, &machine, &account);
            });
            line.append(&remove);
        }
        line
    }

    /// Asks before removing `account` from `host_id`, the machine `machine`: the daemon
    /// refuses while its sessions are unarchived, and keeps its login.
    fn remove_account(
        &self,
        anchor: &gtk::Button,
        host_id: &HostId,
        machine: &str,
        account: &Account,
    ) {
        let Some(remove) = self.state.borrow().remove_account.clone() else {
            return;
        };
        let dialog = adw::AlertDialog::builder()
            .heading(format!("Remove account {label} from {machine}?"))
            .body(format!(
                "Only {machine} loses it; your other machines keep theirs. Archive its sessions \
                 there first. Its login stays in its config directory, so adding it again brings \
                 it back."
            ))
            .default_response("cancel")
            .close_response("cancel")
            .build();
        let confirm = format!("Remove from {machine}");
        dialog.add_responses(&[("cancel", "Cancel"), ("remove", confirm.as_str())]);
        dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
        let (host_id, account_id) = (host_id.clone(), account_id.clone());
        dialog.connect_response(Some("remove"), move |_, _| {
            remove(host_id.clone(), account_id.clone());
        });
    }

    fn act(&self, anchor: &gtk::Button, act: Act, host_id: &HostId, name: &str) {
        let Some(ops) = self.state.borrow().ops.clone() else {
            return;
        };
        match act {
            Act::Reconnect => ops.reconnect(host_id.clone()),
            Act::Rename => {
                let entry = gtk::Entry::builder()
                    .text(name)
                    .activates_default(true)
                    .build();
                let dialog = adw::AlertDialog::builder()
                    .heading("Rename Machine")
                    .body("The name this device shows the machine by.")
                    .extra_child(&entry)
                    .default_response("rename")
                    .close_response("cancel")
                    .build();
                dialog.add_responses(&[("cancel", "Cancel"), ("rename", "Rename")]);
                dialog.set_response_appearance("rename", adw::ResponseAppearance::Suggested);
                let host_id = host_id.clone();
                dialog.connect_response(Some("rename"), move |_, _| {
                    let name = entry.text().trim().to_owned();
                    if !name.is_empty()
                        && let Err(err) = ops.rename(host_id.clone(), name)
                    {
                        glib::g_warning!("herder", "renaming: {err}");
                    }
                });
                dialog.present(Some(anchor));
            }
            Act::Forget => {
                let dialog = adw::AlertDialog::builder()
                    .heading(format!("Forget machine {name} on this device?"))
                    .body(format!(
                        "Only this device stops showing {name} and drops its key. The machine, \
                         its sessions and your other devices are not changed. Add it again to \
                         see it here."
                    ))
                    .default_response("cancel")
                    .close_response("cancel")
                    .build();
                dialog.add_responses(&[("cancel", "Cancel"), ("forget", "Forget on This Device")]);
                dialog.set_response_appearance("forget", adw::ResponseAppearance::Destructive);
                let host_id = host_id.clone();
                destructive::confirm(anchor, &removal, move || {
                    if let Err(err) = ops.forget(host_id.clone()) {
                        glib::g_warning!("herder", "forgetting: {err}");
                    }
                });
            }
        }
    }

    /// Asks for a `herder://fleet` link, or an address and fingerprint, and signs in to each
    /// machine it names, showing the code an app of yours approves.
    /// `opened` is a link opened with the app, filled in.
    // screen: add-machine
    // screen: join-fleet
    pub fn add_machine(&self, parent: &impl IsA<gtk::Widget>, opened: &str) {
        let Some(ops) = self.state.borrow().ops.clone() else {
            return;
        };
        let link = gtk::Entry::builder()
            .placeholder_text("herder://fleet?…")
            .text(opened)
            .activates_default(true)
            .build();
        let address = gtk::Entry::builder().placeholder_text("host:port").build();
        let fingerprint = gtk::Entry::builder()
            .placeholder_text("SHA-256 fingerprint")
            .build();
        let by_address = gtk::Box::new(gtk::Orientation::Vertical, 6);
        by_address.append(&address);
        by_address.append(&fingerprint);
        let expander = gtk::Expander::builder()
            .label("Or by address and fingerprint")
            .child(&by_address)
            .build();
        let message = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .selectable(true)
            .visible(false)
            .build();
        let fields = gtk::Box::new(gtk::Orientation::Vertical, 10);
        fields.append(&link);
        fields.append(&expander);
        fields.append(&message);
        let dialog = adw::AlertDialog::builder()
            .heading("Add a Machine")
            .body(
                "Paste the link an app of yours shares (You › Share), or the address and \
                 fingerprint `herder daemon` prints. An app of yours then approves this device \
                 with its passkey.",
            )
            .extra_child(&fields)
            .default_response("sign-in")
            .close_response("close")
            .build();
        dialog.add_responses(&[("close", "Close"), ("sign-in", "Sign In")]);
        dialog.set_response_appearance("sign-in", adw::ResponseAppearance::Suggested);
        dialog.set_response_enabled("sign-in", targets(opened, "", "").is_ok());
        let enable = {
            let dialog = dialog.clone();
            let (link, address, fingerprint) = (link.clone(), address.clone(), fingerprint.clone());
            move || {
                dialog.set_response_enabled(
                    "sign-in",
                    targets(&link.text(), &address.text(), &fingerprint.text()).is_ok(),
                );
            }
        };
        for entry in [&link, &address, &fingerprint] {
            let enable = enable.clone();
            entry.connect_changed(move |_| enable());
        }
        let page = self.clone();
        dialog.connect_response(Some("sign-in"), move |dialog, _| {
            // The dialog stays to show the code: a response closes it unless stopped.
            dialog.set_can_close(false);
            let machines = match targets(&link.text(), &address.text(), &fingerprint.text()) {
                Ok(machines) => machines,
                Err(err) => {
                    show(&message, &err, true);
                    dialog.set_can_close(true);
                    return;
                }
            };
            dialog.set_response_enabled("sign-in", false);
            show(&message, "Connecting…", false);
            page.sign_in(&ops, dialog, &message, machines);
        });
        let closing = dialog.clone();
        dialog.connect_response(Some("close"), move |_, _| {
            closing.set_can_close(true);
            closing.force_close();
        });
        dialog.present(Some(parent));
    }

    /// Signs in to each of `machines` in turn, then lets the dialog close.
    fn sign_in(
        &self,
        ops: &Rc<dyn MachineOps>,
        dialog: &adw::AlertDialog,
        message: &gtk::Label,
        mut machines: Vec<FleetMachine>,
    ) {
        if machines.is_empty() {
            dialog.set_can_close(true);
            return;
        }
        let machine = machines.remove(0);
        let shown = {
            let message = message.clone();
            let name = machine.name.clone();
            Box::new(move |code: String| {
                let on = name
                    .as_ref()
                    .map(|name| format!(" to sign in to {name}"))
                    .unwrap_or_default();
                show(
                    &message,
                    &format!(
                        "Approve this device{on} in a herder app of yours, with the code \
                         {code}. Check the app shows the same code. No app? Run /approve {code} \
                         where your passkey is."
                    ),
                    false,
                );
            })
        };
        let done = {
            let page = self.clone();
            let ops = Rc::clone(ops);
            let dialog = dialog.clone();
            let message = message.clone();
            Box::new(move |result: Result<String, String>| match result {
                Ok(name) => {
                    show(&message, &format!("Signed in to {name}."), false);
                    if machines.is_empty() {
                        dialog.set_can_close(true);
                        dialog.set_response_label("close", "Done");
                    } else {
                        page.sign_in(&ops, &dialog, &message, machines);
                    }
                }
                Err(err) => {
                    show(&message, &err, true);
                    dialog.set_can_close(true);
                    dialog.set_response_enabled("sign-in", true);
                }
            })
        };
        ops.log_in(machine, shown, done);
    }
}

#[derive(Clone, Copy)]
enum Act {
    Reconnect,
    Rename,
    Forget,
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

/// The machines to sign in to: a fleet link's, a login link's, else the one at `address`.
pub fn targets(link: &str, address: &str, fingerprint: &str) -> Result<Vec<FleetMachine>, String> {
    let link = link.trim();
    if !link.is_empty() {
        if let Ok(fleet) = FleetLink::from_str(link) {
            return Ok(fleet.machines);
        }
        return LoginUri::from_str(link)
            .map(|login| {
                vec![FleetMachine {
                    hosts: login.hosts,
                    fingerprint: login.fingerprint,
                    name: None,
                }]
            })
            .map_err(|err| err.to_string());
    }
    let (address, fingerprint) = (address.trim(), fingerprint.trim());
    if address.is_empty() || fingerprint.is_empty() {
        return Err("Paste a link, or give an address and a fingerprint.".to_owned());
    }
    let fingerprint: String = fingerprint
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect::<String>()
        .to_lowercase();
    if fingerprint.len() != 64 {
        return Err("A fingerprint is 64 hex digits.".to_owned());
    }
    Ok(vec![FleetMachine {
        hosts: vec![address.to_owned()],
        fingerprint,
        name: None,
    }])
}

/// A machine's connection in words, with its round trip when connected.
fn connection_words(machine: &Machine) -> String {
    match (&machine.connection, machine.quality.last_rtt_ms) {
        (ConnectionState::Connected, Some(rtt)) => format!("Connected · {rtt} ms"),
        (ConnectionState::Disconnected { error }, _) if !error.is_empty() => {
            format!("Offline: {error}")
        }
        (state, _) => lists::connection(state).to_owned(),
    }
}

/// What removing `account` from the machine `machine` asks: only that machine loses it.
pub fn account_removal(account: &Account, machine: &str) -> Removal {
    let provider = crate::draft::provider_name(&account.provider);
    let identity = account.email.as_deref().unwrap_or(&account.label);
    let detail = if account.label.eq_ignore_ascii_case(identity) {
        ""
    } else {
        &account.label
    };
    let (object, recovery) = match (&account.endpoint, &account.key_secret) {
        (None, _) => (
            format!("{provider} login"),
            format!("The sign-in stays on {machine}’s disk, so adding it again is instant."),
        ),
        (Some(_), Some(_)) => (
            format!("{provider} endpoint"),
            "Its key stays on the hub, so adding it again is instant.".to_owned(),
        ),
        (Some(_), None) => (
            format!("{provider} endpoint"),
            "Add it again with its endpoint and key.".to_owned(),
        ),
    };
    Removal::new(
        "Remove",
        &object,
        identity,
        Scope::Machine(machine.to_owned()),
    )
    .detail(detail)
    .also("Other machines and the hub are not changed.")
    .undo(recovery)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_is_named_by_a_link_or_its_address_and_fingerprint() {
        let fingerprint = "ab".repeat(32);
        let machines = targets("", "box.lan:7447", &fingerprint.to_uppercase()).expect("one");
        assert_eq!(machines.len(), 1);
        assert_eq!(machines[0].hosts, ["box.lan:7447"]);
        assert_eq!(machines[0].fingerprint, fingerprint);
        assert!(targets("", "box.lan:7447", "abc").is_err());
        assert!(targets("", "", "").is_err());
        assert!(targets("not a link", "", "").is_err());
    }
}
