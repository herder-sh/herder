//! The host's workload for its hub's machine list ([`HostStats`]): sampled with `sysinfo` every
//! [`HostStats::INTERVAL_SECS`] seconds, beside the replication connection, which sends each
//! sample on ([`watch`]). The host judges what overloads it ([`warnings`]), so every app shows
//! the same.

use std::path::{Path, PathBuf};
use std::time::Duration;

use herder_protocol::{HostStats, HostWarning, Timestamp};
use sysinfo::{Disks, System};
use tokio::sync::watch;
use tokio::time::{Instant, MissedTickBehavior};
use tracing::warn;

/// How often the host samples its workload.
const INTERVAL: Duration = Duration::from_secs(HostStats::INTERVAL_SECS);

/// A volume with less free than this is almost full, whatever its size.
const DISK_LOW_BYTES: u64 = 10 * 1024 * 1024 * 1024;

/// Samples the host every [`INTERVAL`], until every receiver is gone: the latest sample, the
/// disk figures those of the volume holding `worktrees`. `None` until the first sample, which
/// comes one interval in, once CPU use has been measured over one.
pub(super) fn watch(worktrees: PathBuf) -> watch::Receiver<Option<HostStats>> {
    let (sampled, stats) = watch::channel(None);
    tokio::spawn(async move {
        // `sysinfo` reads files and asks the kernel, so it runs off the async threads.
        let started = tokio::task::spawn_blocking(move || Sampler::start(worktrees)).await;
        let mut sampler = match started {
            Ok(Ok(sampler)) => sampler,
            Ok(Err(err)) => return warn!("cannot sample the host's workload: {err}"),
            Err(err) => return warn!("cannot sample the host's workload: {err}"),
        };
        let mut tick = tokio::time::interval_at(Instant::now() + INTERVAL, INTERVAL);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                () = sampled.closed() => return,
                _ = tick.tick() => {}
            }
            let taken = tokio::task::spawn_blocking(move || {
                let stats = sampler.sample();
                (sampler, stats)
            })
            .await;
            match taken {
                Ok((kept, stats)) => {
                    sampler = kept;
                    sampled.send_replace(Some(stats));
                }
                Err(err) => return warn!("cannot sample the host's workload: {err}"),
            }
        }
    });
    stats
}

/// What samples the host, holding the CPU times of the previous sample.
struct Sampler {
    system: System,
    disks: Disks,
    worktrees: PathBuf,
}

impl Sampler {
    /// Reads the CPU times the first sample measures from.
    fn start(worktrees: PathBuf) -> Result<Self, sysinfo::Error> {
        let mut system = System::new()?;
        system.refresh_cpu_usage();
        Ok(Self {
            system,
            disks: Disks::new()?,
            worktrees,
        })
    }

    fn sample(&mut self) -> HostStats {
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        // Mounts come and go; the volume is looked up anew each time.
        self.disks.refresh(true);
        let (disk_total_bytes, disk_free_bytes) = self.volume().unwrap_or_default();
        let load = System::load_average().unwrap_or_default();
        let memory_total_bytes = self.system.total_memory();
        let memory_used_bytes = memory_total_bytes.saturating_sub(self.system.available_memory());
        judged(HostStats {
            sampled_at: Timestamp::now(),
            cpu_cores: u32::try_from(self.system.cpus().len()).unwrap_or(u32::MAX),
            cpu_percent: f64::from(self.system.global_cpu_usage()),
            load_1m: load.one,
            load_5m: load.five,
            load_15m: load.fifteen,
            memory_total_bytes,
            memory_used_bytes,
            swap_total_bytes: self.system.total_swap(),
            swap_used_bytes: self.system.used_swap(),
            disk_total_bytes,
            disk_free_bytes,
            uptime_secs: System::uptime().unwrap_or(0),
            warnings: Vec::new(),
        })
    }

    /// The size of the volume holding the worktrees and the space free on it to this user.
    fn volume(&self) -> Option<(u64, u64)> {
        let path = existing(&self.worktrees)?;
        let disk = self
            .disks
            .iter()
            .filter(|disk| path.starts_with(disk.mount_point()))
            .max_by_key(|disk| disk.mount_point().as_os_str().len())?;
        Some((disk.total_space(), disk.available_space()))
    }
}

/// `path`, or its nearest folder that exists, without symbolic links: the worktrees' folder
/// is made with the first worktree.
fn existing(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .find_map(|folder| std::fs::canonicalize(folder).ok())
}

/// `stats` with every figure finite and in range, and what overloads the host.
fn judged(mut stats: HostStats) -> HostStats {
    stats.cpu_percent = finite(stats.cpu_percent, 100.0);
    stats.load_1m = finite(stats.load_1m, f64::MAX);
    stats.load_5m = finite(stats.load_5m, f64::MAX);
    stats.load_15m = finite(stats.load_15m, f64::MAX);
    stats.warnings = warnings(&stats);
    stats
}

/// `value` between 0 and `max`; 0 for one that is not a number or infinite.
fn finite(value: f64, max: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, max)
    } else {
        0.0
    }
}

/// What overloads a host with `stats`, by the rules of [`HostWarning`].
fn warnings(stats: &HostStats) -> Vec<HostWarning> {
    let mut warnings = Vec::new();
    if stats.cpu_cores > 0 && stats.load_5m >= 1.5 * f64::from(stats.cpu_cores) {
        warnings.push(HostWarning::Load);
    }
    let memory = u128::from(stats.memory_total_bytes);
    let available = memory.saturating_sub(u128::from(stats.memory_used_bytes));
    let swap_used = u128::from(stats.swap_used_bytes);
    if swap_used > 0 && (swap_used * 4 >= memory || available * 20 < memory) {
        warnings.push(HostWarning::Swap);
    }
    let disk = u128::from(stats.disk_total_bytes);
    let free = u128::from(stats.disk_free_bytes);
    // A volume it could not read has no size, and is not full.
    if disk > 0 && (free * 20 < disk || free < u128::from(DISK_LOW_BYTES)) {
        warnings.push(HostWarning::Disk);
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    /// A host with 8 cores, 32 GiB of memory with 16 in use, no swap in use, and 400 GiB free
    /// of 1 TiB: nothing overloads it.
    fn calm() -> HostStats {
        HostStats {
            sampled_at: Timestamp::now(),
            cpu_cores: 8,
            cpu_percent: 25.0,
            load_1m: 2.0,
            load_5m: 2.0,
            load_15m: 2.0,
            memory_total_bytes: 32 * GIB,
            memory_used_bytes: 16 * GIB,
            swap_total_bytes: 4 * GIB,
            swap_used_bytes: 0,
            disk_total_bytes: 1024 * GIB,
            disk_free_bytes: 400 * GIB,
            uptime_secs: 3600,
            warnings: Vec::new(),
        }
    }

    fn warned(change: impl FnOnce(&mut HostStats)) -> Vec<HostWarning> {
        let mut stats = calm();
        change(&mut stats);
        judged(stats).warnings
    }

    #[test]
    fn a_calm_host_has_no_warnings() {
        assert_eq!(warned(|_| {}), []);
    }

    #[test]
    fn load_warns_from_one_and_a_half_times_the_cores() {
        assert_eq!(warned(|s| s.load_5m = 11.99), []);
        assert_eq!(warned(|s| s.load_5m = 12.0), [HostWarning::Load]);
        // trash-can-01: 50 on 24 cores.
        let trash_can = |s: &mut HostStats| {
            s.cpu_cores = 24;
            s.load_5m = 50.0;
        };
        assert_eq!(warned(trash_can), [HostWarning::Load]);
        // Only the five-minute average counts.
        assert_eq!(
            warned(|s| {
                s.load_1m = 100.0;
                s.load_15m = 100.0;
            }),
            []
        );
        // A host that names no cores is not judged by them.
        assert_eq!(warned(|s| s.cpu_cores = 0), []);
    }

    #[test]
    fn swap_warns_from_a_quarter_of_memory_in_use() {
        assert_eq!(warned(|s| s.swap_used_bytes = 8 * GIB - 1), []);
        assert_eq!(warned(|s| s.swap_used_bytes = 8 * GIB), [HostWarning::Swap]);
    }

    #[test]
    fn swap_warns_when_memory_runs_short_while_swap_is_in_use() {
        // Under 5% available: 1.5 GiB of 32.
        let short = |s: &mut HostStats| s.memory_used_bytes = 32 * GIB - 3 * GIB / 2;
        assert_eq!(warned(short), []);
        assert_eq!(
            warned(|s| {
                short(s);
                s.swap_used_bytes = 1;
            }),
            [HostWarning::Swap]
        );
        // 5% exactly is not short.
        let at_five_percent = |s: &mut HostStats| {
            s.memory_total_bytes = 20 * GIB;
            s.memory_used_bytes = 19 * GIB;
            s.swap_used_bytes = 1;
        };
        assert_eq!(warned(at_five_percent), []);
        // Memory reported past its total is all in use.
        assert_eq!(
            warned(|s| {
                s.memory_used_bytes = 64 * GIB;
                s.swap_used_bytes = 1;
            }),
            [HostWarning::Swap]
        );
    }

    #[test]
    fn disk_warns_under_five_percent_or_ten_gib_free() {
        // 5% of 1 TiB is 51.2 GiB.
        assert_eq!(warned(|s| s.disk_free_bytes = 52 * GIB), []);
        assert_eq!(
            warned(|s| s.disk_free_bytes = 51 * GIB),
            [HostWarning::Disk]
        );
        // 10 GiB of a small disk is more than 5%.
        let small = |s: &mut HostStats| s.disk_total_bytes = 100 * GIB;
        assert_eq!(
            warned(|s| {
                small(s);
                s.disk_free_bytes = 10 * GIB;
            }),
            []
        );
        assert_eq!(
            warned(|s| {
                small(s);
                s.disk_free_bytes = 10 * GIB - 1;
            }),
            [HostWarning::Disk]
        );
        // A volume it could not read is not full.
        assert_eq!(
            warned(|s| {
                s.disk_total_bytes = 0;
                s.disk_free_bytes = 0;
            }),
            []
        );
    }

    #[test]
    fn every_warning_at_once_comes_in_order() {
        let overloaded = warned(|s| {
            s.load_5m = 100.0;
            s.swap_used_bytes = 16 * GIB;
            s.disk_free_bytes = GIB;
        });
        assert_eq!(
            overloaded,
            [HostWarning::Load, HostWarning::Swap, HostWarning::Disk]
        );
    }

    #[test]
    fn figures_that_are_not_finite_or_out_of_range_are_made_so() {
        for odd in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let stats = judged(HostStats {
                cpu_percent: odd,
                load_1m: odd,
                load_5m: odd,
                load_15m: odd,
                ..calm()
            });
            let figures = [
                stats.cpu_percent,
                stats.load_1m,
                stats.load_5m,
                stats.load_15m,
            ];
            assert_eq!(figures, [0.0; 4], "{odd}");
            assert_eq!(stats.warnings, [], "{odd}");
            serde_json::to_string(&stats).expect("JSON has no NaN or infinity");
        }
        let stats = judged(HostStats {
            cpu_percent: 100.4,
            load_5m: -1.0,
            ..calm()
        });
        assert_eq!((stats.cpu_percent, stats.load_5m), (100.0, 0.0));
        let busy = judged(HostStats {
            load_5m: f64::MAX,
            ..calm()
        });
        assert_eq!(busy.warnings, [HostWarning::Load]);
    }

    /// The real host, as the daemon samples it: every figure there, and in range.
    #[test]
    fn this_host_is_sampled_with_its_worktree_volume() {
        let tmp = tempfile::tempdir().unwrap();
        // The worktrees' folder is made with the first worktree: its parent's volume counts.
        let mut sampler = Sampler::start(tmp.path().join("worktrees")).unwrap();
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
        let stats = sampler.sample();
        assert!(stats.cpu_cores > 0, "{stats:?}");
        assert!((0.0..=100.0).contains(&stats.cpu_percent), "{stats:?}");
        assert!(stats.load_5m >= 0.0, "{stats:?}");
        assert!(stats.memory_total_bytes > 0, "{stats:?}");
        assert!(
            stats.memory_used_bytes <= stats.memory_total_bytes,
            "{stats:?}"
        );
        assert!(stats.disk_total_bytes > 0, "{stats:?}");
        assert!(stats.disk_free_bytes <= stats.disk_total_bytes, "{stats:?}");
        assert!(stats.uptime_secs > 0, "{stats:?}");
    }

    /// The first sample comes once CPU use was measured over an interval, never at once.
    #[tokio::test(start_paused = true)]
    async fn the_first_sample_comes_one_interval_in() {
        let tmp = tempfile::tempdir().unwrap();
        let mut stats = watch(tmp.path().to_owned());
        assert!(stats.borrow().is_none());
        let started = Instant::now();
        stats.changed().await.unwrap();
        assert!(started.elapsed() >= INTERVAL, "{:?}", started.elapsed());
        assert!(stats.borrow_and_update().is_some());
        stats.changed().await.unwrap();
        assert!(started.elapsed() >= 2 * INTERVAL, "{:?}", started.elapsed());
    }
}
