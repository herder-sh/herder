//! A machine's page as the web app words it: how this browser reaches it (its connection
//! card and round trips), what fits on it, and where its herder update stands. Unit tests
//! cover the words; the page itself is `machine_view`.

use herder_client_core::{ConnectionQuality, ConnectionState, Machine, RouteKind, route_kind};
use herder_protocol::{PermissionMode, Timestamp, UpdateStage};

/// How good a link is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Good,
    Fair,
    Poor,
}

impl Level {
    /// The class of its dot: a colour and a shape.
    pub fn class(self) -> &'static str {
        match self {
            Level::Good => "online",
            Level::Fair => "connecting",
            Level::Poor => "offline",
        }
    }
}

/// A link's verdict from its round trips.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub level: Level,
    pub summary: String,
    pub advice: String,
}

/// The verdict on `quality`, as the apps give it; `None` until a round trip was measured.
pub fn verdict(quality: &ConnectionQuality) -> Option<Verdict> {
    let average = quality.average_rtt_ms?;
    let (low, high) = (
        quality.min_rtt_ms.unwrap_or(average),
        quality.max_rtt_ms.unwrap_or(average),
    );
    let spread = high.saturating_sub(low);
    let (level, summary, advice) = if quality.missed_pongs > 0 {
        (
            Level::Poor,
            format!(
                "{} ping{} went unanswered",
                quality.missed_pongs,
                if quality.missed_pongs == 1 { "" } else { "s" }
            ),
            "The network drops packets or the machine stalls. Check its load, and its network \
             or VPN.",
        )
    } else if average >= 300 {
        (
            Level::Poor,
            format!("Slow: {average} ms on average"),
            "Sending and streaming will lag. A direct route (not relayed) or a closer network \
             helps.",
        )
    } else if spread >= 200 && spread > average {
        (
            Level::Fair,
            format!("Unsteady: {low}–{high} ms"),
            "Round trips vary a lot, often Wi-Fi or a busy uplink.",
        )
    } else if average >= 120 {
        (Level::Fair, format!("Usable: {average} ms on average"), "")
    } else {
        (Level::Good, format!("Fast: {average} ms on average"), "")
    };
    Some(Verdict {
        level,
        summary,
        advice: advice.to_owned(),
    })
}

/// The numbers of the round trips: the latest, the average, the range and the pings missed.
pub fn trip_stats(quality: &ConnectionQuality) -> [(&'static str, String); 4] {
    let ms = |value: Option<u32>| value.map_or("—".to_owned(), |ms| format!("{ms} ms"));
    [
        ("Round trip", ms(quality.last_rtt_ms)),
        ("Average", ms(quality.average_rtt_ms)),
        (
            "Range",
            match (quality.min_rtt_ms, quality.max_rtt_ms) {
                (Some(low), Some(high)) => format!("{low}–{high} ms"),
                _ => "—".to_owned(),
            },
        ),
        ("Missed", quality.missed_pongs.to_string()),
    ]
}

/// A round trip's bar class: fast, usable or slow.
pub fn trip_class(ms: u32) -> &'static str {
    match ms {
        300.. => "poor",
        120.. => "fair",
        _ => "good",
    }
}

/// The name of the route an address takes.
pub fn route_name(address: &str, machines: &[Machine]) -> String {
    if crate::bridge::is_bridge(address) {
        return THIS_COMPUTER.to_owned();
    }
    match route_kind(address.to_owned()) {
        RouteKind::HomeNetwork => "Local network".to_owned(),
        RouteKind::OwnVpn { .. } => "Your WireGuard".to_owned(),
        RouteKind::Direct => "Internet".to_owned(),
        RouteKind::SystemVpn => "Tailscale".to_owned(),
        RouteKind::HubWireGuard => "herder’s VPN".to_owned(),
        RouteKind::Tunnel => "Tunnel".to_owned(),
        RouteKind::Hub { hub } => format!(
            "Through {}",
            machines
                .iter()
                .find(|m| m.host_id == hub)
                .map_or("a hub", |m| m.name.as_str())
        ),
        RouteKind::CloudflareRelay => "Cloudflare relay".to_owned(),
    }
}

/// What the route through the bridge of herder on this computer is called
/// (docs/specs/web-local-bridge.md).
pub const THIS_COMPUTER: &str = "herder on this computer";

/// An address as a row shows it: a route through a hub names the hub, and one through the
/// bridge of herder on this computer says so.
pub fn address_label(address: &str, machines: &[Machine]) -> String {
    if crate::bridge::is_bridge(address) {
        return THIS_COMPUTER.to_owned();
    }
    match route_kind(address.to_owned()) {
        RouteKind::Hub { .. } => route_name(address, machines).to_lowercase(),
        _ => address.to_owned(),
    }
}

/// Whether this browser can connect through `address`: a browser has only WebSockets, so a
/// tunnel's `wss://` address or a route through a hub (docs/specs/web-app.md).
pub fn browser_reaches(address: &str) -> bool {
    address.starts_with("wss://")
        || address.starts_with("ws://")
        || matches!(
            route_kind(address.to_owned()),
            RouteKind::Hub { .. } | RouteKind::Tunnel
        )
}

/// What the connection card says about `machine`, row by row: label, value, and whether the
/// value is an address. A row with nothing to say is left out.
pub fn connection_rows(
    machine: &Machine,
    machines: &[Machine],
    now: Timestamp,
) -> Vec<(&'static str, String, bool)> {
    let mut rows = Vec::new();
    let connected = machine.connection == ConnectionState::Connected;
    if let (true, Some(address)) = (connected, &machine.address) {
        rows.push((
            "Route",
            format!("{} · WebSocket", route_name(address, machines)),
            false,
        ));
        if !matches!(route_kind(address.clone()), RouteKind::Hub { .. }) {
            rows.push(("Address", address.clone(), true));
        }
    }
    let quality = &machine.quality;
    if let (true, Some(last)) = (connected, quality.last_rtt_ms) {
        let average = quality
            .average_rtt_ms
            .map(|average| format!(" · {average} ms on average"))
            .unwrap_or_default();
        rows.push(("Round trip", format!("{last} ms{average}"), false));
        if let Some(verdict) = verdict(quality).filter(|v| v.level != Level::Good) {
            let said: Vec<&str> = [verdict.summary.as_str(), verdict.advice.as_str()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect();
            rows.push(("Link", said.join(". "), false));
        }
    }
    if let (true, Some(since)) = (connected, quality.connected_since) {
        rows.push((
            "Connected for",
            duration(now.as_second() - since.as_second()),
            false,
        ));
    }
    if quality.reconnects > 0 {
        rows.push((
            "Reconnects",
            format!("{} since the app opened", quality.reconnects),
            false,
        ));
    }
    if let ConnectionState::Disconnected { error } = &machine.connection
        && !error.is_empty()
    {
        rows.push(("Why", explain(error), false));
    }
    if !machine.addresses.iter().any(|a| browser_reaches(a)) {
        rows.push((
            "Browser",
            "No wss:// address: a browser reaches a machine only through a tunnel or its hub. \
             Add one under Public addresses, or link it to a hub."
                .to_owned(),
            false,
        ));
    }
    rows
}

/// A disconnection as the person can act on it.
pub fn explain(error: &str) -> String {
    if error.contains("not signed in to the hub") {
        return "Sign in to your hub first: this browser reaches it through the hub.".to_owned();
    }
    let digits = |rest: &str| rest.chars().take_while(char::is_ascii_digit).collect();
    let theirs: Option<String> = error
        .split_once("this daemon speaks ")
        .map(|(_, rest)| digits(rest));
    let ours: Option<String> = error
        .split_once("protocol version ")
        .map(|(_, rest)| digits(rest));
    match (theirs, ours) {
        (Some(theirs), Some(ours)) => format!(
            "Runs a different herder (protocol {theirs}; this app speaks {ours}). Update one of \
             them to connect."
        ),
        _ => error.to_owned(),
    }
}

/// `seconds` as "42s", "3m 5s" or "2h 10m".
pub fn duration(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match (h, m) {
        (0, 0) => format!("{s}s"),
        (0, _) => format!("{m}m {s}s"),
        _ => format!("{h}h {m}m"),
    }
}

/// About how many turns fit on a machine at once: a core and 2 GB of memory each, leaving a
/// quarter of its cores to everything else.
pub fn fit(cores: u32, memory_bytes: u64) -> u64 {
    (u64::from(cores) * 3 / 4).min(memory_bytes >> 31).max(1)
}

/// "16 GB, 8 cores · about 6 fit", under "Turns at once".
pub fn fit_hint(cores: u32, memory_bytes: u64) -> String {
    let memory = (memory_bytes + (1 << 29)) >> 30;
    format!(
        "{memory} GB, {cores} cores · about {} fit",
        fit(cores, memory_bytes)
    )
}

/// What a machine said to this browser's `update_daemon`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Pending,
    Accepted,
    /// The machine refused it, for this reason; nothing changed.
    Refused(String),
    /// No answer came, for this reason, as when the link dropped: the machine may have taken
    /// it all the same, which the stages it reports then tell.
    Unanswered(String),
}

/// An update of a machine's herder as this browser started it, kept past the restart that
/// clears the machine's own stage: which version it ran, how often this browser had
/// reconnected to it then, the stage it still reported then from an update before, and the
/// last stage it reported since.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateJob {
    pub answer: Answer,
    pub from: Option<String>,
    pub reconnects: u32,
    pub before: Option<UpdateStage>,
    pub stage: Option<UpdateStage>,
}

impl UpdateJob {
    /// One about to be asked of `machine`.
    pub fn new(machine: &Machine) -> Self {
        Self {
            answer: Answer::Pending,
            from: machine.herder_version.clone(),
            reconnects: machine.quality.reconnects,
            before: machine.update.clone(),
            stage: None,
        }
    }

    /// Keeps the stage `machine` reports now, which it forgets as it restarts; not the one an
    /// update before left, until this one reported another.
    pub fn record(&mut self, machine: &Machine) {
        if machine.connection == ConnectionState::Connected
            && self.answer != Answer::Pending
            && let Some(stage) = &machine.update
            && (self.stage.is_some() || self.before.as_ref() != Some(stage))
        {
            self.stage = Some(stage.clone());
        }
    }
}

/// Where an update of a machine's herder stands, as the page says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateProgress {
    Starting,
    WaitingForTurns(u32),
    Downloading(String),
    Restarting(String),
    /// Restarted, or restarting, and this browser is not back yet; on the version it restarts
    /// on, when it said.
    Reconnecting(Option<String>),
    Updated {
        from: Option<String>,
        to: String,
    },
    UpToDate(String),
    Failed(String),
}

impl UpdateProgress {
    /// Whether it ended: updated, up to date, or failed.
    pub fn finished(&self) -> bool {
        matches!(
            self,
            UpdateProgress::Updated { .. }
                | UpdateProgress::UpToDate(_)
                | UpdateProgress::Failed(_)
        )
    }

    /// In words, on the machine `name`.
    pub fn text(&self, name: &str) -> String {
        match self {
            UpdateProgress::Starting => "Starting the update".to_owned(),
            UpdateProgress::WaitingForTurns(1) => "Waiting for 1 turn to finish".to_owned(),
            UpdateProgress::WaitingForTurns(n) => format!("Waiting for {n} turns to finish"),
            UpdateProgress::Downloading(to) => format!("Downloading herder {to}"),
            UpdateProgress::Restarting(to) => format!("Restarting on {to}"),
            UpdateProgress::Reconnecting(Some(to)) => {
                format!("Restarting on {to}: reconnecting to {name}…")
            }
            UpdateProgress::Reconnecting(None) => format!("Restarting: reconnecting to {name}…"),
            UpdateProgress::Updated {
                from: Some(from),
                to,
            } => {
                format!("Updated from {from} to {to}")
            }
            UpdateProgress::Updated { from: None, to } => format!("Updated to {to}"),
            UpdateProgress::UpToDate(version) => format!("Up to date: {version}"),
            UpdateProgress::Failed(reason) => format!("Update failed: {reason}"),
        }
    }
}

/// What `stage` says on its own.
fn stage_progress(stage: &UpdateStage) -> UpdateProgress {
    match stage {
        UpdateStage::WaitingForIdle { running_turns } => {
            UpdateProgress::WaitingForTurns(*running_turns)
        }
        UpdateStage::Downloading { to, .. } => UpdateProgress::Downloading(to.clone()),
        UpdateStage::Restarting { to, .. } => UpdateProgress::Restarting(to.clone()),
        UpdateStage::UpToDate { version } => UpdateProgress::UpToDate(version.clone()),
        UpdateStage::Failed { reason } => UpdateProgress::Failed(reason.clone()),
    }
}

/// Where `job` stands, as `machine` is listed now. While the machine restarts it is
/// reconnecting, not offline; it is done once the machine is back on another version, and
/// failed when it is back on the same one with no stage to say: it restarted before the update
/// ended, or never took it. The stage a machine reports is gone once it restarted, so what
/// `job` kept says where it was.
pub fn update_progress(job: &UpdateJob, machine: &Machine) -> UpdateProgress {
    match &job.answer {
        Answer::Pending => return UpdateProgress::Starting,
        Answer::Refused(reason) => return UpdateProgress::Failed(reason.clone()),
        Answer::Accepted | Answer::Unanswered(_) => {}
    }
    let restarting_to = match &job.stage {
        Some(UpdateStage::Restarting { to, .. } | UpdateStage::Downloading { to, .. }) => {
            Some(to.clone())
        }
        _ => None,
    };
    if machine.connection != ConnectionState::Connected {
        return match &job.stage {
            Some(stage @ (UpdateStage::UpToDate { .. } | UpdateStage::Failed { .. })) => {
                stage_progress(stage)
            }
            _ => UpdateProgress::Reconnecting(restarting_to),
        };
    }
    if let Some(stage) = &machine.update {
        return stage_progress(stage);
    }
    // Connected, and the machine says no stage: before the first, or after it restarted.
    if let Some(version) = &machine.herder_version
        && job.from.as_ref() != Some(version)
    {
        return UpdateProgress::Updated {
            from: job.from.clone(),
            to: version.clone(),
        };
    }
    // Back on the same version, the machine says no stage: one underway says its stage again
    // as the browser reconnects.
    let back = machine.quality.reconnects > job.reconnects;
    let on = machine
        .herder_version
        .as_deref()
        .unwrap_or("its old herder");
    match (&job.stage, &job.answer) {
        (Some(UpdateStage::Restarting { to, .. }), _) if back => {
            UpdateProgress::Failed(format!("{} came back on {on}, not {to}", machine.name))
        }
        (Some(stage @ (UpdateStage::UpToDate { .. } | UpdateStage::Failed { .. })), _) => {
            stage_progress(stage)
        }
        (Some(_), _) if back => UpdateProgress::Failed(format!(
            "{} restarted on {on} before the update ended",
            machine.name
        )),
        (None, Answer::Unanswered(reason)) if back => UpdateProgress::Failed(reason.clone()),
        (Some(stage), _) => stage_progress(stage),
        (None, _) => UpdateProgress::Starting,
    }
}

/// The permission modes, least first, as the apps list them.
pub const MODES: [PermissionMode; 4] = [
    PermissionMode::ReadOnly,
    PermissionMode::Ask,
    PermissionMode::AutoEdit,
    PermissionMode::FullAccess,
];

/// A permission mode, in words.
pub fn mode_label(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::ReadOnly => "Read only",
        PermissionMode::Ask => "Ask",
        PermissionMode::AutoEdit => "Auto edit",
        PermissionMode::FullAccess => "Full access",
    }
}

/// A permission mode, as a form's value.
pub fn mode_key(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::ReadOnly => "read_only",
        PermissionMode::Ask => "ask",
        PermissionMode::AutoEdit => "auto_edit",
        PermissionMode::FullAccess => "full_access",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quality(average: u32, low: u32, high: u32, missed: u32) -> ConnectionQuality {
        ConnectionQuality {
            last_rtt_ms: Some(average),
            average_rtt_ms: Some(average),
            min_rtt_ms: Some(low),
            max_rtt_ms: Some(high),
            missed_pongs: missed,
            ..ConnectionQuality::default()
        }
    }

    #[test]
    fn a_link_is_judged_by_its_round_trips() {
        assert_eq!(verdict(&ConnectionQuality::default()), None);
        let said = |q| verdict(&q).map(|v| (v.level, v.summary));
        assert_eq!(
            said(quality(40, 30, 60, 0)),
            Some((Level::Good, "Fast: 40 ms on average".into()))
        );
        assert_eq!(
            said(quality(150, 140, 170, 0)),
            Some((Level::Fair, "Usable: 150 ms on average".into()))
        );
        assert_eq!(
            said(quality(90, 20, 400, 0)),
            Some((Level::Fair, "Unsteady: 20–400 ms".into()))
        );
        assert_eq!(
            said(quality(350, 300, 400, 0)),
            Some((Level::Poor, "Slow: 350 ms on average".into()))
        );
        assert_eq!(
            said(quality(40, 30, 60, 2)),
            Some((Level::Poor, "2 pings went unanswered".into()))
        );
    }

    #[test]
    fn what_fits_on_a_machine_leaves_room_for_everything_else() {
        assert_eq!(fit_hint(8, 16 << 30), "16 GB, 8 cores · about 6 fit");
        assert_eq!(fit_hint(16, 8 << 30), "8 GB, 16 cores · about 4 fit");
        assert_eq!(fit(1, 1 << 30), 1);
    }

    #[test]
    fn a_browser_reaches_tunnels_and_hubs_only() {
        assert!(browser_reaches("wss://box.example.com"));
        assert!(browser_reaches("hub://home-hub"));
        assert!(!browser_reaches("192.168.1.4:7447"));
        assert!(!browser_reaches("box.tailnet.ts.net:7447"));
    }

    #[test]
    fn a_protocol_mismatch_says_to_update() {
        assert_eq!(
            explain("this daemon speaks 9, this client protocol version 8"),
            "Runs a different herder (protocol 9; this app speaks 8). Update one of them to \
             connect."
        );
        assert_eq!(explain("refused"), "refused");
        assert_eq!(duration(3725), "1h 2m");
        assert_eq!(duration(65), "1m 5s");
    }

    fn machine(version: &str, connection: ConnectionState, reconnects: u32) -> Machine {
        let mut machine: Machine = serde_json::from_value(serde_json::json!({
            "host_id": "a", "name": "trash-can", "addresses": [], "address": null,
            "fingerprint": "fp", "connection": "Connected",
            "quality": ConnectionQuality::default(), "role": "owner", "user_id": null,
            "person_id": "me", "herder_version": version, "sessions": [], "hosts": [],
            "projects": [], "accounts": [], "failover": {"pin": false}, "providers": [],
            "terminals": [], "resources": null, "session_usage": {}, "hub": null,
            "skills": null, "session_skills": {}, "update": null, "approvals": []
        }))
        .unwrap_or_else(|err| panic!("a machine: {err}"));
        machine.connection = connection;
        machine.quality.reconnects = reconnects;
        machine
    }

    fn offline() -> ConnectionState {
        ConnectionState::Disconnected {
            error: "connection reset".into(),
        }
    }

    #[test]
    fn an_update_goes_from_its_stages_through_reconnecting_to_the_new_version() {
        let mut m = machine("0.31.1", ConnectionState::Connected, 2);
        // A stage the machine still reports from an update before is not this one's.
        m.update = Some(UpdateStage::UpToDate {
            version: "0.31.1".into(),
        });
        let mut job = UpdateJob::new(&m);
        assert_eq!(update_progress(&job, &m), UpdateProgress::Starting);
        job.record(&m);
        assert_eq!(job.stage, None);
        assert_eq!(update_progress(&job, &m), UpdateProgress::Starting);
        job.answer = Answer::Accepted;
        job.record(&m);
        assert_eq!(job.stage, None);
        m.update = Some(UpdateStage::WaitingForIdle { running_turns: 2 });
        job.record(&m);
        let said = update_progress(&job, &m);
        assert_eq!(said.text("trash-can"), "Waiting for 2 turns to finish");
        assert!(!said.finished());
        m.update = Some(UpdateStage::Restarting {
            from: "0.31.1".into(),
            to: "0.33.1".into(),
        });
        job.record(&m);
        assert_eq!(
            update_progress(&job, &m),
            UpdateProgress::Restarting("0.33.1".into())
        );

        // It restarts: the browser loses it, and the stage with it.
        let mut m = machine("0.31.1", offline(), 2);
        job.record(&m);
        let said = update_progress(&job, &m);
        assert_eq!(said, UpdateProgress::Reconnecting(Some("0.33.1".into())));
        assert_eq!(
            said.text("trash-can"),
            "Restarting on 0.33.1: reconnecting to trash-can…"
        );
        assert!(!said.finished());
        m.connection = ConnectionState::Connecting;
        assert!(!update_progress(&job, &m).finished());

        // Back, on the new version.
        let m = machine("0.33.1", ConnectionState::Connected, 3);
        job.record(&m);
        let said = update_progress(&job, &m);
        assert_eq!(said.text("trash-can"), "Updated from 0.31.1 to 0.33.1");
        assert!(said.finished());
    }

    #[test]
    fn an_update_whose_stages_were_missed_is_done_on_the_new_version() {
        let m = machine("0.31.1", ConnectionState::Connected, 0);
        let mut job = UpdateJob::new(&m);
        job.answer = Answer::Accepted;
        // The browser saw no stage before the machine went.
        let gone = machine("0.31.1", offline(), 0);
        assert_eq!(
            update_progress(&job, &gone),
            UpdateProgress::Reconnecting(None)
        );
        let back = machine("0.33.1", ConnectionState::Connected, 1);
        assert_eq!(
            update_progress(&job, &back),
            UpdateProgress::Updated {
                from: Some("0.31.1".into()),
                to: "0.33.1".into()
            }
        );
    }

    #[test]
    fn an_update_back_on_the_old_version_or_refused_failed() {
        let mut m = machine("0.31.1", ConnectionState::Connected, 0);
        let mut job = UpdateJob::new(&m);
        job.answer = Answer::Accepted;
        m.update = Some(UpdateStage::Restarting {
            from: "0.31.1".into(),
            to: "0.33.1".into(),
        });
        job.record(&m);
        // Before it went, the same version is no failure.
        let still = machine("0.31.1", ConnectionState::Connected, 0);
        assert_eq!(
            update_progress(&job, &still),
            UpdateProgress::Restarting("0.33.1".into())
        );
        let back = machine("0.31.1", ConnectionState::Connected, 1);
        let said = update_progress(&job, &back);
        assert_eq!(
            said.text("trash-can"),
            "Update failed: trash-can came back on 0.31.1, not 0.33.1"
        );
        assert!(said.finished());

        // Restarted another way while it downloaded, it is no longer underway.
        let mut m = machine("0.31.1", ConnectionState::Connected, 0);
        let mut job = UpdateJob::new(&m);
        job.answer = Answer::Accepted;
        m.update = Some(UpdateStage::Downloading {
            from: "0.31.1".into(),
            to: "0.33.1".into(),
        });
        job.record(&m);
        assert_eq!(
            update_progress(&job, &back).text("trash-can"),
            "Update failed: trash-can restarted on 0.31.1 before the update ended"
        );

        let mut refused = UpdateJob::new(&back);
        refused.answer = Answer::Refused("an update is underway already".into());
        assert!(update_progress(&refused, &back).finished());

        // An answer lost with the link is no failure while the machine says it updates.
        let mut m = machine("0.31.1", ConnectionState::Connected, 0);
        let mut lost = UpdateJob::new(&m);
        lost.answer = Answer::Unanswered("connection reset".into());
        let gone = machine("0.31.1", offline(), 0);
        assert_eq!(
            update_progress(&lost, &gone),
            UpdateProgress::Reconnecting(None)
        );
        m.quality.reconnects = 1;
        m.update = Some(UpdateStage::Downloading {
            from: "0.31.1".into(),
            to: "0.33.1".into(),
        });
        lost.record(&m);
        assert_eq!(
            update_progress(&lost, &m),
            UpdateProgress::Downloading("0.33.1".into())
        );
        // Back with nothing to say, the machine never took it.
        let mut never = UpdateJob::new(&machine("0.31.1", ConnectionState::Connected, 0));
        never.answer = Answer::Unanswered("connection reset".into());
        assert_eq!(
            update_progress(&never, &back),
            UpdateProgress::Failed("connection reset".into())
        );

        // Up to date ends it, and stays said while the browser reconnects.
        let mut m = machine("0.33.1", ConnectionState::Connected, 0);
        let mut job = UpdateJob::new(&m);
        job.answer = Answer::Accepted;
        m.update = Some(UpdateStage::UpToDate {
            version: "0.33.1".into(),
        });
        job.record(&m);
        assert_eq!(
            update_progress(&job, &m).text("trash-can"),
            "Up to date: 0.33.1"
        );
        let gone = machine("0.33.1", offline(), 0);
        assert_eq!(
            update_progress(&job, &gone),
            UpdateProgress::UpToDate("0.33.1".into())
        );
    }

    #[test]
    fn the_bridge_of_herder_on_this_computer_is_named_as_a_route() {
        let bridge = crate::bridge::url(&"ab".repeat(32)).unwrap();
        assert_eq!(route_name(&bridge, &[]), THIS_COMPUTER);
        assert_eq!(address_label(&bridge, &[]), THIS_COMPUTER);
        assert!(browser_reaches(&bridge));
        assert_eq!(
            address_label("ws://127.0.0.1:7447", &[]),
            "ws://127.0.0.1:7447"
        );
    }
}
