//! Everyone across the fleet, one person per person, as the Mac app's `Directory`: you with
//! your devices, then your teammates, each with a role on each machine. Merged from what each
//! machine says of its people (`list_people`).

use std::collections::{BTreeMap, HashMap};

use herder_client_core::Machine;
use herder_protocol::{HostId, PersonId, PersonInfo, Role, Timestamp, UserDevice};

use crate::hub::is_hub;

/// A machine or hub, a column of the grid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    pub id: HostId,
    pub name: String,
    /// Hubs keep backups and secrets; a member has nothing to do on one.
    pub hub: bool,
}

/// A person and their role on each machine they can use; a machine they cannot is missing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub roles: BTreeMap<HostId, Role>,
}

/// What a device of yours is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Mac,
    Phone,
    /// The Linux app.
    Linux,
    /// A terminal signed in with `herder login`.
    Terminal,
}

/// One of your devices: a Mac, an iPhone, a Linux app, or a terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// Its client's name, `herder-macos`.
    pub id: String,
    pub kind: Kind,
    pub last_seen: Option<Timestamp>,
    /// The device showing this.
    pub current: bool,
    /// Its pairing on each machine, to sign it out of every one.
    pub paired: BTreeMap<HostId, Vec<String>>,
}

/// Each client's name, and the kind of device it runs on.
const KINDS: [(&str, Kind); 5] = [
    ("herder-macos", Kind::Mac),
    ("herder-ios", Kind::Phone),
    ("herder-gtk", Kind::Linux),
    ("herder-tui", Kind::Terminal),
    ("herder-cli", Kind::Terminal),
];

/// This app's client name, as its pairings carry it.
pub const THIS_CLIENT: &str = "herder-gtk";

impl Device {
    /// "This Mac", "iPhone", "Linux", "Terminal".
    pub fn title(&self) -> String {
        match (self.kind, self.current) {
            (Kind::Mac, true) => "This Mac",
            (Kind::Mac, false) => "Mac",
            (Kind::Phone, true) => "This iPhone",
            (Kind::Phone, false) => "iPhone",
            (Kind::Linux, true) => "This computer",
            (Kind::Linux, false) => "Linux",
            (Kind::Terminal, _) => "Terminal",
        }
        .to_owned()
    }

    /// Its name in a list of devices: "Mac", "iPhone", "Linux", "Terminal".
    pub fn name(&self) -> &'static str {
        match self.kind {
            Kind::Mac => "Mac",
            Kind::Phone => "iPhone",
            Kind::Linux => "Linux",
            Kind::Terminal => "Terminal",
        }
    }

    /// "On 1 machine", "On 5 machines".
    pub fn reach(&self) -> String {
        match self.paired.len() {
            1 => "On 1 machine".to_owned(),
            n => format!("On {n} machines"),
        }
    }

    /// Your devices row's line: a terminal is signed in to the one it runs on.
    pub fn summary(&self) -> String {
        if self.kind == Kind::Terminal {
            "Signed in with herder login".to_owned()
        } else {
            self.reach()
        }
    }

    pub fn icon(&self) -> &'static str {
        match self.kind {
            Kind::Mac | Kind::Linux => "computer-symbolic",
            Kind::Phone => "phone-symbolic",
            Kind::Terminal => "utilities-terminal-symbolic",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Directory {
    pub columns: Vec<Column>,
    pub me: Person,
    pub devices: Vec<Device>,
    pub teammates: Vec<Person>,
}

/// "a", "a and b", "a, b and c".
pub fn list(names: &[String]) -> String {
    crate::remote::joined(names)
}

impl Directory {
    /// The fleet's people from each machine's, one person per person id; your devices are
    /// yours across the machines, by kind. `None` until a machine lists its people.
    pub fn new(machines: &[Machine], people: &HashMap<HostId, Vec<PersonInfo>>) -> Option<Self> {
        if people.is_empty() {
            return None;
        }
        let columns: Vec<Column> = machines
            .iter()
            .filter(|m| people.contains_key(&m.host_id))
            .map(|m| Column {
                id: m.host_id.clone(),
                name: m.name.clone(),
                hub: is_hub(m),
            })
            .collect();
        // You: the person most of the machines say this device acts for.
        let mut votes: BTreeMap<&PersonId, usize> = BTreeMap::new();
        for id in machines.iter().filter_map(|m| m.person_id.as_ref()) {
            *votes.entry(id).or_default() += 1;
        }
        let me: Option<PersonId> = votes
            .into_iter()
            .max_by_key(|(_, count)| *count)
            .map(|(id, _)| id.clone());
        let mut found: HashMap<PersonId, Person> = HashMap::new();
        let mut order: Vec<PersonId> = Vec::new();
        for column in &columns {
            for info in people.get(&column.id).into_iter().flatten() {
                let person = found.entry(info.person_id.clone()).or_insert_with(|| {
                    order.push(info.person_id.clone());
                    Person {
                        id: info.person_id.to_string(),
                        name: info.name.clone(),
                        roles: BTreeMap::new(),
                    }
                });
                person.roles.insert(column.id.clone(), info.role);
            }
        }
        let mine = me
            .as_ref()
            .and_then(|me| found.get(me).cloned())
            .unwrap_or_else(|| Person {
                id: me.as_ref().map(ToString::to_string).unwrap_or_default(),
                name: "You".to_owned(),
                roles: BTreeMap::new(),
            });
        let paired: Vec<(HostId, UserDevice)> = columns
            .iter()
            .flat_map(|column| {
                people
                    .get(&column.id)
                    .into_iter()
                    .flatten()
                    .filter(|info| me.as_ref() == Some(&info.person_id))
                    .flat_map(|info| info.devices.iter().map(|d| (column.id.clone(), d.clone())))
            })
            .collect();
        let teammates = order
            .iter()
            .filter(|id| Some(*id) != me.as_ref())
            .filter_map(|id| found.get(id).cloned())
            .collect();
        Some(Self {
            columns,
            me: mine,
            devices: devices(&paired),
            teammates,
        })
    }
}

/// The devices of the teammate `person` across `columns`, as yours are counted: one per kind
/// of client, none of them this device.
pub fn devices_of(
    columns: &[Column],
    people: &HashMap<HostId, Vec<PersonInfo>>,
    person: &str,
) -> Vec<Device> {
    let paired: Vec<(HostId, UserDevice)> = columns
        .iter()
        .flat_map(|column| {
            people
                .get(&column.id)
                .into_iter()
                .flatten()
                .filter(|info| info.person_id.as_str() == person)
                .flat_map(|info| info.devices.iter().map(|d| (column.id.clone(), d.clone())))
        })
        .collect();
    let mut found = devices(&paired);
    for device in &mut found {
        device.current = false;
    }
    found
}

/// Your devices, one per kind of client: each machine pairs a device of its own.
fn devices(paired: &[(HostId, UserDevice)]) -> Vec<Device> {
    let mut found: Vec<Device> = Vec::new();
    for (client, kind) in KINDS {
        let mine: Vec<&(HostId, UserDevice)> = paired
            .iter()
            .filter(|(_, d)| d.client.starts_with(&format!("{client}/")) && !d.host_only)
            .collect();
        if mine.is_empty() {
            continue;
        }
        let last_seen = mine.iter().filter_map(|(_, d)| d.last_seen).max();
        let mut on: BTreeMap<HostId, Vec<String>> = BTreeMap::new();
        for (host, device) in &mine {
            on.entry(host.clone())
                .or_default()
                .push(device.device_id.to_string());
        }
        // Two clients make one terminal: the first seen keeps it.
        if kind == Kind::Terminal
            && let Some(terminal) = found.iter_mut().find(|d| d.kind == Kind::Terminal)
        {
            for (host, ids) in on {
                terminal.paired.entry(host).or_default().extend(ids);
            }
            continue;
        }
        found.push(Device {
            id: client.to_owned(),
            kind,
            last_seen,
            current: client == THIS_CLIENT,
            paired: on,
        });
    }
    // This device first, as the Mac's This Mac is.
    found.sort_by_key(|device| !device.current);
    found
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::lists::tests::machine;

    fn person(id: &str, name: &str, role: &str, devices: serde_json::Value) -> PersonInfo {
        serde_json::from_value(json!({
            "person_id": id, "name": name, "role": role, "passkeys": [], "devices": devices,
        }))
        .expect("a person")
    }

    fn device(id: &str, client: &str) -> serde_json::Value {
        json!({ "device_id": id, "client": client, "paired_at": "2026-11-01T00:00:00Z", "online": true })
    }

    #[test]
    fn your_devices_are_one_per_kind_across_the_machines() {
        let mut a = machine("a", "a", Vec::new());
        a.person_id = Some(PersonId::new("me"));
        let b = machine("b", "b", Vec::new());
        let people = HashMap::from([
            (
                HostId::new("a"),
                vec![
                    person(
                        "me",
                        "Robin",
                        "owner",
                        json!([
                            device("d1", "herder-macos/1.0"),
                            device("d2", "herder-gtk/0.27")
                        ]),
                    ),
                    person("sam", "Sam", "member", json!([])),
                ],
            ),
            (
                HostId::new("b"),
                vec![person(
                    "me",
                    "Robin",
                    "owner",
                    json!([device("d3", "herder-macos/1.0")]),
                )],
            ),
        ]);
        let directory = Directory::new(&[a, b], &people).expect("a directory");
        assert_eq!(directory.me.name, "Robin");
        assert_eq!(directory.teammates.len(), 1);
        let titles: Vec<(String, String)> = directory
            .devices
            .iter()
            .map(|d| (d.title(), d.summary()))
            .collect();
        assert_eq!(
            titles,
            [
                ("This computer".to_owned(), "On 1 machine".to_owned()),
                ("Mac".to_owned(), "On 2 machines".to_owned()),
            ]
        );
    }
}
