//! A machine's workload as the web app words it (docs/specs/machine-workload.md): the reason
//! and figures a Machines row shows, the Workload section of its page and the agents working
//! on it. The figures come from the hub that lists the machine (`FleetHost::stats`); a machine
//! without them shows none, never zeros. The hub sends only its latest sample, so this browser
//! keeps the last ten minutes of them (`History`) for the lines. Unit tests cover the words,
//! the history and the lines' paths; the views are `hub_view` and `machine_view`.

use std::collections::{BTreeMap, BTreeSet};

use herder_client_core::Machine;
use herder_protocol::{HostId, HostStats, HostWarning, SessionHead, SessionStatus, Timestamp};

use crate::fleet::{self, SessionRow};
use crate::hub::{self, provider_name};

/// What the hubs of `machines` say of the host `host_id`: whether it is online, when they
/// last heard from it and its latest stats. The hub that sees it online wins, then the one
/// that heard from it last. `None` while no hub lists it.
pub fn heard(machines: &[Machine], host_id: &HostId) -> Option<Heard> {
    let hosts = machines
        .iter()
        .filter(|m| hub::is_hub(m))
        .flat_map(|hub| hub.hosts.iter().filter(|h| &h.host_id == host_id));
    let best = hosts.max_by_key(|h| (h.online, h.last_seen))?;
    Some(Heard {
        online: best.online,
        last_seen: best.last_seen,
        stats: best.stats.clone(),
    })
}

/// A host as its hub last heard of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    pub online: bool,
    pub last_seen: Timestamp,
    pub stats: Option<HostStats>,
}

/// What a warning says: "High load", "Low memory", "Disk almost full", "Overloaded".
pub fn warning_text(warning: HostWarning) -> &'static str {
    match warning {
        HostWarning::Load => "High load",
        HostWarning::Swap => "Low memory",
        HostWarning::Disk => "Disk almost full",
        HostWarning::Unknown => "Overloaded",
    }
}

/// The warnings of `stats`, joined: "High load · Disk almost full"; `None` while there are
/// none. Each says once, however many newer warnings read as overloaded.
pub fn warnings(stats: &HostStats) -> Option<String> {
    let mut said: Vec<&str> = Vec::new();
    for text in stats.warnings.iter().map(|w| warning_text(*w)) {
        if !said.contains(&text) {
            said.push(text);
        }
    }
    (!said.is_empty()).then(|| said.join(" · "))
}

/// "1 agent", "3 agents".
pub fn agents(count: usize) -> String {
    match count {
        1 => "1 agent".to_owned(),
        n => format!("{n} agents"),
    }
}

/// "34%".
pub fn percent(value: f64) -> String {
    format!("{}%", value.clamp(0.0, 100.0).round())
}

/// Memory used of total: "12.1 / 32 GB".
pub fn memory(stats: &HostStats) -> String {
    format!(
        "{} / {}",
        number(gib(stats.memory_used_bytes)),
        binary(stats.memory_total_bytes)
    )
}

/// Swap used, of its total when the host has any: "1.2 GB of 4 GB", or "None".
pub fn swap(stats: &HostStats) -> String {
    match (stats.swap_used_bytes, stats.swap_total_bytes) {
        (0, 0) => "None".to_owned(),
        (used, 0) => binary(used),
        (used, total) => format!("{} of {}", binary(used), binary(total)),
    }
}

/// Disk free on the worktree volume: "120 GB free of 500 GB".
pub fn disk(stats: &HostStats) -> String {
    format!(
        "{} free of {}",
        decimal(stats.disk_free_bytes),
        decimal(stats.disk_total_bytes)
    )
}

/// The load averages: "1.2 · 0.9 · 0.7".
pub fn load(stats: &HostStats) -> String {
    [stats.load_1m, stats.load_5m, stats.load_15m]
        .iter()
        .map(|load| format!("{:.1}", load.max(0.0)))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// "1 core", "24 cores".
pub fn cores(count: u32) -> String {
    match count {
        1 => "1 core".to_owned(),
        n => format!("{n} cores"),
    }
}

/// How long the host has been up: "12 min", "5 h", "1 day", "3 days".
pub fn uptime(seconds: u64) -> String {
    match seconds {
        ..3600 => format!("{} min", seconds / 60),
        3600..86_400 => format!("{} h", seconds / 3600),
        86_400..172_800 => "1 day".to_owned(),
        _ => format!("{} days", seconds / 86_400),
    }
}

/// Memory in use, from 0 to 100.
pub fn memory_percent(stats: &HostStats) -> f64 {
    if stats.memory_total_bytes == 0 {
        0.0
    } else {
        (100.0 * stats.memory_used_bytes as f64 / stats.memory_total_bytes as f64).clamp(0.0, 100.0)
    }
}

/// "38% · 12.1 / 32 GB": the share of memory in use, then used of total.
pub fn memory_share(stats: &HostStats) -> String {
    format!("{} · {}", percent(memory_percent(stats)), memory(stats))
}

/// Memory and swap count in binary gigabytes, as the hosts' own monitors do.
fn gib(bytes: u64) -> f64 {
    bytes as f64 / f64::from(1u32 << 30)
}

/// "32 GB", "1.5 GB", "512 MB": binary, as memory counts.
fn binary(bytes: u64) -> String {
    let gb = gib(bytes);
    if gb < 1.0 {
        format!("{} MB", (bytes as f64 / f64::from(1u32 << 20)).round())
    } else {
        format!("{} GB", number(gb))
    }
}

/// "500 GB", "9.4 GB", "1.8 TB": decimal, as disks count.
fn decimal(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    match gb {
        ..1.0 => format!("{} MB", (bytes as f64 / 1e6).round()),
        ..10.0 => format!("{} GB", number(gb)),
        ..1000.0 => format!("{} GB", gb.round()),
        _ => format!("{} TB", number(gb / 1000.0)),
    }
}

/// One decimal, without a trailing ".0": "12.1", "32".
fn number(value: f64) -> String {
    let rounded = (value * 10.0).round() / 10.0;
    if rounded.fract() == 0.0 {
        format!("{rounded:.0}")
    } else {
        format!("{rounded:.1}")
    }
}

/// How long ago a machine was last seen: "12 min ago", "2 h ago", "just now".
pub fn seen(at: Timestamp, now: Timestamp) -> String {
    match hub::ago(at, now) {
        ago if ago == "now" => "just now".to_owned(),
        ago => ago,
    }
}

/// Why a host is overloaded as its row says it, in a few words: its first reason, as the host
/// orders them; its page says every one. `None` with none.
pub fn reason(stats: &HostStats) -> Option<&'static str> {
    stats.warnings.first().map(|w| warning_text(*w))
}

/// A machine's CPU and memory over the last ten minutes, kept in this browser as its hub's
/// samples arrive: the hub sends only the latest, every 15 seconds. Samples are kept oldest
/// first, each once, and only while within `SPAN` of the newest, at most `CAPACITY` of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    samples: Vec<Sample>,
}

/// A host's CPU and memory in use at a time, each 0 to 100.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub at: Timestamp,
    pub cpu: f64,
    pub memory: f64,
}

impl History {
    /// How far back the samples kept go, in seconds: ten minutes.
    pub const SPAN: i64 = 600;
    /// How far apart the oldest and newest of a full history are, which a line spans edge to
    /// edge: 39 intervals of 15 seconds.
    pub const WIDTH: i64 = 585;
    /// Ten minutes of samples, one every 15 seconds.
    pub const CAPACITY: usize = 40;
    /// A wait between samples longer than this, three missed, breaks the line.
    pub const GAP: i64 = 60;

    /// Adds `stats` when it was sampled after the newest kept, and drops what falls out of the
    /// last ten minutes; `false` when it adds nothing.
    pub fn append(&mut self, stats: &HostStats) -> bool {
        let at = stats.sampled_at;
        if self.samples.last().is_some_and(|last| at <= last.at) {
            return false;
        }
        self.samples.push(Sample {
            at,
            cpu: stats.cpu_percent.clamp(0.0, 100.0),
            memory: memory_percent(stats),
        });
        self.samples
            .retain(|sample| at.as_second() - sample.at.as_second() < Self::SPAN);
        let over = self.samples.len().saturating_sub(Self::CAPACITY);
        self.samples.drain(..over);
        true
    }

    pub fn push(&mut self, sample: Sample) {
        self.samples.push(sample);
    }

    /// The samples kept, oldest first.
    pub fn samples(&self) -> &[Sample] {
        &self.samples
    }

    /// CPU in use over time, oldest first.
    pub fn cpu(&self) -> Vec<(Timestamp, f64)> {
        self.samples.iter().map(|s| (s.at, s.cpu)).collect()
    }

    /// Memory in use over time, oldest first.
    pub fn memory(&self) -> Vec<(Timestamp, f64)> {
        self.samples.iter().map(|s| (s.at, s.memory)).collect()
    }
}

/// `histories` with the latest sample of each host the hubs among `machines` hear from now
/// added; `false` when none adds one.
pub fn record(machines: &[Machine], histories: &mut BTreeMap<HostId, History>) -> bool {
    let hosts: BTreeSet<&HostId> = machines
        .iter()
        .filter(|m| hub::is_hub(m))
        .flat_map(|hub| hub.hosts.iter().map(|h| &h.host_id))
        .collect();
    let mut added = false;
    for host_id in hosts {
        let Some(stats) = heard(machines, host_id)
            .filter(|heard| heard.online)
            .and_then(|heard| heard.stats)
        else {
            continue;
        };
        added |= histories.entry(host_id.clone()).or_default().append(&stats);
    }
    added
}

/// A sparkline's path, as SVG path data in a `width` × `height` box: a share (0 to 100) over
/// time, on a fixed 0–100 scale so noise never looks like a spike, from the bottom edge (0) to
/// the top (100). Time runs left to right, the newest point at the right edge and `span`
/// seconds across, an older one at the left edge; a gap longer than `gap` seconds breaks the
/// line. Empty with fewer than two points: one point is no line.
pub fn sparkline(
    points: &[(Timestamp, f64)],
    span: i64,
    gap: i64,
    width: f64,
    height: f64,
) -> String {
    let (Some(newest), true) = (points.last(), points.len() >= 2 && span > 0) else {
        return String::new();
    };
    let newest = newest.0.as_second();
    let mut path = String::new();
    let mut previous: Option<i64> = None;
    for (at, value) in points {
        let at = at.as_second();
        let x = (width - (newest - at) as f64 / span as f64 * width).max(0.0);
        let y = height - value.clamp(0.0, 100.0) / 100.0 * height;
        let verb = if previous.is_some_and(|previous| at - previous <= gap) {
            'L'
        } else {
            'M'
        };
        if !path.is_empty() {
            path.push(' ');
        }
        path.push_str(&format!("{verb}{} {}", coordinate(x), coordinate(y)));
        previous = Some(at);
    }
    path
}

/// A coordinate to a hundredth, without trailing zeros: "12.5", "40", "0.33".
fn coordinate(value: f64) -> String {
    let text = format!("{:.2}", (value * 100.0).round() / 100.0);
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A session running on a machine, as Agents working lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Working {
    pub row: SessionRow,
    pub head: SessionHead,
    /// Its provider, by name; its account's id when the machine does not list it.
    pub provider: String,
}

impl Working {
    /// "acme/api · Claude Code · started 2 h ago": its project, provider and, as the session
    /// list has no turn start, how long since the session started.
    pub fn line(&self, now: Timestamp) -> String {
        let mut parts = Vec::new();
        if let Some((_, project)) = &self.row.project {
            parts.push(project.clone());
        } else if self.row.chat {
            parts.push("Chat".to_owned());
        }
        parts.push(self.provider.clone());
        if let Some(created) = self.row.created {
            parts.push(format!("started {}", hub::ago(created, now)));
        }
        parts.join(" · ")
    }
}

/// The sessions running on `machine`'s own host now, newest first: as many as its Machines row
/// counts.
pub fn working(machine: &Machine) -> Vec<Working> {
    let mut working: Vec<Working> = machine
        .sessions
        .iter()
        .filter(|head| {
            head.host_id
                .as_ref()
                .is_none_or(|host| host == &machine.host_id)
        })
        .filter(|head| head.status == SessionStatus::Running)
        .map(|head| Working {
            row: fleet::row(head, machine),
            head: head.clone(),
            provider: machine
                .accounts
                .iter()
                .find(|a| a.account_id == head.account_id)
                .map_or_else(
                    || head.account_id.to_string(),
                    |a| provider_name(&a.provider),
                ),
        })
        .collect();
    // Session ids are ULIDs: newest sorts last.
    working.sort_by(|a, b| b.row.id.cmp(&a.row.id));
    working
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const GIB: u64 = 1 << 30;

    fn stats(extra: serde_json::Value) -> HostStats {
        let mut value = json!({
            "sampled_at": "2026-12-29T10:00:00Z",
            "cpu_cores": 8,
            "cpu_percent": 34.4,
            "load_1m": 1.24,
            "load_5m": 0.9,
            "load_15m": 0.66,
            "memory_total_bytes": 32 * GIB,
            "memory_used_bytes": 13_000_000_000u64,
            "swap_total_bytes": 0,
            "swap_used_bytes": 0,
            "disk_total_bytes": 500_000_000_000u64,
            "disk_free_bytes": 120_000_000_000u64,
            "uptime_secs": 3 * 86_400 + 600
        });
        if let (Some(value), Some(extra)) = (value.as_object_mut(), extra.as_object()) {
            for (key, field) in extra {
                value.insert(key.clone(), field.clone());
            }
        }
        serde_json::from_value(value).unwrap_or_else(|err| panic!("stats: {err}"))
    }

    fn machine(extra: serde_json::Value) -> Machine {
        let mut value = json!({
            "host_id": "devbox", "name": "devbox", "addresses": [], "address": null,
            "fingerprint": "fp", "connection": "Connected",
            "quality": herder_client_core::ConnectionQuality::default(),
            "role": "owner", "user_id": null, "person_id": "me", "herder_version": null,
            "sessions": [], "hosts": [], "projects": [], "accounts": [],
            "failover": {"pin": false}, "providers": [], "terminals": [], "resources": null,
            "session_usage": {}, "hub": null, "skills": null, "session_skills": {},
            "update": null, "approvals": []
        });
        if let (Some(value), Some(extra)) = (value.as_object_mut(), extra.as_object()) {
            for (key, field) in extra {
                value.insert(key.clone(), field.clone());
            }
        }
        serde_json::from_value(value).unwrap_or_else(|err| panic!("a machine: {err}"))
    }

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap_or_else(|err| panic!("a time: {err}"))
    }

    #[test]
    fn warnings_say_why_in_order_once_each() {
        assert_eq!(warnings(&stats(json!({}))), None);
        let overloaded = stats(json!({"warnings": ["load", "disk"]}));
        assert_eq!(
            warnings(&overloaded).as_deref(),
            Some("High load · Disk almost full")
        );
        let newer = stats(json!({"warnings": ["swap", "thermal", "fans"]}));
        assert_eq!(newer.warnings[1], HostWarning::Unknown);
        assert_eq!(warnings(&newer).as_deref(), Some("Low memory · Overloaded"));
    }

    /// A row says the one reason, the host's first; the page says them all.
    #[test]
    fn a_row_gives_the_first_reason() {
        assert_eq!(reason(&stats(json!({}))), None);
        assert_eq!(
            reason(&stats(json!({"warnings": ["load", "swap"]}))),
            Some("High load")
        );
        assert_eq!(
            reason(&stats(json!({"warnings": ["disk", "disk"]}))),
            Some("Disk almost full")
        );
        assert_eq!(
            reason(&stats(json!({"warnings": ["fans"]}))),
            Some("Overloaded")
        );
    }

    #[test]
    fn the_page_figures_read_as_people_say_them() {
        let normal = stats(json!({}));
        assert_eq!(percent(normal.cpu_percent), "34%");
        assert_eq!(load(&normal), "1.2 · 0.9 · 0.7");
        assert_eq!(cores(normal.cpu_cores), "8 cores");
        assert_eq!(cores(1), "1 core");
        assert_eq!(disk(&normal), "120 GB free of 500 GB");
        assert_eq!(swap(&normal), "None");
        assert_eq!(uptime(normal.uptime_secs), "3 days");
        assert_eq!(uptime(86_400), "1 day");
        assert_eq!(uptime(5 * 3600 + 10), "5 h");
        assert_eq!(uptime(720), "12 min");
        let busy = stats(json!({
            "cpu_percent": 100.0, "load_1m": 52.0, "load_5m": 50.3, "load_15m": 47.81,
            "swap_total_bytes": 4 * GIB, "swap_used_bytes": 3 * GIB / 2,
            "disk_total_bytes": 1_800_000_000_000u64, "disk_free_bytes": 9_000_000_000u64
        }));
        assert_eq!(load(&busy), "52.0 · 50.3 · 47.8");
        assert_eq!(swap(&busy), "1.5 GB of 4 GB");
        assert_eq!(disk(&busy), "9 GB free of 1.8 TB");
        let grown = stats(json!({"swap_used_bytes": 512 * (1u64 << 20)}));
        assert_eq!(swap(&grown), "512 MB");
        assert!((memory_percent(&normal) - 100.0 * 13e9 / (32.0 * GIB as f64)).abs() < 1e-9);
        assert_eq!(memory_share(&normal), "38% · 12.1 / 32 GB");
    }

    #[test]
    fn a_hub_that_sees_the_host_online_says_its_stats() {
        let host = |online: bool, seen: &str, stats_at: Option<&str>| {
            let mut host = json!({"host_id": "devbox", "host_name": "devbox", "online": online,
                "last_seen": seen});
            if let Some(sampled) = stats_at {
                host["stats"] = serde_json::to_value(stats(json!({"sampled_at": sampled})))
                    .unwrap_or_else(|err| panic!("{err}"));
            }
            host
        };
        let stale = machine(json!({"host_id": "hub-a", "name": "a",
            "hosts": [host(false, "2026-12-29T09:00:00Z", Some("2026-12-29T08:59:00Z"))]}));
        let live = machine(json!({"host_id": "hub-b", "name": "b",
            "hosts": [host(true, "2026-12-29T08:00:00Z", None)]}));
        let heard_of = heard(&[stale.clone(), live], &HostId::new("devbox"))
            .unwrap_or_else(|| panic!("heard"));
        assert!(heard_of.online);
        assert_eq!(heard_of.stats, None);
        let offline = heard(&[stale], &HostId::new("devbox")).unwrap_or_else(|| panic!("heard"));
        assert!(!offline.online);
        let stats = offline.stats.unwrap_or_else(|| panic!("last known stats"));
        let now = at("2026-12-29T11:00:00Z");
        assert_eq!(seen(offline.last_seen, now), "2 h ago");
        assert_eq!(seen(now, now), "just now");
        assert_eq!(stats.cpu_percent, 34.4);
        assert_eq!(heard(&[machine(json!({}))], &HostId::new("devbox")), None);
    }

    #[test]
    fn the_machines_rows_of_a_fleet_say_each_ones_workload() {
        let machines = demo();
        let structure = hub::Structure::new(&machines);
        let now = at("2026-12-29T13:47:00Z");
        type Said<'a> = (&'a str, String, Option<&'a str>, Option<(String, bool)>);
        let said: Vec<Said> = structure.hubs[0]
            .machines
            .iter()
            .map(|row| {
                (
                    row.name.as_str(),
                    row.line(now),
                    row.reason,
                    row.figures.as_ref().map(|f| (percent(f.cpu), f.cpu_warns)),
                )
            })
            .collect();
        assert_eq!(
            said,
            [
                (
                    "devbox",
                    "Connected".to_owned(),
                    Some("High load"),
                    Some(("100%".to_owned(), true))
                ),
                // Offline: when it was last seen, and nothing more; its page has its figures,
                // labelled as last known.
                ("laptop", "Offline · 2 h ago".to_owned(), None, None),
                // Its hub sends no stats: no figures, never zeros.
                ("mini", "Connected".to_owned(), None, None),
                (
                    "studio",
                    "Connected".to_owned(),
                    None,
                    Some(("34%".to_owned(), false))
                ),
            ]
        );
        let devbox = &structure.hubs[0].machines[0];
        assert_eq!(devbox.running, 3);
        let figures = devbox.figures.as_ref().unwrap_or_else(|| panic!("figures"));
        assert_eq!(figures.memory.map(percent).as_deref(), Some("96%"));
        assert!(figures.memory_warns);
        let devbox = machines
            .iter()
            .find(|m| m.host_id.as_str() == "devbox")
            .unwrap_or_else(|| panic!("devbox"));
        assert_eq!(working(devbox).len(), 3);
    }

    fn demo() -> Vec<Machine> {
        let demo: herder_client_core::Demo =
            serde_json::from_str(include_str!("../tests/workload_demo.json"))
                .unwrap_or_else(|err| panic!("the fixture: {err}"));
        demo.machines.into_iter().map(|m| m.machine).collect()
    }

    fn sampled(seconds: i64, cpu: f64) -> HostStats {
        let at = at("2026-12-29T10:00:00Z")
            .checked_add(jiff::SignedDuration::from_secs(seconds))
            .unwrap_or_else(|err| panic!("{err}"));
        stats(json!({"sampled_at": at.to_string(), "cpu_percent": cpu}))
    }

    #[test]
    fn a_sample_is_kept_once_and_only_when_newer() {
        let mut history = History::default();
        assert!(history.append(&sampled(0, 10.0)));
        // The hub resends its hosts with the same sample: it is kept once.
        assert!(!history.append(&sampled(0, 10.0)));
        assert!(history.append(&sampled(15, 20.0)));
        // A listing from another hub with an older sample adds nothing.
        assert!(!history.append(&sampled(5, 99.0)));
        let cpu: Vec<f64> = history.samples().iter().map(|s| s.cpu).collect();
        assert_eq!(cpu, [10.0, 20.0]);
        assert!(history.memory().iter().all(|(_, m)| m.round() == 38.0));
    }

    #[test]
    fn the_history_keeps_the_last_ten_minutes_oldest_first() {
        let mut history = History::default();
        for index in 0..60 {
            history.append(&sampled(index * 15, index as f64));
        }
        assert_eq!(history.samples().len(), History::CAPACITY);
        let cpu: Vec<f64> = history.samples().iter().map(|s| s.cpu).collect();
        assert_eq!(cpu.first(), Some(&20.0));
        assert_eq!(cpu.last(), Some(&59.0));
        assert!(history.samples().windows(2).all(|w| w[0].at < w[1].at));
        // After a long wait only what is within ten minutes of the newest stays.
        history.append(&sampled(59 * 15 + 500, 1.0));
        let newest = history
            .samples()
            .last()
            .map(|s| s.at.as_second())
            .unwrap_or_default();
        assert!(
            history
                .samples()
                .iter()
                .all(|s| newest - s.at.as_second() < History::SPAN)
        );
        // The seven from 795 s on, and the new one.
        assert_eq!(history.samples().len(), 8);
    }

    /// Only a machine a hub hears from now gets its samples recorded, as its row shows.
    #[test]
    fn the_hubs_samples_are_recorded_per_machine() {
        let machines = demo();
        let mut histories = BTreeMap::new();
        assert!(record(&machines, &mut histories));
        let recorded: Vec<&str> = histories.keys().map(HostId::as_str).collect();
        assert_eq!(recorded, ["devbox", "studio"]);
        // The same listing again adds nothing.
        assert!(!record(&machines, &mut histories));
        assert_eq!(histories[&HostId::new("devbox")].samples().len(), 1);
    }

    /// The scale is always 0–100: a calm line stays low, never stretched to fill the box.
    #[test]
    fn a_sparkline_has_a_fixed_scale_and_breaks_at_gaps() {
        let t = |seconds: i64| {
            at("2026-12-29T10:00:00Z")
                .checked_add(jiff::SignedDuration::from_secs(seconds))
                .unwrap_or_else(|err| panic!("{err}"))
        };
        assert_eq!(sparkline(&[], 585, 60, 40.0, 20.0), "");
        // One sample is no line.
        assert_eq!(sparkline(&[(t(0), 50.0)], 585, 60, 40.0, 20.0), "");
        // 0% at the bottom, 100% at the top, the newest at the right edge.
        assert_eq!(
            sparkline(&[(t(0), 0.0), (t(15), 100.0)], 15, 60, 40.0, 20.0),
            "M0 20 L40 0"
        );
        // A calm 30–32% stays low, rather than filling the box; beyond 0–100 is clamped.
        assert_eq!(
            sparkline(
                &[(t(0), 30.0), (t(15), 32.0), (t(30), 140.0)],
                60,
                60,
                40.0,
                20.0
            ),
            "M20 14 L30 13.6 L40 0"
        );
        // More than a minute without a sample breaks the line.
        assert_eq!(
            sparkline(
                &[(t(0), 50.0), (t(90), 50.0), (t(105), 50.0)],
                105,
                60,
                105.0,
                10.0
            ),
            "M0 5 M90 5 L105 5"
        );
    }

    #[test]
    fn agents_working_are_the_running_sessions_of_the_host() {
        let machine = machine(json!({
            "projects": [{"project_id": "github.com/acme/api", "name": "acme/api", "paths": []}],
            "accounts": [{"account_id": "claude-personal", "provider": "claude",
                "label": "Personal", "usage": []}],
            "sessions": [
                {"session_id": "01MAEHN952XNK49FH8STN0C32G", "head_seq": 3, "status": "running",
                 "title": "Move invoices", "project_id": "github.com/acme/api",
                 "account_id": "claude-personal", "children_need_you": 0},
                {"session_id": "01MAEHNA1MQSK2W04FJ2BWBJ77", "head_seq": 3, "status": "idle",
                 "title": "Idle", "account_id": "claude-personal", "children_need_you": 0},
                {"session_id": "01MAEHNB0MVDA4NNRQWKWTFBN1", "head_seq": 3, "status": "running",
                 "title": "A chat", "chat": true, "account_id": "other",
                 "children_need_you": 0}
            ]
        }));
        let working = working(&machine);
        let titles: Vec<&str> = working.iter().map(|w| w.row.title.as_str()).collect();
        assert_eq!(titles, ["A chat", "Move invoices"]);
        let created = working[1].row.created.unwrap_or_else(|| panic!("created"));
        let later = created
            .checked_add(jiff::SignedDuration::from_hours(2))
            .unwrap_or_else(|err| panic!("{err}"));
        let first = &working[1];
        assert!(first.line(later).starts_with("acme/api · "));
        assert!(first.line(later).ends_with(" · started 2 h ago"));
        assert_eq!(working[0].line(later).split(" · ").nth(1), Some("other"));
    }
}
