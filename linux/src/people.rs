//! People, as the Mac app's `PeopleView` and `PersonSheet`: a row per person, you first, each
//! with the line that says where they can do what and their role across your machines; a
//! teammate's row opens their sheet, with their role on each machine and their devices, each
//! signed out on its own.
//!
//! Changing a role, removing someone and inviting are signed with a passkey on the Mac; the
//! Linux app has none, so here those stay with your Mac or iPhone. Signing a device out needs
//! no passkey of this device: the daemon asks your other devices to approve it.

use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use herder_protocol::Role;

use crate::directory::{Device, Directory, FleetRole, Kind, Person};

/// The legend under People.
pub const LEGEND: &str = "Owners can do everything, terminals included. Members drive sessions and never get a terminal.";

/// Signs a device out of every machine it is on; `done` says why when it could not.
pub type SignOut = Rc<dyn Fn(&Device, Box<dyn FnOnce(Result<(), String>)>)>;

/// A role in its box: "Owner", "Member", "Custom".
fn role_box(title: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(title));
    label.add_css_class("role-box");
    label.set_valign(gtk::Align::Center);
    label
}

fn chip(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.add_css_class("chip");
    label.set_valign(gtk::Align::Center);
    label
}

/// People: a row per person, you first; a teammate's opens their sheet.
// screen: people
pub fn section(directory: &Directory, show: Rc<dyn Fn(&Person)>) -> adw::PreferencesGroup {
    let everyone = directory.everyone();
    let group = adw::PreferencesGroup::builder()
        .title(format!("People  {}", everyone.len()))
        .description(LEGEND)
        .build();
    for person in everyone {
        let mine = person.id == directory.me.id;
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&person.name))
            .subtitle(glib::markup_escape_text(&directory.scope(person)))
            .activatable(!mine)
            .build();
        row.add_css_class("person-row");
        let avatar = adw::Avatar::new(30, Some(&person.name), true);
        row.add_prefix(&avatar);
        if mine {
            row.add_suffix(&chip("You"));
        }
        row.add_suffix(&role_box(directory.fleet_role(person).title()));
        if !mine {
            row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
            let (show, person) = (Rc::clone(&show), person.clone());
            row.connect_activated(move |_| show(&person));
        }
        group.add(&row);
    }
    group
}

/// "Different per machine · 2 devices".
pub fn summary(directory: &Directory, person: &Person) -> String {
    let role = match directory.fleet_role(person) {
        FleetRole::Owner => "Owner on all your machines",
        FleetRole::Member => "Member on all your machines",
        FleetRole::Custom => "Different per machine",
    };
    match directory.devices_of(person).len() {
        0 => role.to_owned(),
        1 => format!("{role} · 1 device"),
        n => format!("{role} · {n} devices"),
    }
}

/// A role on one machine: Owner, Member, or a dash for no access.
fn access(role: Option<Role>) -> gtk::Label {
    let (text, class) = match role {
        Some(Role::Owner) => ("Owner", "access-owner"),
        Some(Role::Member) => ("Member", "access-member"),
        None => ("—", "dim-label"),
    };
    let label = gtk::Label::new(Some(text));
    label.add_css_class(class);
    label
}

/// A teammate's sheet: their role on each of your machines, and their devices, each signed out
/// on its own.
// screen: person
pub fn sheet(
    anchor: &impl IsA<gtk::Widget>,
    directory: &Directory,
    person: &Person,
    sign_out: SignOut,
) -> adw::Dialog {
    let page = adw::PreferencesPage::new();
    let top = adw::PreferencesGroup::builder()
        .description(summary(directory, person))
        .build();
    page.add(&top);
    let machines = adw::PreferencesGroup::builder()
        .title("Per machine")
        .description("Change a role from your Mac or iPhone, which sign it with your passkey.")
        .build();
    for column in &directory.columns {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&column.name))
            .build();
        row.add_suffix(&access(person.roles.get(&column.id).copied()));
        machines.add(&row);
    }
    page.add(&machines);
    let devices = directory.devices_of(person);
    if !devices.is_empty() {
        let group = adw::PreferencesGroup::builder().title("Devices").build();
        let error = gtk::Label::builder().xalign(0.0).wrap(true).build();
        error.add_css_class("error");
        error.set_visible(false);
        for device in devices {
            let row = adw::ActionRow::builder()
                .title(device.title())
                .subtitle(if device.kind == Kind::Terminal {
                    "Signed in with herder login".to_owned()
                } else {
                    device.reach()
                })
                .build();
            let icon = gtk::Image::from_icon_name(device.icon());
            icon.add_css_class("device-tile");
            icon.set_valign(gtk::Align::Center);
            row.add_prefix(&icon);
            let button = gtk::Button::builder()
                .label("Sign Out…")
                .valign(gtk::Align::Center)
                .build();
            let (sign_out, device, error) = (Rc::clone(&sign_out), device.clone(), error.clone());
            button.connect_clicked(move |button| {
                button.set_sensitive(false);
                button.set_label("Waiting for approval…");
                let (button, error) = (button.clone(), error.clone());
                sign_out(
                    &device,
                    Box::new(move |result| match result {
                        Ok(()) => button.set_label("Signed out"),
                        Err(why) => {
                            button.set_label("Sign Out…");
                            button.set_sensitive(true);
                            crate::mcp::show(&error, &why, true);
                        }
                    }),
                );
            });
            row.add_suffix(&button);
            group.add(&row);
        }
        group.add(&error);
        page.add(&group);
    }
    let header = adw::HeaderBar::new();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&page));
    let dialog = adw::Dialog::builder()
        .title(&person.name)
        .child(&view)
        .content_width(480)
        .content_height(560)
        .build();
    dialog.present(Some(anchor));
    dialog
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashMap};

    use herder_protocol::HostId;

    use super::*;
    use crate::directory::Column;

    fn column(id: &str, hub: bool) -> Column {
        Column {
            id: HostId::new(id),
            name: id.to_owned(),
            hub,
        }
    }

    #[test]
    fn a_persons_line_says_where_they_can_do_what() {
        let person = |roles: &[(&str, Role)]| Person {
            id: "p".to_owned(),
            name: "Sam".to_owned(),
            roles: roles
                .iter()
                .map(|(id, role)| (HostId::new(*id), *role))
                .collect::<BTreeMap<_, _>>(),
        };
        let directory = Directory {
            columns: vec![
                column("draugelis", false),
                column("work", false),
                column("hub", true),
            ],
            me: person(&[]),
            devices: Vec::new(),
            teammates: Vec::new(),
            their_devices: HashMap::new(),
        };
        let all = [
            ("draugelis", Role::Owner),
            ("work", Role::Owner),
            ("hub", Role::Owner),
        ];
        assert_eq!(directory.scope(&person(&all)), "Owner of every machine");
        let members = [("draugelis", Role::Member), ("work", Role::Member)];
        assert_eq!(directory.scope(&person(&members)), "All machines");
        let mixed = [("draugelis", Role::Owner), ("work", Role::Member)];
        assert_eq!(
            directory.scope(&person(&mixed)),
            "Owner on draugelis · member elsewhere"
        );
        assert_eq!(directory.scope(&person(&[])), "No machines yet");
        assert_eq!(
            summary(&directory, &person(&mixed)),
            "Different per machine"
        );
    }
}
