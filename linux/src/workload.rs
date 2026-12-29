//! A machine's workload, as its hub reports it (`docs/specs/machine-workload.md`): the line on
//! its row under Hub › Machines, and the Workload and Agents working sections of its page.
//! A machine without stats, as one whose daemon or hub predates them, shows no figures,
//! never zeros; its agents still count, from its session list.

use adw::prelude::*;
use gtk::glib;
use herder_client_core::Machine;
use herder_protocol::{
    FleetHost, HostId, HostStats, HostWarning, SessionHead, SessionId, SessionStatus, Timestamp,
};

use crate::hub_page::span;

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

/// What the hubs say of `host_id`: a hub that hears from it now first, then the newest
/// sample, so an offline listing's stale stats never stand in for an online one.
pub fn host<'a>(host_id: &HostId, all: &'a [Machine]) -> Option<&'a FleetHost> {
    let listed = all
        .iter()
        .flat_map(|machine| &machine.hosts)
        .filter(|host| &host.host_id == host_id);
    listed.max_by_key(|host| {
        (
            host.online,
            host.stats.as_ref().map(|stats| stats.sampled_at),
            host.last_seen,
        )
    })
}

/// The machine's sessions running a turn now: its agents working.
pub fn running(machine: &Machine) -> Vec<&SessionHead> {
    machine
        .sessions
        .iter()
        .filter(|head| head.status == SessionStatus::Running)
        .collect()
}

/// "3 agents", "1 agent".
pub fn agents(count: usize) -> String {
    format!("{count} {}", if count == 1 { "agent" } else { "agents" })
}

/// The row's workload line: "CPU 34% · 12.1 / 32 GB · 3 agents". Without stats only the
/// agents, and nothing while none works.
pub fn row_line(stats: Option<&HostStats>, working: usize) -> Option<String> {
    match stats {
        Some(stats) => Some(format!(
            "CPU {} · {} · {}",
            percent(stats.cpu_percent),
            memory(stats),
            agents(working)
        )),
        None => (working > 0).then(|| agents(working)),
    }
}

/// What overloads the host, in words: "High load · Disk almost full"; `None` while nothing
/// does.
pub fn warnings(warnings: &[HostWarning]) -> Option<String> {
    let mut words: Vec<&str> = Vec::new();
    for warning in warnings {
        let word = match warning {
            HostWarning::Load => "High load",
            HostWarning::Swap => "Low memory",
            HostWarning::Disk => "Disk almost full",
            HostWarning::Unknown => "Overloaded",
        };
        if !words.contains(&word) {
            words.push(word);
        }
    }
    (!words.is_empty()).then(|| words.join(" · "))
}

/// "34%".
pub fn percent(value: f64) -> String {
    format!("{:.0}%", value.clamp(0.0, 100.0))
}

/// A size in gigabytes, as the Mac says it of memory and disks: "12.1", "32", "120"; a
/// whole number from 100 up.
fn gigabytes(bytes: u64) -> String {
    let value = bytes as f64 / GIB;
    if value >= 100.0 {
        format!("{value:.0}")
    } else {
        let text = format!("{value:.1}");
        text.strip_suffix(".0").unwrap_or(&text).to_owned()
    }
}

/// "12.1 GB", or "1.8 TB" from a terabyte up.
pub fn size(bytes: u64) -> String {
    if bytes as f64 >= 1024.0 * GIB {
        let text = format!("{:.1}", bytes as f64 / GIB / 1024.0);
        format!("{} TB", text.strip_suffix(".0").unwrap_or(&text))
    } else {
        format!("{} GB", gigabytes(bytes))
    }
}

/// Memory used of the total: "12.1 / 32 GB".
pub fn memory(stats: &HostStats) -> String {
    let total = size(stats.memory_total_bytes);
    match total.strip_suffix(" GB") {
        Some(total) => format!("{} / {total} GB", gigabytes(stats.memory_used_bytes)),
        None => format!("{} / {total}", size(stats.memory_used_bytes)),
    }
}

/// The load averages over 1, 5 and 15 minutes: "1.2 · 0.9 · 0.7".
pub fn load(stats: &HostStats) -> String {
    format!(
        "{:.1} · {:.1} · {:.1}",
        stats.load_1m, stats.load_5m, stats.load_15m
    )
}

/// "24 cores".
pub fn cores(count: u32) -> String {
    format!("{count} {}", if count == 1 { "core" } else { "cores" })
}

/// Swap in use, of its total when the host has one: "1.2 GB of 4 GB", "None".
pub fn swap(stats: &HostStats) -> String {
    match (stats.swap_used_bytes, stats.swap_total_bytes) {
        (0, 0) => "None".to_owned(),
        (used, 0) => size(used),
        (used, total) => format!("{} of {}", size(used), size(total)),
    }
}

/// Free space on the worktree volume: "120 GB free of 500 GB".
pub fn disk(stats: &HostStats) -> String {
    format!(
        "{} free of {}",
        size(stats.disk_free_bytes),
        size(stats.disk_total_bytes)
    )
}

/// Time since boot: "45 min", "5 hours", "3 days".
pub fn uptime(seconds: u64) -> String {
    let unit =
        |count: u64, one: &str| format!("{count} {one}{}", if count == 1 { "" } else { "s" });
    match seconds {
        ..3600 => format!("{} min", (seconds / 60).max(1)),
        3600..86_400 => unit(seconds / 3600, "hour"),
        _ => unit(seconds / 86_400, "day"),
    }
}

/// A time past: "just now" under a minute, else "3 min. ago" as the Mac says it.
fn ago(at: Timestamp, now: Timestamp) -> String {
    if now.as_second() - at.as_second() < 60 {
        "just now".to_owned()
    } else {
        crate::hub_page::ago(at, now)
    }
}

/// A share from 0 to 1, for a level bar; 0 of nothing.
fn share(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        (part as f64 / whole as f64).clamp(0.0, 1.0)
    }
}

/// The Workload section's lines, as its rows show them: what overloads the host, how it was
/// last seen when offline, then each figure with its detail and gauge.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    /// "Offline · last seen 2 hr. ago", for a machine its hub does not hear from now.
    pub last_seen: Option<String>,
    /// "Last known figures, from 2 hr. ago", when the figures are an offline host's.
    pub last_known: Option<String>,
    pub warnings: Option<String>,
    pub figures: Vec<Figure>,
}

/// One figure of the section: "CPU", "34%", with its gauge's share.
#[derive(Clone, Debug, PartialEq)]
pub struct Figure {
    pub title: &'static str,
    pub detail: Option<String>,
    pub value: String,
    pub gauge: Option<f64>,
}

impl Section {
    /// What the page shows of `host`, at `now`; `None` when there is nothing to show: no
    /// stats from a machine online.
    pub fn of(host: Option<&FleetHost>, now: Timestamp) -> Option<Self> {
        let host = host?;
        let last_seen =
            (!host.online).then(|| format!("Offline · last seen {}", ago(host.last_seen, now)));
        let stats = host.stats.as_ref();
        if stats.is_none() && last_seen.is_none() {
            return None;
        }
        let last_known = stats
            .filter(|_| !host.online)
            .map(|stats| format!("Last known figures, from {}", ago(stats.sampled_at, now)));
        let figures = stats.map(figures).unwrap_or_default();
        Some(Self {
            last_seen,
            last_known,
            warnings: stats.and_then(|stats| warnings(&stats.warnings)),
            figures,
        })
    }
}

fn figures(stats: &HostStats) -> Vec<Figure> {
    vec![
        Figure {
            title: "CPU",
            detail: None,
            value: percent(stats.cpu_percent),
            gauge: Some((stats.cpu_percent / 100.0).clamp(0.0, 1.0)),
        },
        Figure {
            title: "Load average",
            detail: Some(cores(stats.cpu_cores)),
            value: load(stats),
            gauge: None,
        },
        Figure {
            title: "Memory",
            detail: None,
            value: memory(stats),
            gauge: Some(share(stats.memory_used_bytes, stats.memory_total_bytes)),
        },
        Figure {
            title: "Swap",
            detail: None,
            value: swap(stats),
            gauge: None,
        },
        Figure {
            title: "Disk",
            detail: Some("Where its worktrees are".to_owned()),
            value: disk(stats),
            gauge: None,
        },
        Figure {
            title: "Uptime",
            detail: None,
            value: uptime(stats.uptime_secs),
            gauge: None,
        },
    ]
}

/// The Workload section: the warning line first, then each figure as a plain row.
// screen: machine-workload
pub fn group(section: &Section) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder().title("Workload").build();
    let about: Vec<&str> = [&section.last_seen, &section.last_known]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .collect();
    if !about.is_empty() {
        group.set_description(Some(&about.join("\n")));
    }
    if let Some(warnings) = &section.warnings {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(warnings))
            .build();
        row.add_css_class("workload-warning");
        row.add_prefix(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
        group.add(&row);
    }
    for figure in &section.figures {
        let row = adw::ActionRow::builder().title(figure.title).build();
        if let Some(detail) = &figure.detail {
            row.set_subtitle(&glib::markup_escape_text(detail));
        }
        if let Some(gauge) = figure.gauge {
            row.add_suffix(&level(gauge));
        }
        let value = gtk::Label::new(Some(&figure.value));
        value.add_css_class("dim-label");
        value.add_css_class("numeric");
        row.add_suffix(&value);
        group.add(&row);
    }
    group
}

/// A small native gauge, in the accent alone: no colours by level.
fn level(share: f64) -> gtk::LevelBar {
    let bar = gtk::LevelBar::builder()
        .min_value(0.0)
        .max_value(1.0)
        .value(share)
        .width_request(96)
        .valign(gtk::Align::Center)
        .build();
    // GTK's own offsets ("low", "high", "full") colour the bar by level.
    for offset in ["low", "high", "full"] {
        bar.remove_offset_value(Some(offset));
    }
    bar
}

/// A session running on the machine, as Agents working lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agent {
    pub session_id: SessionId,
    pub title: String,
    /// "api · Claude · 12 min".
    pub about: String,
}

/// The machine's agents working, at `now`; `started` is when a session's turn started, when
/// this device knows.
pub fn agents_of(
    machine: &Machine,
    started: &dyn Fn(&SessionId) -> Option<Timestamp>,
    now: Timestamp,
) -> Vec<Agent> {
    running(machine)
        .into_iter()
        .map(|head| {
            let project = if head.chat {
                Some("Chat".to_owned())
            } else {
                head.project_id.as_ref().map(|id| {
                    machine
                        .projects
                        .iter()
                        .find(|project| &project.project_id == id)
                        .map_or_else(|| id.to_string(), |project| project.name.clone())
                })
            };
            let provider = machine
                .accounts
                .iter()
                .find(|account| account.account_id == head.account_id)
                .map(|account| crate::draft::provider_name(&account.provider));
            let running =
                started(&head.session_id).map(|at| span((now.as_second() - at.as_second()).max(0)));
            Agent {
                session_id: head.session_id.clone(),
                title: title(head),
                about: [project, provider, running]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" · "),
            }
        })
        .collect()
}

/// A session's title as the lists give it before its subscription says more.
fn title(head: &SessionHead) -> String {
    head.title
        .clone()
        .or_else(|| head.task.clone())
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| {
            let id = head.session_id.as_str();
            format!("Session {}", &id[id.len().saturating_sub(6)..])
        })
}

/// Agents working: each running session, opening it.
// screen: machine-agents
pub fn agents_group(
    agents: &[Agent],
    open: &std::rc::Rc<dyn Fn(&SessionId)>,
) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title("Agents working")
        .build();
    if agents.is_empty() {
        group.set_description(Some("No agent is working on this machine now."));
    }
    for agent in agents {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&agent.title))
            .subtitle(glib::markup_escape_text(&agent.about))
            .activatable(true)
            .build();
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        let (open, session) = (std::rc::Rc::clone(open), agent.session_id.clone());
        row.connect_activated(move |_| open(&session));
        group.add(&row);
    }
    group
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const GB: u64 = 1024 * 1024 * 1024;

    /// A sample: `cpu` percent, memory `used` of `total` GB, and the warnings.
    pub fn stats(cpu: f64, used: f64, total: u64, warnings: Vec<HostWarning>) -> HostStats {
        HostStats {
            sampled_at: Timestamp::UNIX_EPOCH,
            cpu_cores: 8,
            cpu_percent: cpu,
            load_1m: 1.2,
            load_5m: 0.94,
            load_15m: 0.7,
            memory_total_bytes: total * GB,
            memory_used_bytes: (used * GB as f64) as u64,
            swap_total_bytes: 0,
            swap_used_bytes: 0,
            disk_total_bytes: 500 * GB,
            disk_free_bytes: 120 * GB,
            uptime_secs: 3 * 86_400 + 3600,
            warnings,
        }
    }

    #[test]
    fn a_rows_line_has_cpu_memory_and_agents_and_without_stats_only_agents() {
        let normal = stats(34.4, 12.1, 32, Vec::new());
        assert_eq!(
            row_line(Some(&normal), 3).as_deref(),
            Some("CPU 34% · 12.1 / 32 GB · 3 agents")
        );
        assert_eq!(
            row_line(Some(&normal), 1).as_deref(),
            Some("CPU 34% · 12.1 / 32 GB · 1 agent")
        );
        assert_eq!(
            row_line(Some(&normal), 0).as_deref(),
            Some("CPU 34% · 12.1 / 32 GB · 0 agents")
        );
        // No figures without stats, never zeros; the agents still count.
        assert_eq!(row_line(None, 2).as_deref(), Some("2 agents"));
        assert_eq!(row_line(None, 0), None);
    }

    #[test]
    fn warnings_say_what_overloads_the_host_once_each() {
        assert_eq!(warnings(&[]), None);
        assert_eq!(warnings(&[HostWarning::Load]).as_deref(), Some("High load"));
        assert_eq!(
            warnings(&[
                HostWarning::Load,
                HostWarning::Swap,
                HostWarning::Disk,
                HostWarning::Unknown,
                HostWarning::Unknown,
            ])
            .as_deref(),
            Some("High load · Low memory · Disk almost full · Overloaded")
        );
    }

    #[test]
    fn figures_read_as_the_mac_says_them() {
        let mut s = stats(97.6, 58.3, 64, Vec::new());
        s.cpu_cores = 24;
        s.load_1m = 50.04;
        s.load_5m = 48.0;
        s.load_15m = 41.37;
        s.swap_total_bytes = 16 * GB;
        s.swap_used_bytes = 12 * GB;
        s.disk_total_bytes = 2 * 1024 * GB;
        s.disk_free_bytes = 9 * GB;
        assert_eq!(percent(s.cpu_percent), "98%");
        assert_eq!(load(&s), "50.0 · 48.0 · 41.4");
        assert_eq!(cores(24), "24 cores");
        assert_eq!(cores(1), "1 core");
        assert_eq!(memory(&s), "58.3 / 64 GB");
        assert_eq!(swap(&s), "12 GB of 16 GB");
        assert_eq!(disk(&s), "9 GB free of 2 TB");
        assert_eq!(
            disk(&stats(0.0, 1.0, 8, Vec::new())),
            "120 GB free of 500 GB"
        );
        s.swap_total_bytes = 0;
        assert_eq!(swap(&s), "12 GB");
        s.swap_used_bytes = 0;
        assert_eq!(swap(&s), "None");
        assert_eq!(uptime(30), "1 min");
        assert_eq!(uptime(45 * 60), "45 min");
        assert_eq!(uptime(3600), "1 hour");
        assert_eq!(uptime(5 * 3600 + 59), "5 hours");
        assert_eq!(uptime(86_400), "1 day");
        assert_eq!(uptime(3 * 86_400 + 3600), "3 days");
    }

    fn fleet_host(online: bool, stats: Option<HostStats>) -> FleetHost {
        FleetHost {
            host_id: HostId::new("box"),
            host_name: "box".into(),
            online,
            last_seen: Timestamp::from_second(1_000_000).expect("a time"),
            usage: None,
            relay: false,
            fingerprint: None,
            addresses: Vec::new(),
            stats,
        }
    }

    #[test]
    fn the_section_shows_figures_online_and_the_last_known_ones_offline() {
        let now = Timestamp::from_second(1_000_000 + 2 * 3600).expect("a time");
        let mut sample = stats(34.0, 12.1, 32, vec![HostWarning::Disk]);
        sample.sampled_at = Timestamp::from_second(1_000_000 - 60).expect("a time");
        // Online with stats: its figures, its warning, nothing about when.
        let online =
            Section::of(Some(&fleet_host(true, Some(sample.clone()))), now).expect("a section");
        assert_eq!(online.last_seen, None);
        assert_eq!(online.last_known, None);
        assert_eq!(online.warnings.as_deref(), Some("Disk almost full"));
        let titles: Vec<&str> = online.figures.iter().map(|f| f.title).collect();
        assert_eq!(
            titles,
            ["CPU", "Load average", "Memory", "Swap", "Disk", "Uptime"]
        );
        assert_eq!(online.figures[0].gauge, Some(0.34));
        assert_eq!(online.figures[1].detail.as_deref(), Some("8 cores"));
        // Online without stats, or unknown to any hub: no section, never zeros.
        assert_eq!(Section::of(Some(&fleet_host(true, None)), now), None);
        assert_eq!(Section::of(None, now), None);
        // Offline: when it was last seen, and its figures labelled as the last known.
        let offline = Section::of(Some(&fleet_host(false, Some(sample))), now).expect("a section");
        assert_eq!(
            offline.last_seen.as_deref(),
            Some("Offline · last seen 2 hr. ago")
        );
        assert_eq!(
            offline.last_known.as_deref(),
            Some("Last known figures, from 2 hr. ago")
        );
        assert_eq!(offline.figures.len(), 6);
        // Offline with none kept: only when it was last seen.
        let bare = Section::of(Some(&fleet_host(false, None)), now).expect("a section");
        assert_eq!(bare.last_known, None);
        assert!(bare.figures.is_empty());
    }

    #[test]
    fn the_newest_sample_of_any_hub_is_the_machines() {
        use crate::lists::tests::machine;
        let mut old = fleet_host(false, Some(stats(10.0, 1.0, 8, Vec::new())));
        old.stats.as_mut().expect("stats").sampled_at = Timestamp::UNIX_EPOCH;
        let mut new = fleet_host(true, Some(stats(50.0, 1.0, 8, Vec::new())));
        new.stats.as_mut().expect("stats").sampled_at =
            Timestamp::from_second(1_000_000).expect("a time");
        let mut one = machine("hub-1", "hub-1", Vec::new());
        one.hosts = vec![old];
        let mut two = machine("hub-2", "hub-2", Vec::new());
        two.hosts = vec![new];
        let all = [one, two];
        let found = host(&HostId::new("box"), &all).expect("listed");
        assert!(found.online);
        assert_eq!(host(&HostId::new("other"), &all), None);
    }

    #[test]
    fn a_hub_that_hears_from_the_machine_wins_over_stale_stats() {
        use crate::lists::tests::machine;
        let stale = fleet_host(false, Some(stats(90.0, 1.0, 8, vec![HostWarning::Load])));
        let mut one = machine("hub-1", "hub-1", Vec::new());
        one.hosts = vec![stale];
        let mut two = machine("hub-2", "hub-2", Vec::new());
        two.hosts = vec![fleet_host(true, None)];
        let all = [one, two];
        let found = host(&HostId::new("box"), &all).expect("listed");
        assert!(found.online);
        assert_eq!(found.stats, None);
    }

    #[test]
    fn under_a_minute_ago_is_just_now() {
        let now = Timestamp::from_second(1_000_000).expect("a time");
        let mut sample = stats(34.0, 12.1, 32, Vec::new());
        sample.sampled_at = Timestamp::from_second(1_000_000 - 20).expect("a time");
        let mut offline = fleet_host(false, Some(sample));
        offline.last_seen = Timestamp::from_second(1_000_000 - 5).expect("a time");
        let section = Section::of(Some(&offline), now).expect("a section");
        assert_eq!(
            section.last_seen.as_deref(),
            Some("Offline · last seen just now")
        );
        assert_eq!(
            section.last_known.as_deref(),
            Some("Last known figures, from just now")
        );
    }

    #[test]
    fn an_agent_says_its_project_provider_and_how_long_it_runs() {
        use crate::lists::tests::{head, machine, project};
        let mut working = head("s-api", Some("p-api"));
        working.status = SessionStatus::Running;
        let mut chat = head("s-chat", None);
        chat.status = SessionStatus::Running;
        chat.chat = true;
        chat.title = None;
        let idle = head("s-idle", Some("p-api"));
        let mut box_ = machine("box", "box", vec![working, chat, idle]);
        box_.projects = vec![project("p-api", "api")];
        box_.accounts = vec![
            serde_json::from_value(serde_json::json!({
                "account_id": "claude-main",
                "provider": "claude",
                "label": "Work",
                "usage": [],
            }))
            .expect("an account"),
        ];
        let now = Timestamp::from_second(1_000_000).expect("a time");
        let started = |session: &SessionId| {
            (session.as_str() == "s-api")
                .then(|| Timestamp::from_second(1_000_000 - 12 * 60).expect("a time"))
        };
        let agents = agents_of(&box_, &started, now);
        assert_eq!(
            agents,
            [
                Agent {
                    session_id: SessionId::new("s-api"),
                    title: "Title of s-api".into(),
                    about: "api · Claude · 12 min".into(),
                },
                Agent {
                    session_id: SessionId::new("s-chat"),
                    title: "Session s-chat".into(),
                    about: "Chat · Claude".into(),
                },
            ]
        );
    }
}
