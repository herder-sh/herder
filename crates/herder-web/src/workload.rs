//! A machine's workload as the web app words it (docs/specs/machine-workload.md): the line a
//! Machines row adds, the Workload section of its page and the agents working on it. The
//! figures come from the hub that lists the machine (`FleetHost::stats`); a machine without
//! them shows none, never zeros. Unit tests cover the words; the views are `hub_view` and
//! `machine_view`.

use std::collections::{BTreeSet, HashMap};

use herder_client_core::Machine;
use herder_protocol::{HostId, HostStats, HostWarning, SessionHead, SessionStatus, Timestamp};

use crate::fleet::{self, SessionRow};
use crate::hub::{self, provider_name};

/// What the hubs of `machines` say of the host `host_id`: whether it is online, when they
/// last heard from it and its latest stats, from one hub's listing taken whole. The hub that
/// sees it online wins, then the one with the newest sample, then the one that heard from it
/// last, as Linux and the Apple apps choose. `None` while no hub lists it.
pub fn heard(machines: &[Machine], host_id: &HostId) -> Option<Heard> {
    let hosts = machines
        .iter()
        .filter(|m| hub::is_hub(m))
        .flat_map(|hub| hub.hosts.iter().filter(|h| &h.host_id == host_id));
    let best = hosts.max_by_key(|h| {
        (
            h.online,
            h.stats.as_ref().map(|s| s.sampled_at),
            h.last_seen,
        )
    })?;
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

/// Why the host is overloaded as its Machines row says it: its first reason, as the host
/// orders them; the page says every one. `None` with none.
pub fn reason(stats: &HostStats) -> Option<&'static str> {
    stats.warnings.first().map(|w| warning_text(*w))
}

/// The share of memory in use and how much: "92% · 58.8 / 64 GB".
pub fn memory_share(stats: &HostStats) -> String {
    format!("{} · {}", percent(memory_percent(stats)), memory(stats))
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

/// Under an offline machine's last known figures: "Figures from 2 h ago, the last its hub
/// heard from it."
pub fn last_known(stats: &HostStats, now: Timestamp) -> String {
    format!(
        "Figures from {}, the last its hub heard from it.",
        hub::ago(stats.sampled_at, now)
    )
}

/// How long ago an offline machine was last seen, as its row says it: "12m ago", "3h ago",
/// "2d ago", "just now".
pub fn seen_ago(at: Timestamp, now: Timestamp) -> String {
    let seconds = (now.as_second() - at.as_second()).max(0);
    match seconds {
        ..60 => "just now".to_owned(),
        60..3600 => format!("{}m ago", seconds / 60),
        3600..86_400 => format!("{}h ago", seconds / 3600),
        _ => format!("{}d ago", seconds / 86_400),
    }
}

/// A machine's CPU and memory over the last ten minutes, kept in the app as its hub's samples
/// arrive: the hub sends only the latest, every 15 seconds. Oldest first, each sample once,
/// only those within `SPAN` of the newest, at most `CAPACITY` of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    samples: Vec<Sample>,
}

/// A sample a [`History`] keeps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub at: Timestamp,
    /// CPU in use, 0 to 100.
    pub cpu: f64,
    /// Memory in use, 0 to 100.
    pub memory: f64,
}

impl History {
    /// How far back the lines go, in seconds: ten minutes.
    pub const SPAN: i64 = 600;
    /// Ten minutes of samples, one every 15 seconds.
    pub const CAPACITY: usize = 40;
    /// A wait between samples longer than this, in seconds, breaks the line.
    pub const GAP: i64 = 60;
    /// How far back a line's left edge is, in seconds: what a full history spans, its
    /// `CAPACITY` samples 15 seconds apart, so that a full line fills its width.
    pub const AXIS: i64 = (Self::CAPACITY as i64 - 1) * 15;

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

    /// The samples kept, oldest first.
    pub fn samples(&self) -> &[Sample] {
        &self.samples
    }

    /// Whether there is a line to draw: two samples at least.
    pub fn drawable(&self) -> bool {
        self.samples.len() >= 2
    }
}

/// Adds to `histories` each sample the hubs among `machines` give now of a machine they hear
/// from (`heard`); `false` when none is new.
pub fn record(machines: &[Machine], histories: &mut HashMap<HostId, History>) -> bool {
    let listed: BTreeSet<&HostId> = machines
        .iter()
        .filter(|m| hub::is_hub(m))
        .flat_map(|hub| hub.hosts.iter().map(|h| &h.host_id))
        .collect();
    let mut added = false;
    for host_id in listed {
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

/// A share over the last ten minutes as the `points` of SVG polylines, one for each run of
/// samples without a gap over `History::GAP`, in a box `width` by `height`: 0 to 100% bottom
/// to top, the newest sample at the right edge and `History::AXIS` across.
pub fn polylines(
    samples: &[Sample],
    value: impl Fn(&Sample) -> f64,
    width: f64,
    height: f64,
) -> Vec<String> {
    let Some(newest) = samples.last().map(|s| s.at.as_second()) else {
        return Vec::new();
    };
    let mut lines: Vec<Vec<String>> = Vec::new();
    let mut previous: Option<i64> = None;
    for sample in samples {
        let at = sample.at.as_second();
        let x = (width - (newest - at) as f64 / History::AXIS as f64 * width).max(0.0);
        let y = height - value(sample).clamp(0.0, 100.0) / 100.0 * height;
        let point = format!("{x:.2},{y:.2}");
        match (previous, lines.last_mut()) {
            (Some(before), Some(line)) if at - before <= History::GAP => line.push(point),
            _ => lines.push(vec![point]),
        }
        previous = Some(at);
    }
    lines
        .into_iter()
        .filter(|line| line.len() >= 2)
        .map(|line| line.join(" "))
        .collect()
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
        assert_eq!(reason(&overloaded), Some("High load"));
        assert_eq!(reason(&newer), Some("Low memory"));
        assert_eq!(reason(&stats(json!({}))), None);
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
        assert_eq!(
            memory_percent(&stats(json!({"memory_total_bytes": 0}))),
            0.0
        );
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
        assert_eq!(seen_ago(offline.last_seen, now), "2h ago");
        assert_eq!(
            last_known(&stats, now),
            "Figures from 2 h ago, the last its hub heard from it."
        );
        assert_eq!(heard(&[machine(json!({}))], &HostId::new("devbox")), None);
    }

    #[test]
    fn two_hubs_online_give_the_newer_sample() {
        let host = |sampled: &str, seen: &str| {
            json!({"host_id": "devbox", "host_name": "devbox", "online": true, "last_seen": seen,
                "stats": stats(json!({"sampled_at": sampled}))})
        };
        let older = machine(json!({"host_id": "hub-a", "name": "a",
            "hosts": [host("2026-12-29T10:00:00Z", "2026-12-29T10:05:00Z")]}));
        let newer = machine(json!({"host_id": "hub-b", "name": "b",
            "hosts": [host("2026-12-29T10:00:15Z", "2026-12-29T10:00:15Z")]}));
        for machines in [[older.clone(), newer.clone()], [newer, older]] {
            let heard = heard(&machines, &HostId::new("devbox")).unwrap_or_else(|| panic!("heard"));
            let sampled = heard.stats.map(|s| s.sampled_at);
            assert_eq!(sampled, Some(at("2026-12-29T10:00:15Z")));
        }
    }

    #[test]
    fn the_machines_rows_of_a_fleet_carry_each_ones_workload() {
        let demo: herder_client_core::Demo =
            serde_json::from_str(include_str!("../tests/workload_demo.json"))
                .unwrap_or_else(|err| panic!("the fixture: {err}"));
        let machines: Vec<Machine> = demo.machines.into_iter().map(|m| m.machine).collect();
        let structure = hub::Structure::new(&machines);
        let said: Vec<_> = structure.hubs[0]
            .machines
            .iter()
            .map(|row| {
                (
                    row.name.as_str(),
                    row.offline,
                    row.stats.as_ref().map(|s| percent(s.cpu_percent)),
                    row.warning,
                    row.running,
                )
            })
            .collect();
        assert_eq!(
            said,
            [
                ("devbox", false, Some("34%".to_owned()), None, 1),
                // Its hub sends no stats: no figures, never zeros, but its agents.
                ("mac-mini", false, None, None, 1),
                // Offline: its figures are stale, and its page says them as last known.
                ("macbook-air", true, None, None, 0),
                (
                    "trash-can-01",
                    false,
                    Some("95%".to_owned()),
                    Some("High load"),
                    3
                ),
            ]
        );
        let air = &structure.hubs[0].machines[2];
        let seen = air.last_seen.unwrap_or_else(|| panic!("last seen"));
        assert_eq!(seen_ago(seen, at("2026-12-29T13:40:00Z")), "12m ago");
        let trash = machines
            .iter()
            .find(|m| m.host_id.as_str() == "trash-can-01")
            .unwrap_or_else(|| panic!("trash-can-01"));
        assert_eq!(working(trash).len(), 3);
    }

    fn sample_at(seconds: i64, cpu: f64) -> HostStats {
        let at = at("2026-12-29T10:00:00Z")
            .checked_add(jiff::SignedDuration::from_secs(seconds))
            .unwrap_or_else(|err| panic!("{err}"));
        stats(json!({"sampled_at": at.to_string(), "cpu_percent": cpu}))
    }

    #[test]
    fn a_history_keeps_each_newer_sample_once_in_order() {
        let mut history = History::default();
        assert!(!history.drawable());
        assert!(history.append(&sample_at(0, 10.0)));
        assert!(!history.drawable());
        // The same sample again, and an older one, add nothing.
        assert!(!history.append(&sample_at(0, 10.0)));
        assert!(history.append(&sample_at(15, 20.0)));
        assert!(!history.append(&sample_at(5, 99.0)));
        assert!(history.drawable());
        let cpu: Vec<f64> = history.samples().iter().map(|s| s.cpu).collect();
        assert_eq!(cpu, [10.0, 20.0]);
        let memory = history.samples()[0].memory;
        assert!((memory - 100.0 * 13e9 / (32.0 * GIB as f64)).abs() < 1e-9);
    }

    #[test]
    fn a_history_keeps_ten_minutes_and_forty_samples_at_most() {
        let mut history = History::default();
        // Every ten seconds for twenty minutes: ten minutes is 60 samples, capped at 40.
        for step in 0..120 {
            history.append(&sample_at(step * 10, step as f64));
        }
        assert_eq!(history.samples().len(), History::CAPACITY);
        assert_eq!(
            history.samples().last().map(|s| s.cpu),
            Some(119.0_f64.min(100.0))
        );
        // Every 30 seconds: what is ten minutes old or older goes.
        let mut sparse = History::default();
        for step in 0..30 {
            sparse.append(&sample_at(step * 30, 50.0));
        }
        let span = sparse
            .samples()
            .last()
            .map(|s| s.at.as_second())
            .unwrap_or_default()
            - sparse.samples()[0].at.as_second();
        assert_eq!(sparse.samples().len(), 20);
        assert_eq!(span, 570);
    }

    #[test]
    fn the_app_records_only_what_a_hub_hears_now() {
        let demo: herder_client_core::Demo =
            serde_json::from_str(include_str!("../tests/workload_demo.json"))
                .unwrap_or_else(|err| panic!("the fixture: {err}"));
        let machines: Vec<Machine> = demo.machines.into_iter().map(|m| m.machine).collect();
        let mut histories = HashMap::new();
        assert!(record(&machines, &mut histories));
        let mut kept: Vec<&str> = histories.keys().map(HostId::as_str).collect();
        kept.sort_unstable();
        // Not the offline macbook-air's last known figures, nor mac-mini's, which sends none.
        assert_eq!(kept, ["devbox", "trash-can-01"]);
        assert!(!record(&machines, &mut histories));
    }

    #[test]
    fn a_line_breaks_across_a_gap_with_the_newest_at_the_right() {
        let mut history = History::default();
        for (seconds, cpu) in [(0, 0.0), (15, 50.0), (30, 100.0), (200, 25.0), (215, 75.0)] {
            history.append(&sample_at(seconds, cpu));
        }
        // A box as wide as the axis is long: a pixel a second.
        let lines = polylines(history.samples(), |s| s.cpu, History::AXIS as f64, 20.0);
        assert_eq!(
            lines,
            [
                "370.00,20.00 385.00,10.00 400.00,0.00",
                "570.00,15.00 585.00,5.00"
            ]
        );
        assert!(polylines(&[], |s| s.cpu, 44.0, 20.0).is_empty());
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
