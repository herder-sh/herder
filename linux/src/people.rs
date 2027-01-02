//! People, as the Mac's `PeopleView` and the web's: everyone on your machines, you first, each
//! with a neutral monogram and their role across your machines; a teammate's sheet with their
//! role on each machine and their devices; and Invite.
//!
//! Who is on a machine changes only with a fresh passkey assertion (`invite`,
//! `set_person_role`, `revoke_person`), and this app has no passkey: those controls stay in
//! sight and say to make the change on a Mac or iPhone. Signing a device out needs no
//! assertion from here: the machine asks your other devices to approve it.

use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use herder_protocol::{HostId, PersonInfo, Role};

use crate::design::{self, Kind};
use crate::directory::{self, Column, Device, Directory, Person};

/// What the people pages say a role is.
pub const LEGEND: &str = "Owners can do everything, terminals included. Members drive sessions and never get a terminal.";

/// Why a role, an invite or a removal is not changed here.
pub const PASSKEY: &str = "Changing who is on your machines takes your passkey: do it from your \
                           Mac or iPhone, where your passkey is.";

/// A person's role across the machines: the same on all, or different per machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FleetRole {
    Owner,
    Member,
    Custom,
}

impl FleetRole {
    /// "Owner", "Member", "Custom", as the role menus say.
    pub fn title(self) -> &'static str {
        match self {
            FleetRole::Owner => "Owner",
            FleetRole::Member => "Member",
            FleetRole::Custom => "Custom",
        }
    }
}

/// `person`'s role across `columns`: an owner on every one, a member on every one but the
/// hubs (where a member has nothing to do), else different per machine.
pub fn fleet_role(columns: &[Column], person: &Person) -> FleetRole {
    let on = |column: &Column| person.roles.get(&column.id).copied();
    if !columns.is_empty() && columns.iter().all(|c| on(c) == Some(Role::Owner)) {
        FleetRole::Owner
    } else if columns.iter().any(|c| !c.hub)
        && columns
            .iter()
            .filter(|c| !c.hub)
            .all(|c| on(c) == Some(Role::Member))
        && columns.iter().all(|c| on(c) != Some(Role::Owner))
    {
        FleetRole::Member
    } else {
        FleetRole::Custom
    }
}

/// `count` devices: "No devices yet", "1 device", "3 devices".
fn devices_count(count: usize) -> String {
    match count {
        0 => "No devices yet".to_owned(),
        1 => "1 device".to_owned(),
        n => format!("{n} devices"),
    }
}

/// Where a person can do what, as the Mac's: "Owner of every machine", "All machines",
/// "Owner on draugelis · member elsewhere".
pub fn scope(columns: &[Column], person: &Person) -> String {
    match fleet_role(columns, person) {
        FleetRole::Owner => return "Owner of every machine".to_owned(),
        FleetRole::Member => return "All machines".to_owned(),
        FleetRole::Custom => {}
    }
    let on = |column: &Column| person.roles.get(&column.id).copied();
    let hosts: Vec<&Column> = columns.iter().filter(|c| !c.hub).collect();
    let owned: Vec<&Column> = columns
        .iter()
        .filter(|c| on(c) == Some(Role::Owner))
        .collect();
    let member: Vec<&Column> = hosts
        .iter()
        .copied()
        .filter(|c| on(c) == Some(Role::Member))
        .collect();
    // A hub named after its machine says so already.
    let named: Vec<String> = owned
        .iter()
        .filter(|hub| {
            !hub.hub
                || !owned
                    .iter()
                    .any(|c| !c.hub && hub.name.starts_with(&c.name))
        })
        .map(|c| c.name.clone())
        .collect();
    let names =
        |columns: &[&Column]| -> Vec<String> { columns.iter().map(|c| c.name.clone()).collect() };
    if owned.is_empty() && member.is_empty() {
        return "No machines yet".to_owned();
    }
    if owned.is_empty() {
        return format!("Member on {}", directory::list(&names(&member)));
    }
    let owner = format!("Owner on {}", directory::list(&named));
    if member.is_empty() {
        return owner;
    }
    let elsewhere: Vec<&Column> = hosts
        .iter()
        .copied()
        .filter(|c| on(c) != Some(Role::Owner))
        .collect();
    if member == elsewhere {
        format!("{owner} · member elsewhere")
    } else {
        format!("{owner} · member on {}", directory::list(&names(&member)))
    }
}

/// The line under a person's name: where they can do what when it differs per machine, else
/// how many devices they use, which tells two people of one name apart.
pub fn subtitle(columns: &[Column], person: &Person, devices: usize) -> String {
    if fleet_role(columns, person) == FleetRole::Custom {
        scope(columns, person)
    } else {
        devices_count(devices)
    }
}

/// A person's sheet's first line: "Member on all your machines · 2 devices".
pub fn summary(columns: &[Column], person: &Person, devices: usize) -> String {
    let role = match fleet_role(columns, person) {
        FleetRole::Owner => "Owner on all your machines",
        FleetRole::Member => "Member on all your machines",
        FleetRole::Custom => "Different per machine",
    };
    match devices {
        0 => role.to_owned(),
        n => format!("{role} · {}", devices_count(n)),
    }
}

/// "Owner", "Member", "No access".
pub fn access(role: Option<Role>) -> &'static str {
    match role {
        Some(Role::Owner) => "Owner",
        Some(Role::Member) => "Member",
        None => "No access",
    }
}

/// A person's mark: their initial on a neutral tile, as every person's is.
pub fn monogram(name: &str) -> gtk::Widget {
    let initial: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
    design::mark(None, &initial)
}

/// A role menu that shows the role and says where to change it: this app has no passkey.
fn role_menu(role: FleetRole, name: &str) -> gtk::DropDown {
    let menu = gtk::DropDown::from_strings(&["Owner", "Member", "Custom"]);
    menu.set_selected(match role {
        FleetRole::Owner => 0,
        FleetRole::Member => 1,
        FleetRole::Custom => 2,
    });
    menu.set_valign(gtk::Align::Center);
    menu.set_sensitive(false);
    menu.set_tooltip_text(Some(&format!("Role of {name}\n\n{PASSKEY}")));
    menu
}

/// Opens a teammate's sheet over the widget.
pub type Show = Rc<dyn Fn(&gtk::Widget, &Person)>;

/// What People does.
#[derive(Clone)]
pub struct Actions {
    /// Opens a teammate's sheet over the widget.
    pub show: Show,
    /// Opens Invite over the widget.
    pub invite: Rc<dyn Fn(&gtk::Widget)>,
}

/// Hub's People: everyone, you first, each with their role; Invite a teammate for owners.
// screen: people
pub fn section(
    directory: &Directory,
    people: &HashMap<HostId, Vec<PersonInfo>>,
    actions: &Actions,
) -> Vec<adw::PreferencesGroup> {
    let columns = &directory.columns;
    let owner = directory.me.roles.values().any(|r| *r == Role::Owner);
    let everyone = 1 + directory.teammates.len();
    let group = adw::PreferencesGroup::builder()
        .title(crate::providers::counted("People", everyone))
        .description(LEGEND)
        .build();
    let me = &directory.me;
    let mine = gtk::Label::new(Some(&format!("You · {}", fleet_role(columns, me).title())));
    mine.add_css_class("dim-label");
    group.add(&design::data_row(
        &me.name,
        &subtitle(columns, me, directory.devices.len()),
        &monogram(&me.name),
        &[mine.upcast()],
        false,
    ));
    for person in &directory.teammates {
        let devices = directory::devices_of(columns, people, &person.id);
        let row = design::data_row(
            &person.name,
            &subtitle(columns, person, devices.len()),
            &monogram(&person.name),
            &[role_menu(fleet_role(columns, person), &person.name).upcast()],
            true,
        );
        let (show, person) = (Rc::clone(&actions.show), person.clone());
        row.connect_activated(move |row| show(row.upcast_ref(), &person));
        group.add(&row);
    }
    if owner {
        let invite = adw::ActionRow::builder()
            .title("Invite a teammate…")
            .activatable(true)
            .build();
        invite.add_css_class("accent");
        invite.add_prefix(&gtk::Image::from_icon_name("list-add-symbolic"));
        let open = Rc::clone(&actions.invite);
        invite.connect_activated(move |row| open(row.upcast_ref()));
        group.add(&invite);
    }
    let note = adw::PreferencesGroup::builder()
        .description(PASSKEY)
        .build();
    vec![group, note]
}

/// A dialog with a header bar, its title and Done, over `content`.
fn sheet(title: &str, content: &impl IsA<gtk::Widget>) -> adw::Dialog {
    let header = adw::HeaderBar::builder()
        .show_start_title_buttons(false)
        .show_end_title_buttons(false)
        .build();
    let done = design::button("Done", Kind::Primary);
    header.pack_end(&done);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(content));
    let dialog = adw::Dialog::builder()
        .title(title)
        .content_width(560)
        .child(&view)
        .build();
    let closer = dialog.clone();
    done.connect_clicked(move |_| {
        closer.close();
    });
    dialog
}

/// Invite a teammate: an invite is a link the teammate makes their passkey through, minted
/// with yours, so it is made on a Mac or iPhone; this says so, and what each role can do.
// screen: invite
pub fn invite() -> adw::Dialog {
    let page = adw::PreferencesPage::new();
    let what = adw::PreferencesGroup::builder()
        .description(
            "An invite is a link your teammate opens to join your machines with a passkey of \
             their own. You make it with your passkey, on your Mac or iPhone: Hub › People › \
             Invite a teammate.",
        )
        .build();
    page.add(&what);
    let roles = design::group("Roles", None);
    for (role, meaning) in [
        (
            "Owner",
            "Can do everything on your machines, terminals included.",
        ),
        (
            "Member",
            "Drives sessions on your machines and never gets a terminal.",
        ),
    ] {
        roles.add(
            &adw::ActionRow::builder()
                .title(role)
                .subtitle(meaning)
                .subtitle_lines(0)
                .build(),
        );
    }
    page.add(&roles);
    sheet("Invite a teammate", &page)
}

/// What a teammate's sheet does: sign one of their devices out of the machines it is on.
pub type SignOut = Rc<dyn Fn(&gtk::Widget, &Person, &Device)>;

/// A teammate's sheet: how they stand, their role on each machine, their devices, each signed
/// out on its own, and removing them, which takes a passkey.
// screen: person
pub fn person_sheet(
    directory: &Directory,
    people: &HashMap<HostId, Vec<PersonInfo>>,
    person: &Person,
    sign_out: &SignOut,
) -> adw::Dialog {
    let columns = &directory.columns;
    let owner = directory.me.roles.values().any(|r| *r == Role::Owner);
    let devices = directory::devices_of(columns, people, &person.id);
    let page = adw::PreferencesPage::new();
    let role = fleet_role(columns, person);

    let top = adw::PreferencesGroup::new();
    top.add(&design::data_row(
        &person.name,
        &summary(columns, person, devices.len()),
        &monogram(&person.name),
        &[],
        false,
    ));
    page.add(&top);

    let roles = adw::PreferencesGroup::builder()
        .description(PASSKEY)
        .build();
    let picker = adw::ComboRow::builder()
        .title("Role")
        .model(&gtk::StringList::new(&[
            "Owner on all",
            "Member on all",
            "Per machine",
        ]))
        .selected(match role {
            FleetRole::Owner => 0,
            FleetRole::Member => 1,
            FleetRole::Custom => 2,
        })
        .sensitive(false)
        .build();
    roles.add(&picker);
    page.add(&roles);
    let machines = adw::PreferencesGroup::builder().title("Machines").build();
    for column in columns {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&column.name))
            .build();
        let word = gtk::Label::new(Some(access(person.roles.get(&column.id).copied())));
        word.add_css_class("dim-label");
        row.add_suffix(&word);
        machines.add(&row);
    }
    page.add(&machines);

    if !devices.is_empty() {
        let group = adw::PreferencesGroup::builder()
            .title(crate::providers::counted("Devices", devices.len()))
            .build();
        for device in &devices {
            let mut suffixes: Vec<gtk::Widget> = Vec::new();
            let owned = owned_hosts(directory, device).len();
            if owned > 0 {
                let out = design::button(
                    &match owned {
                        1 => "Sign out of 1 machine…".to_owned(),
                        n => format!("Sign out of {n} machines…"),
                    },
                    Kind::Danger,
                );
                let (act, person, device) = (Rc::clone(sign_out), person.clone(), device.clone());
                out.connect_clicked(move |button| act(button.upcast_ref(), &person, &device));
                suffixes.push(out.upcast());
            }
            group.add(&design::data_row(
                device.name(),
                &device.summary(),
                &design::mark(Some(device.icon()), ""),
                &suffixes,
                false,
            ));
        }
        page.add(&group);
    }

    let same = adw::PreferencesGroup::builder()
        .title("Same person?")
        .description(format!(
            "If {} is you from an earlier setup, fold them into you. Approve with the passkey \
             {} was made with.",
            person.name, person.name
        ))
        .build();
    let its_me = design::button("This is me…", Kind::Secondary);
    its_me.set_sensitive(false);
    its_me.set_tooltip_text(Some(PASSKEY));
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(&person.name))
        .build();
    row.add_suffix(&its_me);
    same.add(&row);
    page.add(&same);
    if owner {
        let danger = adw::PreferencesGroup::new();
        let place = if columns.len() == 1 {
            columns[0].name.clone()
        } else {
            "all your machines".to_owned()
        };
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&format!("Remove from {place}")))
            .subtitle(PASSKEY)
            .subtitle_lines(0)
            .build();
        let remove = design::button("Remove…", Kind::Danger);
        remove.set_sensitive(false);
        row.add_suffix(&remove);
        danger.add(&row);
        page.add(&danger);
    }
    sheet(&person.name, &page)
}

/// The machines `device` is on that you own: only an owner signs a device out.
pub fn owned_hosts(directory: &Directory, device: &Device) -> Vec<HostId> {
    device
        .paired
        .keys()
        .filter(|host| directory.me.roles.get(*host) == Some(&Role::Owner))
        .cloned()
        .collect()
}

/// Signing `person`'s `device` out of the machines it is on that you own, stated in full.
pub fn sign_out_removal(
    directory: &Directory,
    person: &Person,
    device: &Device,
) -> crate::destructive::Removal {
    let owned = owned_hosts(directory, device);
    let names: Vec<String> = directory
        .columns
        .iter()
        .filter(|c| owned.contains(&c.id))
        .map(|c| c.name.clone())
        .collect();
    let scope = if names.len() > 1 && names.len() == directory.columns.len() {
        crate::destructive::Scope::AllMachines
    } else {
        crate::destructive::Scope::Machine(directory::list(&names))
    };
    let mut removal = crate::destructive::Removal::new(
        "Sign out",
        "device",
        &format!("{} ({})", device.name(), person.name),
        scope,
    )
    .also(format!(
        "Sessions open on it stop updating until {} signs in again.",
        person.name
    ))
    .also(
        "This computer has no passkey: your Mac or iPhone asks you to approve it, once for \
         each machine.",
    )
    .undo(format!(
        "{} signs in on it with their passkey.",
        person.name
    ));
    removal.preposition = "of";
    removal
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn column(id: &str, hub: bool) -> Column {
        Column {
            id: HostId::new(id),
            name: id.to_owned(),
            hub,
        }
    }

    fn person(roles: &[(&str, Role)]) -> Person {
        Person {
            id: "sam".to_owned(),
            name: "Sam".to_owned(),
            roles: roles
                .iter()
                .map(|(id, role)| (HostId::new(*id), *role))
                .collect::<BTreeMap<_, _>>(),
        }
    }

    #[test]
    fn a_role_is_the_same_on_all_machines_or_custom() {
        let columns = [
            column("hub", true),
            column("can", false),
            column("mbp", false),
        ];
        let owner = person(&[
            ("hub", Role::Owner),
            ("can", Role::Owner),
            ("mbp", Role::Owner),
        ]);
        assert_eq!(fleet_role(&columns, &owner), FleetRole::Owner);
        // A member on every machine but the hub, where a member has nothing to do.
        let member = person(&[("can", Role::Member), ("mbp", Role::Member)]);
        assert_eq!(fleet_role(&columns, &member), FleetRole::Member);
        let mixed = person(&[("can", Role::Owner), ("mbp", Role::Member)]);
        assert_eq!(fleet_role(&columns, &mixed), FleetRole::Custom);
        assert_eq!(scope(&columns, &mixed), "Owner on can · member elsewhere");
        assert_eq!(
            subtitle(&columns, &mixed, 2),
            "Owner on can · member elsewhere"
        );
        let hub_and_can = person(&[("hub", Role::Owner), ("can", Role::Owner)]);
        assert_eq!(scope(&columns, &hub_and_can), "Owner on hub and can");
        assert_eq!(scope(&columns, &person(&[])), "No machines yet");
        assert_eq!(subtitle(&columns, &member, 0), "No devices yet");
        assert_eq!(
            summary(&columns, &member, 2),
            "Member on all your machines · 2 devices"
        );
        assert_eq!(access(None), "No access");
    }
}
