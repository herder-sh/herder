//! What Hub asks of you, as the Mac app's `HubProblem`: problems, each a card at the top of Hub
//! with the one button that deals with it, counted in Hub's header; and updates, a quiet row
//! each under the machines, counted nowhere. Then your devices.

use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use herder_client_core::{ConnectionState, Machine};
use herder_protocol::{HostId, Role};

use crate::directory::{self, Directory, Kind, list};
use crate::provider_versions::{self, is_newer, provider_name};

/// What a problem's button does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fix {
    /// Add a Device's code, which another device of yours scans.
    AddDevice,
    /// Update herder on these machines when they are idle.
    UpdateHerder(Vec<HostId>),
    /// Update every CLI herder can update.
    UpdateClis,
    /// Sign the account in again on its machine.
    SignIn { host_id: HostId },
}

/// Something on your machines with the one button that deals with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub id: String,
    /// An update, which stops nothing.
    pub suggestion: bool,
    pub icon: &'static str,
    pub title: String,
    pub detail: String,
    pub action: String,
    pub fix: Fix,
}

/// The connected machines you own that run sessions on a herder older than the newest of
/// theirs, with that newest.
pub fn behind(machines: &[Machine]) -> Vec<(&Machine, String)> {
    let owned: Vec<&Machine> = machines
        .iter()
        .filter(|m| {
            m.role == Some(Role::Owner)
                && m.hosts.is_empty()
                && m.connection == ConnectionState::Connected
        })
        .collect();
    let Some(newest) = owned
        .iter()
        .filter_map(|m| m.herder_version.clone())
        .reduce(|a, b| if is_newer(&b, &a) { b } else { a })
    else {
        return Vec::new();
    };
    owned
        .into_iter()
        .filter(|m| {
            m.herder_version
                .as_deref()
                .is_none_or(|version| is_newer(&newest, version))
        })
        .map(|m| (m, newest.clone()))
        .collect()
}

/// Everything to deal with across `machines`, problems first, then suggestions: a device of
/// yours missing from a machine you own, a signed-out account, then herder and CLI updates.
pub fn found(machines: &[Machine], directory: Option<&Directory>) -> Vec<Problem> {
    let mut found = Vec::new();
    if let Some(directory) = directory {
        found.extend(missing_devices(directory));
    }
    for machine in machines.iter().filter(|m| m.role == Some(Role::Owner)) {
        for account in machine.accounts.iter().filter(|a| a.needs_login.is_some()) {
            let who = account
                .email
                .clone()
                .unwrap_or_else(|| account.label.clone());
            found.push(Problem {
                id: format!("signed-out.{}/{}", machine.host_id, account.account_id),
                suggestion: false,
                icon: "avatar-default-symbolic",
                title: format!(
                    "{} · {who} is signed out on {}",
                    provider_name(&account.provider),
                    machine.name
                ),
                detail: "Sessions there can’t use it until it signs in again.".to_owned(),
                action: "Sign In…".to_owned(),
                fix: Fix::SignIn {
                    host_id: machine.host_id.clone(),
                },
            });
        }
    }
    let behind: Vec<(&Machine, String)> = behind(machines)
        .into_iter()
        .filter(|(m, _)| m.herder_version.is_some())
        .collect();
    if let Some((_, newest)) = behind.first() {
        let mut versions: Vec<&str> = behind
            .iter()
            .filter_map(|(m, _)| m.herder_version.as_deref())
            .collect();
        versions.sort_unstable();
        versions.dedup();
        let names = list(
            &behind
                .iter()
                .map(|(m, _)| m.name.clone())
                .collect::<Vec<_>>(),
        );
        let run = if behind.len() == 1 { "runs" } else { "run" };
        found.push(Problem {
            id: "herder-update".to_owned(),
            suggestion: true,
            icon: "go-up-symbolic",
            title: format!("herder {newest} is out"),
            detail: match versions.as_slice() {
                [one] => format!("{names} {run} {one}."),
                _ => format!("{names} {run} an older herder."),
            },
            action: if behind.len() == 1 {
                "Update".to_owned()
            } else {
                format!("Update All {}", behind.len())
            },
            fix: Fix::UpdateHerder(behind.iter().map(|(m, _)| m.host_id.clone()).collect()),
        });
    }
    let clis = provider_versions::updatable(machines);
    if !clis.is_empty() {
        let mut providers: Vec<String> = clis.iter().map(|c| provider_name(&c.provider)).collect();
        providers.sort();
        providers.dedup();
        let mut hosts: Vec<String> = clis.iter().map(|c| c.machine.clone()).collect();
        hosts.sort();
        hosts.dedup();
        let has = if clis.len() == 1 {
            "has an update"
        } else if providers.len() == 1 {
            "has updates"
        } else {
            "have updates"
        };
        found.push(Problem {
            id: "cli-updates".to_owned(),
            suggestion: true,
            icon: "folder-download-symbolic",
            title: format!("{} {has}", list(&providers)),
            detail: format!("On {}.", list(&hosts)),
            action: if clis.len() == 1 {
                "Update"
            } else {
                "Update All"
            }
            .to_owned(),
            fix: Fix::UpdateClis,
        });
    }
    found
}

/// Your other devices that are not signed in to every machine you own. A terminal signs in to
/// one machine with `herder login`, so it misses none.
pub fn missing_devices(directory: &Directory) -> Vec<Problem> {
    let owned: Vec<&directory::Column> = directory
        .columns
        .iter()
        .filter(|c| !c.hub && directory.me.roles.get(&c.id) == Some(&Role::Owner))
        .collect();
    directory
        .devices
        .iter()
        .filter(|d| !d.current && d.kind != Kind::Terminal)
        .filter_map(|device| {
            let missing: Vec<String> = owned
                .iter()
                .filter(|c| !device.paired.contains_key(&c.id))
                .map(|c| c.name.clone())
                .collect();
            (!missing.is_empty()).then(|| Problem {
                id: format!("device.{}", device.id),
                suggestion: false,
                icon: device.icon(),
                title: format!("Your {} isn’t on {} yet", device.title(), list(&missing)),
                detail: format!(
                    "Show the code here, and scan it on your {} to sign in to the rest.",
                    device.title()
                ),
                action: "Add a Device".to_owned(),
                fix: Fix::AddDevice,
            })
        })
        .collect()
}

/// Hub's header line: "2 need you", or "Everything is set up" with nothing to fix.
pub fn status(problems: &[Problem]) -> String {
    match problems.iter().filter(|p| !p.suggestion).count() {
        0 => "Everything is set up".to_owned(),
        1 => "1 needs you".to_owned(),
        n => format!("{n} need you"),
    }
}

/// Whether Hub can run `fix` here: Add a Device comes with its sheet.
pub type CanFix = Rc<dyn Fn(&Fix) -> bool>;

fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .build();
    for class in classes {
        label.add_css_class(class);
    }
    label
}

/// The top of Hub: each thing that needs you as a card, with the button that fixes it.
// screen: needs-you
pub fn section(
    problems: &[Problem],
    can_fix: &CanFix,
    fix: &Rc<dyn Fn(&Fix)>,
) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(format!("Needs you  {}", problems.len()))
        .build();
    group.add_css_class("needs-you");
    for problem in problems {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&problem.title))
            .subtitle(glib::markup_escape_text(&problem.detail))
            .subtitle_lines(0)
            .title_lines(0)
            .build();
        row.add_css_class("needs-you-card");
        let mark = gtk::Image::from_icon_name(problem.icon);
        mark.add_css_class("needs-you-mark");
        mark.set_valign(gtk::Align::Center);
        row.add_prefix(&mark);
        if can_fix(&problem.fix) {
            let button = gtk::Button::builder()
                .label(&problem.action)
                .valign(gtk::Align::Center)
                .build();
            button.add_css_class("suggested-action");
            let (fix, wanted) = (Rc::clone(fix), problem.fix.clone());
            button.connect_clicked(move |_| fix(&wanted));
            row.add_suffix(&button);
        }
        group.add(&row);
    }
    group
}

/// The updates that are out, a quiet row each with its button: a newer herder, newer provider
/// CLIs. Nothing here needs you.
// screen: updates
pub fn updates(updates: &[Problem], fix: &Rc<dyn Fn(&Fix)>) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder().title("Updates").build();
    for update in updates {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&update.title))
            .subtitle(glib::markup_escape_text(&update.detail))
            .build();
        let button = gtk::Button::builder()
            .label(&update.action)
            .valign(gtk::Align::Center)
            .build();
        let (fix, wanted) = (Rc::clone(fix), update.fix.clone());
        button.connect_clicked(move |_| fix(&wanted));
        row.add_suffix(&button);
        group.add(&row);
    }
    group
}

/// Your devices: a row per Mac, iPhone, Linux app and terminal signed in as you, this one
/// marked, each with how many machines it is on.
// screen: devices
pub fn devices(directory: &Directory) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(format!("Your devices  {}", directory.devices.len()))
        .build();
    for device in &directory.devices {
        let row = adw::ActionRow::builder()
            .title(device.name())
            .subtitle(device.summary())
            .build();
        let icon = gtk::Image::from_icon_name(device.icon());
        icon.add_css_class("device-tile");
        icon.set_valign(gtk::Align::Center);
        row.add_prefix(&icon);
        if device.current {
            let tag = label("This device", &["chip"]);
            tag.set_wrap(false);
            tag.set_valign(gtk::Align::Center);
            row.add_suffix(&tag);
        }
        group.add(&row);
    }
    group
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::directory::{Column, Device, Person};
    use crate::lists::tests::machine;

    #[test]
    fn an_older_herder_and_a_device_missing_from_a_machine_are_found() {
        let mut a = machine("a", "trash-can-01", Vec::new());
        a.herder_version = Some("0.20.0".to_owned());
        let mut b = machine("b", "work-mbp", Vec::new());
        b.herder_version = Some("0.21.0".to_owned());
        let directory = Directory {
            columns: vec![
                Column {
                    id: HostId::new("a"),
                    name: "trash-can-01".to_owned(),
                    hub: false,
                },
                Column {
                    id: HostId::new("b"),
                    name: "work-mbp".to_owned(),
                    hub: false,
                },
            ],
            me: Person {
                id: "me".to_owned(),
                name: "Tomas".to_owned(),
                roles: BTreeMap::from([
                    (HostId::new("a"), Role::Owner),
                    (HostId::new("b"), Role::Owner),
                ]),
            },
            devices: vec![Device {
                id: "herder-ios".to_owned(),
                kind: Kind::Phone,
                last_seen: None,
                current: false,
                paired: BTreeMap::from([(HostId::new("b"), vec!["d1".to_owned()])]),
            }],
            teammates: Vec::new(),
            their_devices: Default::default(),
        };
        let problems = found(&[a, b], Some(&directory));
        let said: Vec<(&str, &str, &str)> = problems
            .iter()
            .map(|p| (p.title.as_str(), p.detail.as_str(), p.action.as_str()))
            .collect();
        assert_eq!(
            said,
            [
                (
                    "Your iPhone isn’t on trash-can-01 yet",
                    "Show the code here, and scan it on your iPhone to sign in to the rest.",
                    "Add a Device"
                ),
                (
                    "herder 0.21.0 is out",
                    "trash-can-01 runs 0.20.0.",
                    "Update"
                ),
            ]
        );
        assert_eq!(status(&problems), "1 needs you");
    }
}
