//! You, the first page of Settings, as the Mac's `YouPage` and the web's: who you are across
//! your machines, your passkeys, your devices with Add a device, approving a sign-in, and what
//! to do if you lose your devices.
//!
//! A passkey is added, removed and used to approve a sign-in with a fresh assertion, which this
//! app cannot make: it has no passkey. Those entries stay, and say to do it on a Mac or iPhone.
//! Signing one of your devices out needs none from here: each machine asks your other devices
//! to approve it.

use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use herder_protocol::{HostId, PasskeyKey, PersonInfo, Role, Timestamp};

use crate::design::{self, Kind};
use crate::directory::{Column, Device, Directory};

/// Why a passkey or an approval is not done here.
pub const PASSKEY: &str =
    "This computer has no passkey: do this from your Mac or iPhone, where your passkey is.";

/// One of your passkeys, as the machines that know it list it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Passkey {
    pub key: PasskeyKey,
    /// The machines that know you by it.
    pub machines: Vec<Column>,
}

/// "cHJv…YmU0" of a long credential id; a short one whole.
fn short(credential_id: &str) -> String {
    let chars: Vec<char> = credential_id.chars().collect();
    if chars.len() <= 10 {
        return credential_id.to_owned();
    }
    let head: String = chars[..4].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}…{tail}")
}

impl Passkey {
    /// Where it is kept, from the authenticator that made it: "1Password"; else "Passkey".
    pub fn title(&self) -> String {
        store(self.key.aaguid.as_deref())
            .unwrap_or("Passkey")
            .to_owned()
    }
}

/// The password manager an authenticator's AAGUID names, as the web's list.
pub fn store(aaguid: Option<&str>) -> Option<&'static str> {
    const KNOWN: [(&str, &str); 17] = [
        ("fbfc3007-154e-4ecc-8c0b-6e020557d7bd", "Apple Passwords"),
        ("dd4ec289-e01d-41c9-bb89-70fa845d4bf2", "Apple Passwords"),
        ("bada5566-a7aa-401f-bd96-45619a55120d", "1Password"),
        ("d548826e-79b4-db40-a3d8-11116f7e8349", "Bitwarden"),
        (
            "ea9b8d66-4d01-1d21-3ce4-b6b48cb575d4",
            "Google Password Manager",
        ),
        ("adce0002-35bc-c60a-648b-0b25f1f05503", "Chrome on Mac"),
        ("531126d6-e717-415c-9320-3d9aa6981239", "Dashlane"),
        ("b84e4048-15dc-4dd0-8640-f4f60813c8af", "NordPass"),
        ("0ea242b4-43c4-4a1b-8b17-dd6d0b6baec6", "Keeper"),
        ("50726f74-6f6e-5061-7373-50726f746f6e", "Proton Pass"),
        ("fdb141b2-5d84-443e-8a35-4698c205a502", "KeePassXC"),
        ("08987058-cadc-4b81-b6e1-30de50dcbe96", "Windows Hello"),
        ("ee882879-721c-4913-9775-3dfcce97072a", "YubiKey"),
        ("2fc0579f-8113-47ea-b116-bb5a8db9202a", "YubiKey"),
        ("cb69481e-8ff7-4039-93ec-0a2729a154a8", "YubiKey"),
        ("a4e9fc6d-4cbe-4758-b8ba-37598bb5bbaa", "YubiKey"),
        ("149a2021-8ef6-4133-96b8-81f8d5b7f1f5", "YubiKey"),
    ];
    let aaguid = aaguid?.to_ascii_lowercase();
    KNOWN
        .iter()
        .find(|(id, _)| *id == aaguid)
        .map(|(_, name)| *name)
}

/// You across the machines you are on: your passkeys and your devices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct You {
    pub name: String,
    pub roles: std::collections::BTreeMap<HostId, Role>,
    /// The machines you are on.
    pub columns: Vec<Column>,
    pub passkeys: Vec<Passkey>,
    pub devices: Vec<Device>,
}

/// `count` machines: "1 machine", "3 machines".
fn machines(count: usize) -> String {
    match count {
        1 => "1 machine".to_owned(),
        n => format!("{n} machines"),
    }
}

impl You {
    /// You from `directory`, with your passkeys as each machine lists them in `people`.
    pub fn new(directory: &Directory, people: &HashMap<HostId, Vec<PersonInfo>>) -> Self {
        let me = &directory.me;
        let columns: Vec<Column> = directory
            .columns
            .iter()
            .filter(|c| me.roles.contains_key(&c.id))
            .cloned()
            .collect();
        let mut passkeys: Vec<Passkey> = Vec::new();
        for column in &columns {
            let Some(mine) = people
                .get(&column.id)
                .and_then(|listed| listed.iter().find(|p| p.person_id.as_str() == me.id))
            else {
                continue;
            };
            for key in &mine.passkeys {
                let at = match passkeys
                    .iter()
                    .position(|p| p.key.credential_id == key.credential_id)
                {
                    Some(at) => at,
                    None => {
                        passkeys.push(Passkey {
                            key: key.clone(),
                            machines: Vec::new(),
                        });
                        passkeys.len() - 1
                    }
                };
                let passkey = &mut passkeys[at];
                // A machine added to before daemons kept these may lack them; another has them.
                if passkey.key.aaguid.is_none() {
                    passkey.key.aaguid.clone_from(&key.aaguid);
                }
                if let Some(added) = key.added_at
                    && passkey.key.added_at.is_none_or(|was| added < was)
                {
                    passkey.key.added_at = Some(added);
                }
                passkey.machines.push(column.clone());
            }
        }
        passkeys.sort_by_key(|p| p.key.added_at);
        Self {
            name: me.name.clone(),
            roles: me.roles.clone(),
            columns,
            passkeys,
            devices: directory.devices.clone(),
        }
    }

    /// "Owner of 3 machines", "Owner of 2 machines · member of 1", "Member of 2 machines".
    pub fn role_line(&self) -> String {
        let owned = self
            .columns
            .iter()
            .filter(|c| self.roles.get(&c.id) == Some(&Role::Owner))
            .count();
        let member = self.columns.len() - owned;
        match (owned, member) {
            (0, 0) => "On no machines yet".to_owned(),
            (_, 0) => format!("Owner of {}", machines(owned)),
            (0, _) => format!("Member of {}", machines(member)),
            _ => format!("Owner of {} · member of {member}", machines(owned)),
        }
    }

    /// A passkey's line: when it was added, and its reach when some machines do not know it.
    pub fn summary(&self, passkey: &Passkey) -> String {
        let mut parts = Vec::new();
        if let Some(added) = passkey.key.added_at {
            parts.push(format!("added {}", day(added)));
        }
        if passkey.machines.len() < self.columns.len() {
            parts.push(format!(
                "on {} of {}",
                passkey.machines.len(),
                machines(self.columns.len())
            ));
        }
        let line = capitalized(&parts.join(" · "));
        // A second passkey in the same place: its id, as it is, alone tells the two apart.
        let shared = self
            .passkeys
            .iter()
            .filter(|p| p.title() == passkey.title())
            .count()
            > 1;
        if !shared {
            return line;
        }
        let id = short(&passkey.key.credential_id);
        if parts.is_empty() {
            id
        } else {
            format!("{id} · {}", parts.join(" · "))
        }
    }

    /// The machines `device` is on that you own: only an owner signs a device out.
    pub fn owned_hosts(&self, device: &Device) -> Vec<HostId> {
        device
            .paired
            .keys()
            .filter(|host| self.roles.get(*host) == Some(&Role::Owner))
            .cloned()
            .collect()
    }

    /// Whether losing one passkey still leaves you a way in.
    pub fn covered(&self) -> bool {
        self.passkeys.len() >= 2
    }

    /// "2 passkeys and 3 devices.", or in how many places they are kept when it is known.
    pub fn coverage(&self) -> String {
        let count = |n: usize, one: &str, none: &str| match n {
            0 => none.to_owned(),
            1 => format!("1 {one}"),
            n => format!("{n} {one}s"),
        };
        let keys = count(self.passkeys.len(), "passkey", "No passkeys");
        let devices = count(self.devices.len(), "device", "no devices");
        let stores: Vec<&str> = self
            .passkeys
            .iter()
            .filter_map(|p| store(p.key.aaguid.as_deref()))
            .collect();
        let mut places = stores.clone();
        places.sort_unstable();
        places.dedup();
        if stores.len() == self.passkeys.len() && places.len() > 1 {
            format!("{keys} in {} places, and {devices}.", places.len())
        } else {
            format!("{keys} and {devices}.")
        }
    }
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// A day, as a passkey's was added: "3 Dec 2026".
fn day(at: Timestamp) -> String {
    at.strftime("%-d %b %Y").to_string()
}

/// Asks, then signs one of your devices out, over the widget that asked.
pub type SignOut = Rc<dyn Fn(&gtk::Widget, &Device)>;

/// What You does.
#[derive(Clone)]
pub struct Actions {
    /// Opens Add a device.
    pub add_device: Rc<dyn Fn()>,
    /// Asks, then signs one of your devices out of the machines it is on.
    pub sign_out: SignOut,
}

/// A row that adds something, in the accent: "Add a passkey…".
fn add_row(title: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .activatable(true)
        .build();
    row.add_css_class("accent");
    row.add_prefix(&gtk::Image::from_icon_name("list-add-symbolic"));
    row
}

/// A sheet of its own inside Settings, with its title.
fn subpage(dialog: &adw::PreferencesDialog, title: &str, page: &adw::PreferencesPage) {
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(page));
    dialog.push_subpage(
        &adw::NavigationPage::builder()
            .title(title)
            .child(&view)
            .build(),
    );
}

/// Settings' You page, empty until [`groups`] fill it.
pub fn page() -> adw::PreferencesPage {
    adw::PreferencesPage::builder()
        .title("You")
        .icon_name("avatar-default-symbolic")
        .build()
}

/// What You says while your machines are asked who you are.
pub fn asking() -> Vec<adw::PreferencesGroup> {
    vec![
        adw::PreferencesGroup::builder()
            .description("Asking your machines who you are…")
            .build(),
    ]
}

/// You: who you are, your passkeys, your devices, approving a sign-in, and recovery.
// screen: you
pub fn groups(
    dialog: &adw::PreferencesDialog,
    you: &You,
    actions: &Actions,
) -> Vec<adw::PreferencesGroup> {
    let page = Groups::default();

    let top = adw::PreferencesGroup::new();
    top.add(&design::data_row(
        &you.name,
        &you.role_line(),
        &crate::people::monogram(&you.name),
        &[],
        false,
    ));
    page.add(&top);

    let passkeys = adw::PreferencesGroup::builder()
        .title(crate::providers::counted("Passkeys", you.passkeys.len()))
        .build();
    for passkey in &you.passkeys {
        let row = design::data_row(
            &passkey.title(),
            &you.summary(passkey),
            &design::mark(Some("dialog-password-symbolic"), ""),
            &[],
            true,
        );
        let (shown, you_now, passkey) = (dialog.downgrade(), you.clone(), passkey.clone());
        row.connect_activated(move |_| {
            if let Some(dialog) = shown.upgrade() {
                passkey_page(&dialog, &you_now, &passkey);
            }
        });
        passkeys.add(&row);
    }
    let add = add_row("Add a passkey…");
    let shown = dialog.downgrade();
    add.connect_activated(move |_| {
        if let Some(dialog) = shown.upgrade() {
            add_passkey(&dialog);
        }
    });
    passkeys.add(&add);
    page.add(&passkeys);

    let devices = adw::PreferencesGroup::builder()
        .title(crate::providers::counted("Devices", you.devices.len()))
        .build();
    for device in &you.devices {
        let mut suffixes: Vec<gtk::Widget> = Vec::new();
        if device.current {
            let this = gtk::Label::new(Some("This device"));
            this.add_css_class("dim-label");
            suffixes.push(this.upcast());
        } else if !you.owned_hosts(device).is_empty() {
            let out = design::button("Sign out…", Kind::Danger);
            let (act, device) = (Rc::clone(&actions.sign_out), device.clone());
            out.connect_clicked(move |button| act(button.upcast_ref(), &device));
            suffixes.push(out.upcast());
        }
        devices.add(&design::data_row(
            device.name(),
            &device.summary(),
            &design::mark(Some(device.icon()), ""),
            &suffixes,
            false,
        ));
    }
    let add = add_row("Add a device…");
    let open = Rc::clone(&actions.add_device);
    add.connect_activated(move |_| open());
    devices.add(&add);
    page.add(&devices);

    let others = design::group("Other devices and browsers", None);
    let approve = design::data_row(
        "Approve a sign-in…",
        "A terminal’s or browser’s code, or a herder link",
        &design::mark(Some("object-select-symbolic"), ""),
        &[],
        true,
    );
    let shown = dialog.downgrade();
    approve.connect_activated(move |_| {
        if let Some(dialog) = shown.upgrade() {
            approve_sign_in(&dialog);
        }
    });
    others.add(&approve);
    page.add(&others);

    let recovery = design::group("Recovery", None);
    let cover = if you.covered() {
        format!("Covered: {}", you.coverage().trim_end_matches('.'))
    } else {
        "Add a second passkey so losing one never locks you out".to_owned()
    };
    let row = design::data_row(
        "If you lose your devices",
        &cover,
        &design::mark(Some("security-high-symbolic"), ""),
        &[],
        true,
    );
    let (shown, you_now) = (dialog.downgrade(), you.clone());
    row.connect_activated(move |_| {
        if let Some(dialog) = shown.upgrade() {
            recovery_page(&dialog, &you_now);
        }
    });
    recovery.add(&row);
    page.add(&recovery);
    page.0.into_inner()
}

/// The groups a page gets, in order.
#[derive(Default)]
struct Groups(std::cell::RefCell<Vec<adw::PreferencesGroup>>);

impl Groups {
    fn add(&self, group: &adw::PreferencesGroup) {
        self.0.borrow_mut().push(group.clone());
    }
}

/// A passkey's page: where it is kept, when it was added, the machines that know you by it,
/// and removing it, which takes another of your passkeys.
// screen: passkey
pub fn passkey_page(dialog: &adw::PreferencesDialog, you: &You, passkey: &Passkey) {
    let page = adw::PreferencesPage::new();
    let facts = adw::PreferencesGroup::new();
    let mut rows = vec![("Kept in", passkey.title())];
    if let Some(added) = passkey.key.added_at {
        rows.push(("Added", day(added)));
    }
    rows.push(("Credential", passkey.key.credential_id.clone()));
    for (label, value) in rows {
        let row = adw::ActionRow::builder()
            .title(label)
            .subtitle(glib::markup_escape_text(&value))
            .subtitle_selectable(true)
            .build();
        row.add_css_class("property");
        facts.add(&row);
    }
    page.add(&facts);
    let known = adw::PreferencesGroup::builder()
        .title(crate::providers::counted(
            "Known by",
            passkey.machines.len(),
        ))
        .build();
    for machine in &passkey.machines {
        known.add(
            &adw::ActionRow::builder()
                .title(glib::markup_escape_text(&machine.name))
                .build(),
        );
    }
    page.add(&known);
    let danger = adw::PreferencesGroup::new();
    let row = adw::ActionRow::builder()
        .title("Remove passkey")
        .subtitle(if you.passkeys.len() < 2 {
            "It’s your only one: add another before removing it.".to_owned()
        } else {
            PASSKEY.to_owned()
        })
        .subtitle_lines(0)
        .build();
    let remove = design::button("Remove…", Kind::Danger);
    remove.set_sensitive(false);
    row.add_suffix(&remove);
    danger.add(&row);
    page.add(&danger);
    subpage(dialog, &passkey.title(), &page);
}

/// Add a passkey: made with one you have, on a Mac or iPhone.
// screen: add-passkey
pub fn add_passkey(dialog: &adw::PreferencesDialog) {
    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::builder()
        .description(
            "A second passkey, kept in another place, means losing one never locks you out. \
             You add it with a passkey you have, so it is made on your Mac or iPhone: \
             Settings › You › Add a passkey.",
        )
        .build();
    page.add(&group);
    let note = adw::PreferencesGroup::builder()
        .description(PASSKEY)
        .build();
    page.add(&note);
    subpage(dialog, "Add a passkey", &page);
}

/// Approve a sign-in: a terminal's or browser's code is approved with your passkey, so on a
/// Mac or iPhone; this says where.
fn approve_sign_in(dialog: &adw::PreferencesDialog) {
    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::builder()
        .description(
            "A terminal signing in with herder login, or a browser opening the web app, shows a \
             code. Approve it with your passkey: on your Mac or iPhone, open Settings › You › \
             Approve a sign-in, or the herder link it shows.",
        )
        .build();
    page.add(&group);
    let note = adw::PreferencesGroup::builder()
        .description(PASSKEY)
        .build();
    page.add(&note);
    subpage(dialog, "Approve a sign-in", &page);
}

/// If you lose your devices: how to get back in, written down before it is needed, and whether
/// you are covered.
// screen: recovery
pub fn recovery_page(dialog: &adw::PreferencesDialog, you: &You) {
    let page = adw::PreferencesPage::new();
    let cover = adw::PreferencesGroup::new();
    let (title, detail, covered) = if you.covered() {
        ("You’re covered".to_owned(), you.coverage(), true)
    } else {
        (
            "Add a second passkey".to_owned(),
            "With one passkey, losing it locks you out of every machine.".to_owned(),
            false,
        )
    };
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(detail)
        .subtitle_lines(0)
        .build();
    if covered {
        row.add_prefix(&design::mark(Some("object-select-symbolic"), ""));
    } else {
        // Only the dot carries the colour: it needs you.
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.add_css_class("ds-dot");
        dot.add_css_class("warning");
        dot.set_valign(gtk::Align::Center);
        row.add_prefix(&dot);
    }
    cover.add(&row);
    page.add(&cover);
    let cases = design::group("What to do", None);
    for (icon, title, detail) in [
        (
            "phone-symbolic",
            "Lost one device",
            "Sign it out from any other: You › Devices. It can’t use your machines after that.",
        ),
        (
            "dialog-password-symbolic",
            "Lost every device",
            "Your passkey is synced. On a new device, open app.herder.sh, paste a machine’s \
             address or a herder link, and sign in with your passkey.",
        ),
        (
            "utilities-terminal-symbolic",
            "Lost your passkeys too",
            "Anyone with a shell on a machine can run herder claim to become its owner. Do it \
             on each, then remove the old you.",
        ),
    ] {
        let row = design::data_row(title, detail, &design::mark(Some(icon), ""), &[], false);
        wrap_subtitles(row.upcast_ref());
        cases.add(&row);
    }
    page.add(&cases);
    subpage(dialog, "If you lose your devices", &page);
}

/// Lets each second line under `widget` wrap: recovery's steps are sentences to read whole.
fn wrap_subtitles(widget: &gtk::Widget) {
    if let Some(label) = widget.downcast_ref::<gtk::Label>()
        && label.has_css_class("ds-row-subtitle")
    {
        label.set_ellipsize(gtk::pango::EllipsizeMode::None);
        label.set_wrap(true);
        label.set_xalign(0.0);
    }
    let mut child = widget.first_child();
    while let Some(next) = child {
        wrap_subtitles(&next);
        child = next.next_sibling();
    }
}

/// Signing one of your devices out of the machines it is on, stated in full.
pub fn sign_out_removal(you: &You, device: &Device) -> crate::destructive::Removal {
    let owned = you.owned_hosts(device);
    let names: Vec<String> = you
        .columns
        .iter()
        .filter(|c| owned.contains(&c.id))
        .map(|c| c.name.clone())
        .collect();
    let scope = if names.len() > 1 && names.len() == you.columns.len() {
        crate::destructive::Scope::AllMachines
    } else {
        crate::destructive::Scope::Machine(crate::directory::list(&names))
    };
    let mut removal = crate::destructive::Removal::new("Sign out", "your", device.name(), scope)
        .also("Sessions open on it stop updating until you sign in on it again.")
        .also(
            "This computer has no passkey: your Mac or iPhone asks you to approve it, once for \
         each machine.",
        )
        .undo("Sign in on it again with your passkey.");
    removal.preposition = "of";
    removal
}

#[cfg(test)]
mod tests {
    use super::*;

    fn people() -> (Directory, HashMap<HostId, Vec<PersonInfo>>) {
        let key = |id: &str, aaguid: Option<&str>, added: &str| serde_json::json!({ "credential_id": id, "public_key": "k", "aaguid": aaguid, "added_at": added });
        let mut people = HashMap::new();
        for (host, keys) in [
            (
                "can",
                vec![
                    key(
                        "one",
                        Some("bada5566-a7aa-401f-bd96-45619a55120d"),
                        "2026-11-01T00:00:00Z",
                    ),
                    key(
                        "two",
                        Some("fbfc3007-154e-4ecc-8c0b-6e020557d7bd"),
                        "2026-12-03T00:00:00Z",
                    ),
                ],
            ),
            (
                "mbp",
                vec![key(
                    "one",
                    Some("bada5566-a7aa-401f-bd96-45619a55120d"),
                    "2026-11-01T00:00:00Z",
                )],
            ),
        ] {
            people.insert(
                HostId::new(host),
                serde_json::from_value(serde_json::json!([
                    { "person_id": "me", "name": "Robin", "role": if host == "can" { "owner" } else { "member" },
                      "passkeys": keys, "devices": [] },
                ]))
                .expect("people"),
            );
        }
        let mut machines = Vec::new();
        for host in ["can", "mbp"] {
            let mut machine = crate::lists::tests::machine(host, host, Vec::new());
            machine.person_id = Some(herder_protocol::PersonId::new("me"));
            machines.push(machine);
        }
        (
            Directory::new(&machines, &people).expect("a directory"),
            people,
        )
    }

    #[test]
    fn you_have_each_passkey_once_with_the_machines_that_know_it() {
        let (directory, people) = people();
        let you = You::new(&directory, &people);
        assert_eq!(you.role_line(), "Owner of 1 machine · member of 1");
        let titles: Vec<String> = you.passkeys.iter().map(Passkey::title).collect();
        assert_eq!(titles, ["1Password", "Apple Passwords"]);
        assert_eq!(you.summary(&you.passkeys[0]), "Added 1 Nov 2026");
        assert_eq!(
            you.summary(&you.passkeys[1]),
            "Added 3 Dec 2026 · on 1 of 2 machines"
        );
        assert!(you.covered());
        assert_eq!(you.coverage(), "2 passkeys in 2 places, and no devices.");
    }

    #[test]
    fn two_passkeys_in_one_place_lead_with_their_ids() {
        let (directory, mut people) = people();
        for host in ["can", "mbp"] {
            for person in people
                .get_mut(&HostId::new(host))
                .expect("a machine's people")
            {
                for key in &mut person.passkeys {
                    key.aaguid = Some("bada5566-a7aa-401f-bd96-45619a55120d".to_owned());
                    key.credential_id = format!("{}-credential-id", key.credential_id);
                }
            }
        }
        let you = You::new(&directory, &people);
        assert_eq!(
            you.summary(&you.passkeys[0]),
            "one-…l-id · added 1 Nov 2026"
        );
        assert_eq!(
            you.summary(&you.passkeys[1]),
            "two-…l-id · added 3 Dec 2026 · on 1 of 2 machines"
        );
        assert_eq!(short("short"), "short");
    }

    #[test]
    fn an_unknown_authenticator_is_a_passkey() {
        assert_eq!(store(Some("00000000-0000-0000-0000-000000000001")), None);
        assert_eq!(
            store(Some("BADA5566-A7AA-401F-BD96-45619A55120D")),
            Some("1Password")
        );
    }
}
