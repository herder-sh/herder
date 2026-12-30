//! A machine's workload, as its hub reports it (`docs/specs/machine-workload.md`): the figures
//! on its row under Hub › Machines, and the Workload and Agents working sections of its page.
//! The hub sends only the latest sample, so this device keeps ten minutes of them per machine
//! ([`History`]) to draw CPU and memory as lines.
//! A machine without stats, as one whose daemon or hub predates them, shows no figures,
//! never zeros; its agents still count, from its session list.

use std::collections::HashMap;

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

/// Why the host is overloaded as its row says it: its first reason, as the host orders them;
/// the page says every one. `None` with none.
pub fn reason(warnings: &[HostWarning]) -> Option<String> {
    warnings
        .first()
        .and_then(|warning| self::warnings(std::slice::from_ref(warning)))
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

/// Memory's share and its used of the total: "38% · 12.1 / 32 GB".
fn memory_now(stats: &HostStats) -> String {
    format!("{} · {}", percent(memory_percent(stats)), memory(stats))
}

/// Memory used of the total: "12.1 / 32 GB".
pub fn memory(stats: &HostStats) -> String {
    let total = size(stats.memory_total_bytes);
    match total.strip_suffix(" GB") {
        Some(total) => format!("{} / {total} GB", gigabytes(stats.memory_used_bytes)),
        None => format!("{} / {total}", size(stats.memory_used_bytes)),
    }
}

/// The load averages over 1, 5 and 15 minutes: "1.2 · 0.9 · 0.7"; whole from 10 up, as the
/// Mac says them ("50 · 49 · 41").
pub fn load(stats: &HostStats) -> String {
    [stats.load_1m, stats.load_5m, stats.load_15m]
        .map(|value| {
            if value >= 10.0 {
                format!("{value:.0}")
            } else {
                format!("{value:.1}")
            }
        })
        .join(" · ")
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

/// The share of memory in use, 0 to 100; 0 of none.
pub fn memory_percent(stats: &HostStats) -> f64 {
    if stats.memory_total_bytes == 0 {
        0.0
    } else {
        (100.0 * stats.memory_used_bytes as f64 / stats.memory_total_bytes as f64).clamp(0.0, 100.0)
    }
}

/// How far back a machine's lines go: ten minutes.
pub const SPAN: i64 = 600;
/// Ten minutes of samples, one every 15 seconds.
pub const CAPACITY: usize = 40;
/// A wait between samples longer than this, three missed, breaks the line.
pub const GAP: i64 = 60;
/// The time a line spans across its width: a full history's, oldest to newest, so ten
/// minutes of samples reach both edges.
const ACROSS: i64 = (CAPACITY as i64 - 1) * 15;

/// A point of a line: when, in seconds, and the share then, 0 to 100.
pub type Point = (i64, f64);

/// One sample a machine's hub passed on: when it was taken, and its CPU and memory shares.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sample {
    at: i64,
    cpu: f64,
    memory: f64,
}

/// A machine's CPU and memory over the last ten minutes, kept on this device as its hub's
/// samples arrive: the hub sends only the latest, every 15 seconds. Samples are kept oldest
/// first, each once, and only while within [`SPAN`] of the newest, at most [`CAPACITY`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    samples: Vec<Sample>,
}

impl History {
    /// Adds `stats` when it was sampled after the newest kept, and drops what falls out of the
    /// last ten minutes; `false` when it adds nothing.
    pub fn append(&mut self, stats: &HostStats) -> bool {
        let at = stats.sampled_at.as_second();
        if self.samples.last().is_some_and(|last| at <= last.at) {
            return false;
        }
        self.samples.push(Sample {
            at,
            cpu: stats.cpu_percent.clamp(0.0, 100.0),
            memory: memory_percent(stats),
        });
        self.samples.retain(|sample| at - sample.at < SPAN);
        let over = self.samples.len().saturating_sub(CAPACITY);
        self.samples.drain(..over);
        true
    }

    /// CPU over the kept samples, oldest first.
    pub fn cpu(&self) -> Vec<Point> {
        self.samples.iter().map(|s| (s.at, s.cpu)).collect()
    }

    /// Memory over the kept samples, oldest first.
    pub fn memory(&self) -> Vec<Point> {
        self.samples.iter().map(|s| (s.at, s.memory)).collect()
    }
}

/// Each machine's history, by host, shared by Hub's rows and the machine's page.
pub type Histories = std::rc::Rc<std::cell::RefCell<HashMap<HostId, History>>>;

/// Adds to `histories` the sample each machine the hubs among `machines` hear from now last
/// sent ([`host`]); an offline listing's stale sample is never kept.
pub fn record(histories: &mut HashMap<HostId, History>, machines: &[Machine]) {
    let mut seen: Vec<&HostId> = Vec::new();
    for listed in machines.iter().flat_map(|machine| &machine.hosts) {
        if seen.contains(&&listed.host_id) {
            continue;
        }
        seen.push(&listed.host_id);
        let Some(stats) = host(&listed.host_id, machines)
            .filter(|host| host.online)
            .and_then(|host| host.stats.as_ref())
        else {
            continue;
        };
        histories
            .entry(listed.host_id.clone())
            .or_default()
            .append(stats);
    }
}

/// What a machine's row shows of its sample: its CPU and memory shares now, and whether the
/// host warns of each (CPU with `load`, memory with `swap`).
#[derive(Clone, Debug, PartialEq)]
pub struct Figures {
    /// When the sample was taken: a new one redraws the row's lines.
    pub sampled_at: Timestamp,
    pub cpu: f64,
    pub cpu_warns: bool,
    /// `None` when the host says no memory total.
    pub memory: Option<f64>,
    pub memory_warns: bool,
}

impl Figures {
    pub fn of(stats: &HostStats) -> Self {
        Self {
            sampled_at: stats.sampled_at,
            cpu: stats.cpu_percent.clamp(0.0, 100.0),
            cpu_warns: stats.warnings.contains(&HostWarning::Load),
            memory: (stats.memory_total_bytes > 0).then(|| memory_percent(stats)),
            memory_warns: stats.warnings.contains(&HostWarning::Swap),
        }
    }
}

/// How long ago a machine was last seen, as its row says it: "12m ago", "3h ago", "just now".
pub fn seen_ago(at: Timestamp, now: Timestamp) -> String {
    match crate::lists::age(at, now).as_str() {
        "now" => "just now".to_owned(),
        age => format!("{age} ago"),
    }
}

/// A sparkline's width on a row, and its height: wide enough for "Mem 100%" under it, so
/// every row's columns keep one width and line up.
const ROW_LINE: (i32, i32) = (52, 20);
/// The agents column's width on a row: wide enough for "agents".
const AGENTS_WIDTH: i32 = 40;

/// A machine's figures at its row's trailing edge: CPU and memory as small lines over the
/// last ten minutes, each with "CPU 34%" under it, then the agents working as a number with
/// "agents" under it. Each column has a fixed width, so the rows' figures line up; without
/// stats only the agents, and none working leaves their column empty. `None` with nothing to
/// show.
pub fn row_figures(
    figures: Option<&Figures>,
    history: Option<&History>,
    agents: usize,
) -> Option<gtk::Box> {
    if figures.is_none() && agents == 0 {
        return None;
    }
    let row = gtk::Box::builder()
        .spacing(16)
        .valign(gtk::Align::Center)
        .build();
    row.add_css_class("workload-figures");
    if let Some(figures) = figures {
        let history = history.cloned().unwrap_or_default();
        row.append(&metric(
            "CPU",
            figures.cpu,
            history.cpu(),
            figures.cpu_warns,
        ));
        if let Some(memory) = figures.memory {
            row.append(&metric(
                "Mem",
                memory,
                history.memory(),
                figures.memory_warns,
            ));
        }
    }
    if figures.is_none() {
        row.append(&place_holder());
    }
    // On the figures' baseline: "agents" level with "CPU 34%".
    let count = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .width_request(AGENTS_WIDTH)
        .valign(gtk::Align::End)
        .build();
    if agents > 0 {
        let number = gtk::Label::builder()
            .label(agents.to_string())
            .xalign(1.0)
            .build();
        number.add_css_class("numeric");
        number.add_css_class("workload-count");
        let word = gtk::Label::builder()
            .label(if agents == 1 { "agent" } else { "agents" })
            .xalign(1.0)
            .build();
        word.add_css_class("workload-figure");
        count.append(&number);
        count.append(&word);
        count.set_tooltip_text(Some(&format!("{} working", self::agents(agents))));
    }
    row.append(&count);
    Some(row)
}

/// Where a figure's line and share would be, unseen and with no width, so a count without
/// figures sits as low as in rows with them.
fn place_holder() -> gtk::Box {
    let (_, height) = ROW_LINE;
    let column = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(3)
        .opacity(0.0)
        .build();
    column.append(&gtk::Box::builder().height_request(height).build());
    let label = gtk::Label::builder()
        .label("Mem 99%")
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .width_chars(0)
        .build();
    label.add_css_class("workload-figure");
    column.append(&label);
    column
}

/// A share's small line over the last ten minutes with "CPU 34%" under it, both in the warning
/// colour while the host warns of it; only the figure until two samples have come in.
fn metric(name: &str, value: f64, points: Vec<Point>, warns: bool) -> gtk::Box {
    let (width, height) = ROW_LINE;
    let column = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(3)
        .width_request(width)
        .valign(gtk::Align::Center)
        .build();
    let line = if points.len() >= 2 {
        sparkline(points, warns).upcast::<gtk::Widget>()
    } else {
        gtk::Box::new(gtk::Orientation::Horizontal, 0).upcast()
    };
    line.set_size_request(width, height);
    column.append(&line);
    let label = gtk::Label::builder()
        .label(format!("{name} {}", percent(value)))
        .xalign(0.0)
        .build();
    label.add_css_class("workload-figure");
    label.add_css_class("numeric");
    if warns {
        label.add_css_class("workload-warning");
    }
    column.append(&label);
    column
}

/// A share over the last minutes as a bare line, as Activity Monitor draws CPU history: a
/// 1.25 px stroke with round caps and joins, no fill, axes, dots or frame, on a fixed 0–100
/// scale, in the dim text colour, or the warning colour while the share is a warning. The
/// newest point is at the trailing edge, a full history's time across; a gap longer than
/// [`GAP`] breaks the line. Size it with `set_size_request` or by expanding.
pub fn sparkline(points: Vec<Point>, warns: bool) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.add_css_class("sparkline");
    if warns {
        area.add_css_class("workload-warning");
    }
    area.set_draw_func(move |area, cr, width, height| {
        let color = area.color();
        cr.set_source_rgba(
            f64::from(color.red()),
            f64::from(color.green()),
            f64::from(color.blue()),
            f64::from(color.alpha()),
        );
        cr.set_line_width(1.25);
        cr.set_line_cap(gtk::cairo::LineCap::Round);
        cr.set_line_join(gtk::cairo::LineJoin::Round);
        for (moved, x, y) in path(&points, f64::from(width), f64::from(height)) {
            if moved {
                cr.move_to(x, y);
            } else {
                cr.line_to(x, y);
            }
        }
        // A failed stroke only leaves the line undrawn.
        let _ = cr.stroke();
    });
    area
}

/// Where a sparkline of `points` goes in `width` × `height`: each point, and whether the line
/// starts anew there (the first, or after a gap longer than [`GAP`]). Inset by half the
/// stroke, so a line at 0 or 100% is drawn whole.
fn path(points: &[Point], width: f64, height: f64) -> Vec<(bool, f64, f64)> {
    let Some(&(newest, _)) = points.last() else {
        return Vec::new();
    };
    let inset = 0.625;
    let (w, h) = (
        (width - 2.0 * inset).max(0.0),
        (height - 2.0 * inset).max(0.0),
    );
    let mut previous: Option<i64> = None;
    points
        .iter()
        .map(|&(at, value)| {
            let x = (inset + w - (newest - at) as f64 / ACROSS as f64 * w).max(inset);
            let y = inset + h - value.clamp(0.0, 100.0) / 100.0 * h;
            let moved = previous.is_none_or(|previous| at - previous > GAP);
            previous = Some(at);
            (moved, x, y)
        })
        .collect()
}

/// The Workload section, as its page shows it: what overloads the host, then online its CPU
/// and memory over the last ten minutes and the other figures as plain rows; offline when it
/// was last seen and its last known figures, all plain rows.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    /// "Workload", or "Last known workload" for a machine its hub does not hear from now.
    pub title: &'static str,
    pub warnings: Option<String>,
    /// CPU and memory over the last ten minutes, while the hub hears from the machine.
    pub trends: Vec<Trend>,
    /// The plain rows: "Last seen" for an offline machine, then each figure.
    pub figures: Vec<Figure>,
}

/// A share over the last ten minutes: "CPU", "96%", its line's points and whether the host
/// warns of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Trend {
    pub title: &'static str,
    pub value: String,
    pub warns: bool,
    pub points: Vec<Point>,
}

/// One plain row of the section: "Load average", "24 cores", "50 · 49 · 41", its value in the
/// warning colour while the host warns of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Figure {
    pub title: &'static str,
    pub detail: Option<String>,
    pub value: String,
    pub warns: bool,
}

impl Figure {
    fn new(title: &'static str, value: String) -> Self {
        Self {
            title,
            detail: None,
            value,
            warns: false,
        }
    }
}

impl Section {
    /// What the page shows of `host`, with what this device kept of its history, at `now`;
    /// `None` when there is nothing to show: no stats from a machine online.
    pub fn of(host: Option<&FleetHost>, history: Option<&History>, now: Timestamp) -> Option<Self> {
        let host = host?;
        let stats = host.stats.as_ref();
        if stats.is_none() && host.online {
            return None;
        }
        let mut figures = Vec::new();
        let mut trends = Vec::new();
        if !host.online {
            figures.push(Figure::new("Last seen", ago(host.last_seen, now)));
        }
        if let Some(stats) = stats {
            let warns = |warning| stats.warnings.contains(&warning);
            let has_memory = stats.memory_total_bytes > 0;
            if host.online {
                let history = history.cloned().unwrap_or_default();
                trends.push(Trend {
                    title: "CPU",
                    value: percent(stats.cpu_percent),
                    warns: warns(HostWarning::Load),
                    points: history.cpu(),
                });
                if has_memory {
                    trends.push(Trend {
                        title: "Memory",
                        value: memory_now(stats),
                        warns: warns(HostWarning::Swap),
                        points: history.memory(),
                    });
                }
            } else {
                figures.push(Figure::new("CPU", percent(stats.cpu_percent)));
                if has_memory {
                    figures.push(Figure::new("Memory", memory_now(stats)));
                }
            }
            figures.push(Figure {
                detail: Some(cores(stats.cpu_cores)),
                warns: warns(HostWarning::Load),
                ..Figure::new("Load average", load(stats))
            });
            figures.push(Figure::new("Swap", swap(stats)));
            figures.push(Figure {
                detail: Some("Where its worktrees are".to_owned()),
                warns: warns(HostWarning::Disk),
                ..Figure::new("Disk", disk(stats))
            });
            figures.push(Figure::new("Uptime", uptime(stats.uptime_secs)));
        }
        Some(Self {
            title: if host.online {
                "Workload"
            } else {
                "Last known workload"
            },
            warnings: stats.and_then(|stats| warnings(&stats.warnings)),
            trends,
            figures,
        })
    }
}

/// The Workload section: the warnings as one line of the warning colour, then under "Last 10
/// minutes" CPU and memory as full-width lines, then each figure as a plain row.
// screen: machine-workload
pub fn group(section: &Section) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(section.title)
        .build();
    if let Some(warnings) = &section.warnings {
        let line = gtk::Label::builder()
            .label(warnings)
            .xalign(0.0)
            .wrap(true)
            .margin_bottom(12)
            .build();
        line.add_css_class("workload-warning");
        group.add(&line);
    }
    if !section.trends.is_empty() {
        let heading = gtk::Label::builder()
            .label("Last 10 minutes")
            .xalign(0.0)
            .margin_bottom(6)
            .build();
        heading.add_css_class("caption");
        heading.add_css_class("dim-label");
        group.add(&heading);
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .margin_bottom(18)
            .build();
        list.add_css_class("boxed-list");
        for trend in &section.trends {
            list.append(&trend_row(trend));
        }
        group.add(&list);
    }
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .build();
    list.add_css_class("boxed-list");
    for figure in &section.figures {
        let row = adw::ActionRow::builder().title(figure.title).build();
        if let Some(detail) = &figure.detail {
            row.set_subtitle(&glib::markup_escape_text(detail));
        }
        let value = gtk::Label::new(Some(&figure.value));
        value.add_css_class("numeric");
        value.add_css_class(if figure.warns {
            "workload-warning"
        } else {
            "dim-label"
        });
        row.add_suffix(&value);
        list.append(&row);
    }
    if !section.figures.is_empty() {
        group.add(&list);
    }
    group
}

/// A share over the last ten minutes: its name and the value now, over a full-width line;
/// only the value until two samples have come in.
fn trend_row(trend: &Trend) -> gtk::ListBoxRow {
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .margin_top(10)
        .margin_bottom(10)
        .margin_start(12)
        .margin_end(12)
        .build();
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let title = gtk::Label::builder()
        .label(trend.title)
        .xalign(0.0)
        .hexpand(true)
        .build();
    let value = gtk::Label::new(Some(&trend.value));
    value.add_css_class("numeric");
    if trend.warns {
        value.add_css_class("workload-warning");
    } else {
        value.add_css_class("dim-label");
    }
    top.append(&title);
    top.append(&value);
    content.append(&top);
    if trend.points.len() >= 2 {
        let line = sparkline(trend.points.clone(), trend.warns);
        line.set_hexpand(true);
        line.set_content_height(32);
        content.append(&line);
    }
    gtk::ListBoxRow::builder()
        .child(&content)
        .activatable(false)
        .selectable(false)
        .build()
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

    /// A sample of `cpu` percent and memory `used` of 32 GB, taken at `at` seconds.
    fn sample(at: i64, cpu: f64, used: f64) -> HostStats {
        HostStats {
            sampled_at: Timestamp::from_second(at).expect("a time"),
            ..stats(cpu, used, 32, Vec::new())
        }
    }

    #[test]
    fn the_history_keeps_each_newer_sample_once_in_order() {
        let mut history = History::default();
        assert!(history.append(&sample(1_000, 10.0, 8.0)));
        assert!(history.append(&sample(1_015, 20.0, 16.0)));
        // The same sample again, or an older one a slower hub passes on: nothing added.
        assert!(!history.append(&sample(1_015, 99.0, 1.0)));
        assert!(!history.append(&sample(1_005, 99.0, 1.0)));
        assert_eq!(history.cpu(), [(1_000, 10.0), (1_015, 20.0)]);
        assert_eq!(history.memory(), [(1_000, 25.0), (1_015, 50.0)]);
    }

    #[test]
    fn the_history_keeps_ten_minutes_and_forty_samples_at_most() {
        let mut history = History::default();
        // Every 10 seconds for 15 minutes: the cap of 40 bites before the ten minutes.
        for n in 0..90 {
            history.append(&sample(10 * n, n as f64, 1.0));
        }
        let cpu = history.cpu();
        assert_eq!(cpu.len(), CAPACITY);
        assert_eq!(cpu.first(), Some(&(500, 50.0)));
        assert_eq!(cpu.last(), Some(&(890, 89.0)));
        // A sample after a long gap drops all that is ten minutes older than it.
        history.append(&sample(1_460, 5.0, 1.0));
        assert_eq!(
            history.cpu(),
            [(870, 87.0), (880, 88.0), (890, 89.0), (1_460, 5.0)]
        );
        history.append(&sample(1_500, 6.0, 1.0));
        assert_eq!(history.cpu(), [(1_460, 5.0), (1_500, 6.0)]);
    }

    #[test]
    fn a_sparkline_breaks_over_a_gap_longer_than_a_minute() {
        // 100 px across a full history's 585 seconds, the newest at the trailing edge.
        let points = [(0, 0.0), (292, 100.0), (352, 50.0), (585, 50.0)];
        let drawn = path(&points, 101.25, 101.25);
        let starts: Vec<bool> = drawn.iter().map(|(moved, _, _)| *moved).collect();
        assert_eq!(starts, [true, true, false, true]);
        let (_, x, y) = drawn[0];
        assert!((x - 0.625).abs() < 1e-9 && (y - 100.625).abs() < 1e-9);
        let (_, x, y) = drawn[1];
        assert!((x - (0.625 + 292.0 / 585.0 * 100.0)).abs() < 1e-9 && (y - 0.625).abs() < 1e-9);
        let (_, x, _) = drawn[3];
        assert!((x - 100.625).abs() < 1e-9);
    }

    #[test]
    fn only_what_its_hubs_hear_from_now_is_recorded() {
        use crate::lists::tests::machine;
        let mut online = fleet_host(true, Some(sample(1_000, 40.0, 8.0)));
        online.host_id = HostId::new("on");
        let mut offline = fleet_host(false, Some(sample(1_000, 90.0, 8.0)));
        offline.host_id = HostId::new("off");
        let mut hub = machine("hub", "hub", Vec::new());
        hub.hosts = vec![online, offline];
        let mut histories = HashMap::new();
        record(&mut histories, std::slice::from_ref(&hub));
        record(&mut histories, std::slice::from_ref(&hub));
        assert_eq!(histories[&HostId::new("on")].cpu(), [(1_000, 40.0)]);
        assert!(!histories.contains_key(&HostId::new("off")));
    }

    #[test]
    fn a_rows_figures_say_which_share_the_host_warns_of() {
        let figures = Figures::of(&stats(96.4, 24.0, 32, vec![HostWarning::Load]));
        assert_eq!(figures.cpu, 96.4);
        assert!(figures.cpu_warns);
        assert_eq!(figures.memory, Some(75.0));
        assert!(!figures.memory_warns);
        assert!(Figures::of(&stats(1.0, 1.0, 8, vec![HostWarning::Swap])).memory_warns);
        assert_eq!(Figures::of(&stats(1.0, 0.0, 0, Vec::new())).memory, None);
        let now = Timestamp::from_second(10_000).expect("a time");
        let ago = |seconds: i64| Timestamp::from_second(10_000 - seconds).expect("a time");
        assert_eq!(seen_ago(ago(20), now), "just now");
        assert_eq!(seen_ago(ago(12 * 60), now), "12m ago");
        assert_eq!(seen_ago(ago(3 * 3600), now), "3h ago");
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
        assert_eq!(load(&s), "50 · 48 · 41");
        assert_eq!(load(&stats(0.0, 1.0, 8, Vec::new())), "1.2 · 0.9 · 0.7");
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
    fn the_section_draws_lines_online_and_plain_last_known_figures_offline() {
        let now = Timestamp::from_second(1_000_000 + 2 * 3600).expect("a time");
        let mut sample = stats(34.0, 12.1, 32, vec![HostWarning::Disk, HostWarning::Swap]);
        sample.sampled_at = Timestamp::from_second(1_000_000 - 60).expect("a time");
        let mut history = History::default();
        history.append(&sample);
        // Online with stats: its warnings, CPU and memory as lines, the rest as rows.
        let online = Section::of(
            Some(&fleet_host(true, Some(sample.clone()))),
            Some(&history),
            now,
        )
        .expect("a section");
        assert_eq!(online.title, "Workload");
        assert_eq!(
            online.warnings.as_deref(),
            Some("Disk almost full · Low memory")
        );
        let trends: Vec<(&str, &str, bool)> = online
            .trends
            .iter()
            .map(|t| (t.title, t.value.as_str(), t.warns))
            .collect();
        assert_eq!(
            trends,
            [
                ("CPU", "34%", false),
                ("Memory", "38% · 12.1 / 32 GB", true)
            ]
        );
        assert_eq!(online.trends[0].points, [(1_000_000 - 60, 34.0)]);
        let titles: Vec<&str> = online.figures.iter().map(|f| f.title).collect();
        assert_eq!(titles, ["Load average", "Swap", "Disk", "Uptime"]);
        assert_eq!(online.figures[0].detail.as_deref(), Some("8 cores"));
        // Online without stats, or unknown to any hub: no section, never zeros.
        assert_eq!(Section::of(Some(&fleet_host(true, None)), None, now), None);
        assert_eq!(Section::of(None, None, now), None);
        // Offline: when it was last seen and its figures labelled as the last known, as plain
        // rows with no lines.
        let offline = Section::of(Some(&fleet_host(false, Some(sample))), Some(&history), now)
            .expect("a section");
        assert_eq!(offline.title, "Last known workload");
        assert!(offline.trends.is_empty());
        let rows: Vec<(&str, &str)> = offline
            .figures
            .iter()
            .map(|f| (f.title, f.value.as_str()))
            .collect();
        assert_eq!(
            rows[..3],
            [
                ("Last seen", "2 hr. ago"),
                ("CPU", "34%"),
                ("Memory", "38% · 12.1 / 32 GB")
            ]
        );
        assert_eq!(rows.len(), 7);
        // Offline with none kept: only when it was last seen.
        let bare = Section::of(Some(&fleet_host(false, None)), None, now).expect("a section");
        assert_eq!(bare.title, "Last known workload");
        assert_eq!(bare.figures.len(), 1);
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
        let section = Section::of(Some(&offline), None, now).expect("a section");
        assert_eq!(section.figures[0].value, "just now");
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
