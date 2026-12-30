//! Per-session systemd scopes: every agent CLI runs inside its own transient user scope, so a
//! runaway build in one session is throttled or killed there instead of freezing the host.
//!
//! Each start of a session's CLI runs it as
//!
//! ```text
//! systemd-run --user --scope --quiet --collect --unit=herder-<session>-<n>
//!     --property=CPUWeight=… --property=MemoryHigh=… --property=MemoryMax=…
//!     --property=MemorySwapMax=0 --property=OOMPolicy=continue --nice=… -- <cli> <args>
//! ```
//!
//! through [`StartRequest::launcher`](herder_adapters::StartRequest::launcher). `systemd-run
//! --scope` execs into the CLI, so the CLI keeps its pid, environment, working directory and
//! pipes, and everything it starts lands in the scope too.
//!
//! - `MemoryMax` is where the kernel OOM-kills inside the scope. Swap is off for the scope: the
//!   host has gigabytes of it, and a scope paging out to disk stalls the whole machine just as
//!   running out of memory does.
//! - `MemoryHigh` is left out by default (`memory_high_percent = 100`). Without swap, a scope
//!   held at it stalls on reclaim instead of failing, and the stall is memory pressure in the
//!   user's `app.slice`, which systemd-oomd watches (`ManagedOOMMemoryPressure=kill`, 50% for
//!   20 s by default): oomd then kills the whole scope, agent included, where `MemoryMax` alone
//!   would have killed one compiler.
//! - `OOMPolicy=continue` kills only the process that ran out, such as one `rustc`, and leaves
//!   the agent running to see its command fail; systemd's default would stop the whole scope.
//!   systemd before 253 refuses the property on a scope, so it is left out there: 252 then
//!   kills the whole scope, and older ones only the process.
//! - The limits come from the daemon's `[resources]` table ([`ResourcesConfig`]), computed from
//!   the host's memory at start. Child sessions get a smaller CPU weight than primaries.
//!
//! Support is probed once at startup ([`Scopes::detect`]). Without a systemd user session the
//! CLIs run unwrapped, a warning is logged, and [`Scopes::limits_on`] is false.
//!
//! [`run_sampler`] reads each scope's cgroup every [`SAMPLE_INTERVAL`], adds the containers
//! [`Docker`] tracks for the session, and publishes
//! [`ServerMessage::SessionResources`](herder_protocol::ServerMessage::SessionResources)
//! through the [`Fanout`] when it changed; once neither is left, it publishes one zero usage.
//!
//! When a session's CLI fails, [`Scopes::oom_killed`] says whether the kernel's OOM killer or
//! systemd-oomd killed in its scope: from the scope's `memory.events` while the scope lives,
//! else from the entry systemd journals for the unit as the kill happens, since a scope whose
//! last process died is gone at once. oomd kills leave no trace in `memory.events`.
//!
//! Archiving a session stops what it left running ([`Scopes::stop`], [`processes`]); its
//! containers stay up and listed, for the user to bring down.
//!
//! Scopes bound each session; [`Admission`] bounds their sum: a turn starts only while the
//! host has room for it ([`admission`]).

pub mod admission;
mod cgroup;
pub mod docker;
pub mod processes;

use std::collections::HashMap;
use std::ffi::OsString;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use futures_util::future::BoxFuture;
use herder_protocol::{Container, SessionId, SessionUsage};
use serde::Deserialize;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::fanout::Fanout;

pub use admission::{
    Admission, Budget, Hold, Parked, Permit, ReadHost, Reading, Ticket, this_host,
};
pub use cgroup::Sample;
pub use docker::Docker;

/// How often scopes are read; the contract's limit for `session_resources`.
pub const SAMPLE_INTERVAL: Duration = Duration::from_secs(2);

/// How long a launched scope may take to appear before it is forgotten: its CLI never started.
const APPEAR_TIMEOUT: Duration = Duration::from_secs(60);

/// How many times, [`JOURNAL_RETRY`] apart, a gone scope's journal is read for an OOM kill
/// systemd may not have written yet.
const JOURNAL_TRIES: u32 = 3;
const JOURNAL_RETRY: Duration = Duration::from_millis(200);

/// systemd's `MESSAGE_ID` for "The kernel OOM killer killed some processes in this unit".
const UNIT_OOM_MESSAGE_ID: &str = "fe6faa94e7774663a0da52717891d8ef";

/// systemd's `MESSAGE_ID` for "systemd-oomd killed some processes in this unit".
const UNIT_OOMD_MESSAGE_ID: &str = "d989611b15e44c9dbf31e3c81256e4ed";

/// How long the startup probe may take.
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// Per-session limits and the host's turn budget: the `[resources]` table.
///
/// ```toml
/// [resources]
/// memory_max_percent = 40   # of the host's RAM, per session
/// memory_high_percent = 100 # of memory_max, where throttling starts; 100 is none
/// cpu_weight = 100          # primaries; systemd's default for everything else is 100
/// child_cpu_weight = 50     # child sessions
/// nice = 10
/// max_turns = 3             # turns running at once; max(1, cores / 4) when absent
/// min_memory_available_mib = 2048  # MemAvailable a new turn needs
/// max_memory_pressure = 20  # PSI memory `some avg10`, in percent, that stops new turns
/// max_load_percent = 100    # 1-min load, in percent of the cores, that stops new turns
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ResourcesConfig {
    /// Memory one session may use, in percent of the host's RAM.
    pub memory_max_percent: u8,
    /// Where the scope starts being throttled, in percent of the session's memory maximum; at
    /// 100 it never is.
    pub memory_high_percent: u8,
    /// CPU weight of a primary session's scope, 1 to 10000.
    pub cpu_weight: u16,
    /// CPU weight of a child session's scope, 1 to 10000.
    pub child_cpu_weight: u16,
    /// Niceness of every agent CLI, -20 to 19.
    pub nice: i8,
    /// Most turns running on this host at once; `None` is a quarter of its cores, at least 1.
    pub max_turns: Option<u32>,
    /// Least memory available, in MiB, for a new turn to start.
    pub min_memory_available_mib: u64,
    /// PSI memory `some avg10`, in percent, at which no new turn starts, 1 to 100.
    pub max_memory_pressure: u8,
    /// One-minute load average, in percent of the cores, at which no new turn starts.
    pub max_load_percent: u16,
}

impl Default for ResourcesConfig {
    fn default() -> Self {
        Self {
            memory_max_percent: 40,
            memory_high_percent: 100,
            cpu_weight: 100,
            child_cpu_weight: 50,
            nice: 10,
            max_turns: None,
            min_memory_available_mib: 2048,
            max_memory_pressure: 20,
            max_load_percent: 100,
        }
    }
}

impl ResourcesConfig {
    /// Checks every value is in the range systemd accepts.
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            (1..=100).contains(&self.memory_max_percent),
            "resources.memory_max_percent must be 1 to 100"
        );
        anyhow::ensure!(
            (1..=100).contains(&self.memory_high_percent),
            "resources.memory_high_percent must be 1 to 100"
        );
        for (key, weight) in [
            ("cpu_weight", self.cpu_weight),
            ("child_cpu_weight", self.child_cpu_weight),
        ] {
            anyhow::ensure!(
                (1..=10_000).contains(&weight),
                "resources.{key} must be 1 to 10000"
            );
        }
        anyhow::ensure!(
            (-20..=19).contains(&self.nice),
            "resources.nice must be -20 to 19"
        );
        anyhow::ensure!(
            self.max_turns
                .is_none_or(|turns| (1..=herder_protocol::MAX_TURNS_LIMIT).contains(&turns)),
            "resources.max_turns must be 1 to {}",
            herder_protocol::MAX_TURNS_LIMIT
        );
        anyhow::ensure!(
            (1..=100).contains(&self.max_memory_pressure),
            "resources.max_memory_pressure must be 1 to 100"
        );
        anyhow::ensure!(
            self.max_load_percent >= 1,
            "resources.max_load_percent must be at least 1"
        );
        Ok(())
    }

    /// The limits of one session on `host`. Its niceness is never below the daemon's own: an
    /// unprivileged process cannot lower it, and `systemd-run` would refuse to start the CLI.
    pub fn limits(&self, host: &Host, child: bool) -> Limits {
        let memory_max = host.memory_total / 100 * u64::from(self.memory_max_percent);
        Limits {
            cpu_weight: if child {
                self.child_cpu_weight
            } else {
                self.cpu_weight
            },
            // Multiplied first, so 100 percent is `memory_max` to the byte and sets no throttle.
            memory_high: u64::try_from(
                u128::from(memory_max) * u128::from(self.memory_high_percent) / 100,
            )
            .unwrap_or(memory_max),
            memory_max,
            nice: self.nice.max(host.nice),
        }
    }
}

impl ResourcesConfig {
    /// The turn budget of a host with `cores` CPUs.
    pub fn budget(&self, cores: u32) -> Budget {
        Budget {
            cores,
            max_turns: self.max_turns.unwrap_or((cores / 4).max(1)),
            min_memory_available: self.min_memory_available_mib.saturating_mul(1024 * 1024),
            max_memory_pressure: f64::from(self.max_memory_pressure),
            max_load: f64::from(cores) * f64::from(self.max_load_percent) / 100.0,
        }
    }
}

/// The limits one scope runs with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// systemd `CPUWeight`.
    pub cpu_weight: u16,
    /// systemd `MemoryHigh`, in bytes; left unset from `memory_max` up.
    pub memory_high: u64,
    /// systemd `MemoryMax`, in bytes.
    pub memory_max: u64,
    /// Niceness.
    pub nice: i8,
}

/// The host totals limits and usage are computed from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Host {
    /// RAM, in bytes.
    pub memory_total: u64,
    /// CPUs this process may run on.
    pub cores: u32,
    /// The daemon's own niceness.
    pub nice: i8,
}

impl Host {
    /// Reads this host's totals.
    pub fn read() -> anyhow::Result<Self> {
        let meminfo = std::fs::read_to_string("/proc/meminfo")?;
        let memory_total = cgroup::mem_total(&meminfo)
            .ok_or_else(|| anyhow::anyhow!("/proc/meminfo has no MemTotal"))?;
        let cores = cores();
        let stat = std::fs::read_to_string("/proc/self/stat")?;
        let nice = cgroup::nice(&stat)
            .ok_or_else(|| anyhow::anyhow!("/proc/self/stat has no niceness"))?;
        Ok(Self {
            memory_total,
            cores,
            nice,
        })
    }
}

/// CPUs this process may run on.
pub fn cores() -> u32 {
    std::thread::available_parallelism().map_or(1, |n| u32::try_from(n.get()).unwrap_or(u32::MAX))
}

/// Keeps a scope running when one of its processes runs out of memory; systemd 253 and later.
const OOM_POLICY: &str = "OOMPolicy=continue";

/// The `systemd-run` launcher for a scope named `unit` with `limits`; the CLI follows it.
/// `oom_policy` says whether this host's systemd takes `OOMPolicy` on a scope.
pub fn launcher(unit: &str, limits: &Limits, oom_policy: bool) -> Vec<OsString> {
    let mut argv: Vec<String> = ["systemd-run", "--user", "--scope", "--quiet", "--collect"]
        .map(str::to_owned)
        .to_vec();
    argv.push(format!("--unit={unit}"));
    let mut properties = vec![format!("CPUWeight={}", limits.cpu_weight)];
    if limits.memory_high < limits.memory_max {
        properties.push(format!("MemoryHigh={}", limits.memory_high));
    }
    properties.extend([
        format!("MemoryMax={}", limits.memory_max),
        "MemorySwapMax=0".to_owned(),
    ]);
    if oom_policy {
        properties.push(OOM_POLICY.to_owned());
    }
    for property in properties {
        argv.push(format!("--property={property}"));
    }
    argv.push(format!("--nice={}", limits.nice));
    argv.push("--".to_owned());
    argv.into_iter().map(OsString::from).collect()
}

/// The scope unit for the `n`th start of `session`'s CLI: `herder-<session>-<n>.scope`, with
/// anything systemd does not allow in a unit name replaced by `_`.
pub fn unit_name(session: &SessionId, n: u64) -> String {
    let session: String = session
        .as_str()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("herder-{session}-{n}.scope")
}

/// Who killed in the scope unit it is given for memory, if anyone did.
pub type OomCheck = Box<dyn Fn(String) -> BoxFuture<'static, Option<OomKill>> + Send + Sync>;

/// Who killed in a scope for memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OomKill {
    /// The kernel's OOM killer, at the scope's `MemoryMax`: one process, maybe the CLI.
    Kernel,
    /// systemd-oomd, for the host's memory pressure: every process in the scope.
    Oomd,
}

/// Every session's current scope, and whether scopes are used at all.
pub struct Scopes {
    config: ResourcesConfig,
    host: Host,
    on: bool,
    /// Whether this host's systemd takes `OOMPolicy` on a scope.
    oom_policy: bool,
    state: Mutex<State>,
    oom: OomCheck,
}

impl std::fmt::Debug for Scopes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scopes")
            .field("config", &self.config)
            .field("host", &self.host)
            .field("on", &self.on)
            .field("oom_policy", &self.oom_policy)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
struct State {
    /// Number of the next scope; starts at the daemon's start time, so a scope left behind by
    /// an earlier daemon never has the name of a new one.
    next: u64,
    scopes: HashMap<SessionId, Live>,
    /// The last usage published for each session still showing something.
    published: HashMap<SessionId, SessionUsage>,
}

/// One session's latest scope.
#[derive(Debug, Clone)]
struct Live {
    unit: String,
    launched: Instant,
    /// The scope's cgroup directory, once systemd has created it.
    cgroup: Option<PathBuf>,
    /// The previous reading, for the CPU share since then.
    last: Option<(Instant, Sample)>,
}

impl Scopes {
    /// Scopes with `config` on `host`; `on` says whether this host can run them.
    pub fn new(config: ResourcesConfig, host: Host, on: bool) -> Self {
        let next = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        Self {
            config,
            host,
            on,
            oom_policy: true,
            state: Mutex::new(State {
                next,
                scopes: HashMap::new(),
                published: HashMap::new(),
            }),
            oom: Box::new(|unit| Box::pin(systemd_oom_killed(unit))),
        }
    }

    /// These scopes, telling OOM kills with `check` instead of asking systemd.
    pub fn with_oom_check(self, check: OomCheck) -> Self {
        Self { oom: check, ..self }
    }

    /// Reads the host and probes once for a systemd user session that can run scopes. Without
    /// one, or when the host cannot be read, sessions run without limits and a warning says so.
    pub async fn detect(config: ResourcesConfig) -> Self {
        if !cfg!(target_os = "linux") {
            info!(
                "per-session resource limits need systemd, so they are Linux-only; agent CLIs \
                 on this host run without them, within capacity admission's turn, memory and \
                 load limits"
            );
            return Self::new(
                config,
                Host {
                    memory_total: 0,
                    cores: 1,
                    nice: 0,
                },
                false,
            );
        }
        let probed = match Host::read() {
            Ok(host) => probe(run_in_scope)
                .await
                .map(|oom_policy| (host, oom_policy)),
            Err(err) => Err(format!("reading the host's memory: {err:#}")),
        };
        let (host, oom_policy) = probed.as_ref().copied().unwrap_or((
            Host {
                memory_total: 0,
                cores: 1,
                nice: 0,
            },
            true,
        ));
        let on = match probed {
            Ok(_) => {
                let limits = config.limits(&host, false);
                info!(
                    memory_max = limits.memory_max,
                    memory_high = limits.memory_high,
                    cpu_weight = limits.cpu_weight,
                    child_cpu_weight = config.child_cpu_weight,
                    nice = limits.nice,
                    oom_policy,
                    "agent sessions run in systemd scopes"
                );
                true
            }
            Err(reason) => {
                warn!(
                    "resource limits are off: agent CLIs cannot run in systemd scopes \
                     ({reason}), so they run unconfined and can exhaust this host"
                );
                false
            }
        };
        Self {
            oom_policy,
            ..Self::new(config, host, on)
        }
    }

    /// Whether sessions run in scopes; false where the host has no systemd user session.
    pub fn limits_on(&self) -> bool {
        self.on
    }

    /// The limits a session gets: a child's CPU weight is the smaller one.
    pub fn limits(&self, child: bool) -> Limits {
        self.config.limits(&self.host, child)
    }

    /// The launcher for the next start of `session`'s CLI with `limits`, recording its scope as
    /// the session's; empty when limits are off.
    pub fn launch(&self, session: &SessionId, limits: &Limits) -> Vec<OsString> {
        if !self.on {
            return Vec::new();
        }
        let mut state = self.lock();
        let unit = unit_name(session, state.next);
        state.next += 1;
        let launcher = launcher(&unit, limits, self.oom_policy);
        state.scopes.insert(
            session.clone(),
            Live {
                unit,
                launched: Instant::now(),
                cgroup: None,
                last: None,
            },
        );
        launcher
    }

    /// The launcher for a short run beside `session`'s CLI, such as its title's, with
    /// `limits`: a scope of its own, named like the session's so archive stops it too, but not
    /// tracked as the session's latest; empty when limits are off.
    pub fn launch_aside(&self, session: &SessionId, limits: &Limits) -> Vec<OsString> {
        if !self.on {
            return Vec::new();
        }
        let unit = {
            let mut state = self.lock();
            state.next += 1;
            unit_name(session, state.next - 1)
        };
        launcher(&unit, limits, self.oom_policy)
    }

    /// The unit of `session`'s latest scope, while the daemon tracks it.
    pub fn unit(&self, session: &SessionId) -> Option<String> {
        self.lock()
            .scopes
            .get(session)
            .map(|live| live.unit.clone())
    }

    /// Who killed in `session`'s latest scope for memory, if anyone did; `None` with limits off.
    pub async fn oom_killed(&self, session: &SessionId) -> Option<OomKill> {
        let unit = self.unit(session)?;
        (self.oom)(unit).await
    }

    /// The pids of `session`'s live processes: those in its scopes, or with limits off,
    /// those started with its id in [`processes::SESSION_ENV`].
    pub async fn processes(&self, session: &SessionId) -> Vec<u32> {
        processes::list(self.source(session, &unit_prefix(session))).await
    }

    /// Stops everything `session` still runs, once its CLI is gone: `SIGTERM`, then `SIGKILL`
    /// after [`processes::TERM_GRACE`]. Returns how many processes there were.
    pub async fn stop(&self, session: &SessionId) -> usize {
        let prefix = unit_prefix(session);
        let stopped = processes::stop(self.source(session, &prefix)).await;
        if !stopped.is_empty() {
            info!(session_id = %session, pids = ?stopped, "stopped the archived session's leftover processes");
        }
        stopped.len()
    }

    fn source<'a>(&self, session: &'a SessionId, prefix: &'a str) -> processes::Source<'a> {
        if self.on {
            processes::Source::Scopes(prefix)
        } else {
            processes::Source::Env(session)
        }
    }

    /// Reads every scope once, adds each session's `containers`, and publishes the usages
    /// that changed.
    async fn sample(&self, fanout: &Fanout, containers: &HashMap<SessionId, Vec<Container>>) {
        let pending: Vec<(SessionId, String)> = self
            .lock()
            .scopes
            .iter()
            .filter(|(_, live)| live.cgroup.is_none())
            .map(|(session, live)| (session.clone(), live.unit.clone()))
            .collect();
        for (session, unit) in pending {
            if let Some(dir) = cgroup_of(&unit).await {
                let mut state = self.lock();
                if let Some(live) = state.scopes.get_mut(&session).filter(|l| l.unit == unit) {
                    live.cgroup = Some(dir);
                }
            }
        }
        let now = Instant::now();
        let mut publish = Vec::new();
        {
            let mut state = self.lock();
            let mut usages = HashMap::new();
            state.scopes.retain(|session, live| {
                let Some(dir) = &live.cgroup else {
                    return now.duration_since(live.launched) < APPEAR_TIMEOUT;
                };
                match Sample::read(dir) {
                    Ok(sample) => {
                        let usage = cgroup::usage(live.last.as_ref(), now, &sample, self.host);
                        live.last = Some((now, sample));
                        usages.insert(session.clone(), usage);
                        true
                    }
                    // The scope is gone: every process in it exited.
                    Err(_) => false,
                }
            });
            for (session, list) in containers {
                usages
                    .entry(session.clone())
                    .or_insert_with(cgroup::zero)
                    .containers
                    .clone_from(list);
            }
            let gone: Vec<SessionId> = state
                .published
                .keys()
                .filter(|session| !usages.contains_key(*session))
                .cloned()
                .collect();
            for session in gone {
                state.published.remove(&session);
                publish.push((session, cgroup::zero()));
            }
            for (session, usage) in usages {
                if state.published.get(&session) != Some(&usage) {
                    state.published.insert(session.clone(), usage.clone());
                    publish.push((session, usage));
                }
            }
        }
        for (session, usage) in publish {
            fanout.session_resources(&session, usage);
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        // Every update is a single insert, remove or field write, so a panic mid-update leaves
        // the state consistent.
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Publishes every session's usage, from `scopes` and `docker`, to `fanout` each
/// [`SAMPLE_INTERVAL`] until `shutdown`; `worktrees` lists every session's worktree.
pub async fn run_sampler<F, Fut>(
    scopes: &Scopes,
    docker: &Docker,
    worktrees: F,
    fanout: &Fanout,
    shutdown: CancellationToken,
) where
    F: Fn() -> Fut,
    Fut: Future<Output = anyhow::Result<Vec<(SessionId, PathBuf)>>>,
{
    let mut tick = tokio::time::interval(SAMPLE_INTERVAL);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            () = shutdown.cancelled() => return,
            _ = tick.tick() => {
                let containers = docker.poll(&worktrees).await;
                scopes.sample(fanout, &containers).await;
            }
        }
    }
}

/// The start of every scope unit name of `session`.
fn unit_prefix(session: &SessionId) -> String {
    let unit = unit_name(session, 0);
    unit.strip_suffix("0.scope").unwrap_or(&unit).to_owned()
}

/// Whether scopes work here, trying one with `run`, and if so whether they take `OOMPolicy`:
/// an older systemd refuses to start a scope with it, naming it.
async fn probe<F>(run: impl Fn(Option<&'static str>) -> F) -> Result<bool, String>
where
    F: Future<Output = Result<(), String>>,
{
    match run(Some(OOM_POLICY)).await {
        Ok(()) => Ok(true),
        Err(err) if err.contains("OOMPolicy") => run(None).await.map(|()| false),
        Err(err) => Err(err),
    }
}

/// Runs a no-op command in a scope with `property`, the way sessions will.
async fn run_in_scope(property: Option<&'static str>) -> Result<(), String> {
    let mut command = Command::new("systemd-run");
    command
        .args(["--user", "--scope", "--quiet", "--collect"])
        .args(property.map(|property| format!("--property={property}")))
        .args(["--", "true"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .kill_on_drop(true);
    let output = tokio::time::timeout(PROBE_TIMEOUT, command.output())
        .await
        .map_err(|_| "systemd-run did not answer".to_owned())?
        .map_err(|err| format!("running systemd-run: {err}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

/// Who killed in `unit` for memory: the kernel, by its cgroup's count while it exists, else
/// whoever systemd's journal entries for the unit name. oomd kills only ever show there.
async fn systemd_oom_killed(unit: String) -> Option<OomKill> {
    if let Some(dir) = cgroup_of(&unit).await
        && let Ok(events) = tokio::fs::read_to_string(dir.join("memory.events")).await
        && oom_kills(&events) > 0
    {
        return Some(OomKill::Kernel);
    }
    for attempt in 0..JOURNAL_TRIES {
        if attempt > 0 {
            tokio::time::sleep(JOURNAL_RETRY).await;
        }
        if let Some(kill) = journaled_oom(&unit).await {
            return Some(kill);
        }
    }
    None
}

/// The `oom_kill` count of a cgroup's `memory.events`.
fn oom_kills(memory_events: &str) -> u64 {
    memory_events
        .lines()
        .find_map(|line| line.strip_prefix("oom_kill "))
        .and_then(|count| count.trim().parse().ok())
        .unwrap_or(0)
}

/// Who systemd journaled an OOM kill in `unit` by, if anyone.
async fn journaled_oom(unit: &str) -> Option<OomKill> {
    let output = Command::new("journalctl")
        .args([
            "--user",
            "--quiet",
            "--no-pager",
            "--output=cat",
            "--output-fields=MESSAGE_ID",
        ])
        .arg(format!("--unit={unit}"))
        .arg(format!("MESSAGE_ID={UNIT_OOM_MESSAGE_ID}"))
        .arg(format!("MESSAGE_ID={UNIT_OOMD_MESSAGE_ID}"))
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    match tokio::time::timeout(PROBE_TIMEOUT, output).await {
        Ok(Ok(output)) if output.status.success() => {
            oom_killer(&String::from_utf8_lossy(&output.stdout))
        }
        _ => None,
    }
}

/// Who killed, from the `MESSAGE_ID`s of a unit's OOM entries, one per line; oomd when both
/// did, as it took every process.
fn oom_killer(message_ids: &str) -> Option<OomKill> {
    let ids: Vec<&str> = message_ids.lines().map(str::trim).collect();
    if ids.contains(&UNIT_OOMD_MESSAGE_ID) {
        Some(OomKill::Oomd)
    } else if ids.contains(&UNIT_OOM_MESSAGE_ID) {
        Some(OomKill::Kernel)
    } else {
        None
    }
}

/// The cgroup directory of `unit`, once systemd has created it.
async fn cgroup_of(unit: &str) -> Option<PathBuf> {
    let output = Command::new("systemctl")
        .args(["--user", "show", "--property=ControlGroup", "--value", unit])
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .ok()?;
    let path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let path = path.strip_prefix('/')?;
    let dir = PathBuf::from("/sys/fs/cgroup").join(path);
    dir.is_dir().then_some(dir)
}

#[cfg(test)]
mod tests;
