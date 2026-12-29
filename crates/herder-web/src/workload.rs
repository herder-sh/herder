//! A machine's workload as the web app words it (docs/specs/machine-workload.md): the line a
//! Machines row adds, the Workload section of its page and the agents working on it. The
//! figures come from the hub that lists the machine (`FleetHost::stats`); a machine without
//! them shows none, never zeros. Unit tests cover the words; the views are `hub_view` and
//! `machine_view`.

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

/// A Machines row's workload line: "CPU 34% · 12.1 / 32 GB · 3 agents". Without stats only
/// the agents, and nothing when none run either.
pub fn row_line(stats: Option<&HostStats>, running: usize) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(stats) = stats {
        parts.push(format!("CPU {}", percent(stats.cpu_percent)));
        parts.push(memory(stats));
    }
    if running > 0 {
        parts.push(agents(running));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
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

/// Memory used as a share of its total, from 0 to 1, for its meter.
pub fn memory_share(stats: &HostStats) -> f64 {
    share(stats.memory_used_bytes, stats.memory_total_bytes)
}

fn share(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        (part as f64 / whole as f64).clamp(0.0, 1.0)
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

/// The figures of `stats` taken while the host was online, as of `now`: "Last known, 2 h ago".
pub fn last_known(stats: &HostStats, now: Timestamp) -> String {
    format!(
        "Last known figures, from {}",
        hub::ago(stats.sampled_at, now)
    )
}

/// "Last seen 2 h ago", "Last seen now".
pub fn last_seen(at: Timestamp, now: Timestamp) -> String {
    format!("Last seen {}", hub::ago(at, now))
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
    fn a_row_says_cpu_memory_and_agents() {
        let stats = stats(json!({}));
        assert_eq!(
            row_line(Some(&stats), 3).as_deref(),
            Some("CPU 34% · 12.1 / 32 GB · 3 agents")
        );
        assert_eq!(
            row_line(Some(&stats), 1).as_deref(),
            Some("CPU 34% · 12.1 / 32 GB · 1 agent")
        );
        assert_eq!(
            row_line(Some(&stats), 0).as_deref(),
            Some("CPU 34% · 12.1 / 32 GB")
        );
    }

    #[test]
    fn without_stats_a_row_has_no_figures_but_its_agents() {
        assert_eq!(row_line(None, 2).as_deref(), Some("2 agents"));
        assert_eq!(row_line(None, 0), None);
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
        assert!((memory_share(&normal) - 13e9 / (32.0 * GIB as f64)).abs() < 1e-9);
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
        assert_eq!(last_seen(offline.last_seen, now), "Last seen 2 h ago");
        assert_eq!(last_known(&stats, now), "Last known figures, from 2 h ago");
        assert_eq!(heard(&[machine(json!({}))], &HostId::new("devbox")), None);
    }

    #[test]
    fn the_machines_rows_of_a_fleet_say_each_ones_workload() {
        let demo: herder_client_core::Demo =
            serde_json::from_str(include_str!("../tests/workload_demo.json"))
                .unwrap_or_else(|err| panic!("the fixture: {err}"));
        let machines: Vec<Machine> = demo.machines.into_iter().map(|m| m.machine).collect();
        let structure = hub::Structure::new(&machines);
        let said: Vec<(&str, Option<&str>, Option<&str>)> = structure.hubs[0]
            .machines
            .iter()
            .map(|row| {
                (
                    row.name.as_str(),
                    row.workload.as_deref(),
                    row.warning.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            said,
            [
                (
                    "devbox",
                    Some("CPU 100% · 61.2 / 64 GB · 3 agents"),
                    Some("High load · Low memory · Disk almost full")
                ),
                // Offline: its figures are stale, and its page says them as last known.
                ("laptop", None, None),
                // Its hub sends no stats: no figures, never zeros.
                ("mini", None, None),
                ("studio", Some("CPU 34% · 11.4 / 32 GB"), None),
            ]
        );
        let devbox = machines
            .iter()
            .find(|m| m.host_id.as_str() == "devbox")
            .unwrap_or_else(|| panic!("devbox"));
        assert_eq!(working(devbox).len(), 3);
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
