//! Resource usage of a host and of its sessions, so clients can show what loads a machine.
//!
//! Ephemeral, never journaled: the daemon pushes the current figures to every connection and
//! a client keeps the latest it received.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Timestamp;

/// Load and admission state of the daemon's host.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HostResources {
    /// Logical CPU cores.
    pub cpu_cores: u32,
    /// Share of all cores busy over the last sample, from 0 to 100.
    pub cpu_percent: f64,
    /// One-minute load average.
    pub load_1m: f64,
    /// Physical memory.
    pub memory_total_bytes: u64,
    /// Memory available to new work without swapping, as the kernel estimates it.
    pub memory_available_bytes: u64,
    /// Pressure stall information; absent when the kernel does not report it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressure: Option<Pressure>,
    /// Turns running on this host now.
    pub running_turns: u32,
    /// Most turns the host runs at once; further turns wait for capacity.
    pub max_turns: u32,
    /// Turns waiting for capacity, in sessions whose status is `waiting_for_capacity`.
    pub waiting_turns: u32,
    /// What keeps the host from starting another turn now; absent while it would start one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub constraint: Option<Constraint>,
}

/// Share of the last 10 seconds in which tasks stalled on a resource, each from 0 to 100.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Pressure {
    /// Some tasks waited for CPU.
    pub cpu_some: f64,
    /// Some tasks waited for memory.
    pub memory_some: f64,
    /// Every non-idle task waited for memory at once; the sign of a machine about to freeze.
    pub memory_full: f64,
    /// Some tasks waited for I/O.
    pub io_some: f64,
}

/// Why a host starts no more turns for now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Constraint {
    /// `max_turns` turns already run.
    MaxTurns,
    /// Too little memory is available.
    Memory,
    /// The load average is too high for the cores.
    Load,
    /// Tasks stall too often on CPU, memory or I/O.
    Pressure,
}

/// What one session's processes and containers use.
///
/// A session with nothing running gets one message with no processes and no containers, and
/// no more until something starts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SessionUsage {
    /// Share of the host's total CPU used by the session's processes, from 0 to 100.
    pub cpu_percent: f64,
    /// Memory used by the session's processes.
    pub memory_bytes: u64,
    /// Processes the session runs: its agent and everything the agent started.
    pub processes: u32,
    /// Docker containers started from the session's worktree.
    pub containers: Vec<Container>,
}

/// A Docker container tracked for a session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Container {
    /// Docker's container id.
    pub id: String,
    /// Container name, without Docker's leading slash.
    pub name: String,
    /// Compose project the container belongs to; absent when Compose did not start it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compose_project: Option<String>,
    /// Image the container runs, as named when it started.
    pub image: String,
    /// Lifecycle state.
    pub state: ContainerState,
}

/// Lifecycle state of a Docker container, in Docker's naming.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ContainerState {
    /// Created, never started.
    Created,
    /// Running.
    Running,
    /// Paused.
    Paused,
    /// Restarting under its restart policy.
    Restarting,
    /// Being removed.
    Removing,
    /// Stopped.
    Exited,
    /// Failed to stop or be removed cleanly.
    Dead,
}

/// A host's workload as the host last sampled it, for the hub's machine list.
///
/// Every figure is finite: JSON has no NaN or infinity, and one would make the whole message
/// unreadable. A host clamps what it measures before sending.
///
/// A host samples it every [`HostStats::INTERVAL_SECS`] seconds and sends it to its hub with
/// [`crate::HostMessage::HostStats`]; the hub passes the latest on in
/// [`crate::FleetHost::stats`]. A client shows a machine without stats, such as one whose
/// daemon predates them, with no figures rather than zeros.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HostStats {
    /// When the host sampled it.
    #[schemars(with = "crate::TimestampSchema")]
    pub sampled_at: Timestamp,
    /// Logical CPU cores.
    pub cpu_cores: u32,
    /// Share of all cores busy since the previous sample, from 0 to 100. A host sends its
    /// first stats only once it has measured CPU over an interval, so this is never a
    /// placeholder.
    pub cpu_percent: f64,
    /// One-minute load average.
    pub load_1m: f64,
    /// Five-minute load average.
    pub load_5m: f64,
    /// Fifteen-minute load average.
    pub load_15m: f64,
    /// Physical memory.
    pub memory_total_bytes: u64,
    /// Physical memory in use: the total less what is available to new work.
    pub memory_used_bytes: u64,
    /// Swap space; 0 on a host with none, or none in use yet where swap grows on demand.
    pub swap_total_bytes: u64,
    /// Swap in use.
    pub swap_used_bytes: u64,
    /// Size of the volume the host keeps its worktrees on.
    pub disk_total_bytes: u64,
    /// Space free on that volume, to the daemon's user.
    pub disk_free_bytes: u64,
    /// Seconds since the host booted.
    pub uptime_secs: u64,
    /// What overloads the host now, as the host judges it; empty while nothing does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<HostWarning>,
}

impl HostStats {
    /// How often a host samples its stats and sends them to its hub, in seconds.
    pub const INTERVAL_SECS: u64 = 15;
}

/// What overloads a host, in [`HostStats::warnings`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HostWarning {
    /// The five-minute load average is at least one and a half times the cores.
    Load,
    /// Memory is short: swap in use reaches a quarter of physical memory, or less than 5% of
    /// memory is available while swap is in use.
    Swap,
    /// The worktree volume is almost full: less than 5% or 10 GiB of it free.
    Disk,
    /// A warning newer than this build; show it as overloaded. Never sent.
    #[serde(other, skip_serializing)]
    #[schemars(skip)]
    Unknown,
}
