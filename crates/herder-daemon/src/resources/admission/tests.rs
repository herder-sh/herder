use std::sync::Arc;
use std::time::Duration;

use herder_protocol::{Role, ServerMessage};

use super::*;
use crate::fanout::Outbox;
use crate::resources::ResourcesConfig;

const GIB: u64 = 1024 * 1024 * 1024;

/// A host whose readings the test sets.
#[derive(Clone)]
struct Fake(Arc<Mutex<Option<Reading>>>);

impl Fake {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(Some(roomy()))))
    }

    fn set(&self, reading: Option<Reading>) {
        *self.0.lock().unwrap() = reading;
    }
}

impl ReadHost for Fake {
    fn read(&self) -> anyhow::Result<Reading> {
        self.0
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| anyhow::anyhow!("unreadable"))
    }
}

fn roomy() -> Reading {
    Reading {
        memory_total: 16 * GIB,
        memory_available: 8 * GIB,
        load_1m: 1.0,
        cpu_percent: 25.0,
        pressure: Some(Pressure {
            cpu_some: 1.0,
            memory_some: 0.0,
            memory_full: 0.0,
            io_some: 0.0,
        }),
    }
}

fn budget(max_turns: u32) -> Budget {
    Budget {
        cores: 4,
        max_turns,
        min_memory_available: 2 * GIB,
        max_memory_pressure: 20.0,
        max_load: 4.0,
    }
}

fn admission(max_turns: u32) -> (Admission, Fake) {
    let host = Fake::new();
    (
        Admission::new(budget(max_turns), Box::new(host.clone())),
        host,
    )
}

/// A session of its own for each turn.
fn turn() -> SessionId {
    SessionId::new(ulid::Ulid::generate().to_string())
}

fn admitted(ticket: Ticket) -> Permit {
    match ticket {
        Ticket::Admitted(permit) => permit,
        Ticket::Waiting(_) => panic!("expected the turn to be admitted"),
    }
}

fn waiting(ticket: Ticket) -> oneshot::Receiver<Permit> {
    match ticket {
        Ticket::Waiting(waiting) => waiting,
        Ticket::Admitted(_) => panic!("expected the turn to wait"),
    }
}

#[test]
fn the_default_budget_is_a_quarter_of_the_cores_and_2_gib() {
    let config = ResourcesConfig::default();
    assert_eq!(config.budget(12).max_turns, 3);
    assert_eq!(config.budget(2).max_turns, 1);
    let budget = config.budget(12);
    assert_eq!(budget.min_memory_available, 2 * GIB);
    assert_eq!(budget.max_memory_pressure, 20.0);
    assert_eq!(budget.max_load, 12.0);
    let config = ResourcesConfig {
        max_turns: Some(5),
        ..ResourcesConfig::default()
    };
    assert_eq!(config.budget(12).max_turns, 5);
    let config = ResourcesConfig {
        max_load_percent: 150,
        ..ResourcesConfig::default()
    };
    assert_eq!(config.budget(12).max_load, 18.0);
}

#[test]
fn the_first_failing_check_is_the_constraint() {
    let budget = budget(2);
    let reading = roomy();
    assert_eq!(budget.constraint(1, Some(&reading)), None);
    assert_eq!(
        budget.constraint(2, Some(&reading)),
        Some(Constraint::MaxTurns)
    );
    let low = Reading {
        memory_available: 2 * GIB - 1,
        load_1m: 9.0,
        ..roomy()
    };
    assert_eq!(budget.constraint(0, Some(&low)), Some(Constraint::Memory));
    let loaded = Reading {
        load_1m: 4.0,
        ..roomy()
    };
    assert_eq!(budget.constraint(0, Some(&loaded)), Some(Constraint::Load));
    let mut stalling = roomy();
    stalling.pressure.as_mut().unwrap().memory_some = 20.0;
    assert_eq!(
        budget.constraint(0, Some(&stalling)),
        Some(Constraint::Pressure)
    );
    // Without PSI, pressure is not checked; without a reading, only the turn limit is.
    let no_psi = Reading {
        pressure: None,
        ..roomy()
    };
    assert_eq!(budget.constraint(0, Some(&no_psi)), None);
    assert_eq!(budget.constraint(1, None), None);
    assert_eq!(budget.constraint(2, None), Some(Constraint::MaxTurns));
}

#[test]
fn waiting_turns_are_admitted_in_order_as_running_ones_end() {
    let (admission, _) = admission(1);
    let first = admitted(admission.request(&turn()));
    let mut second = waiting(admission.request(&turn()));
    let mut third = waiting(admission.request(&turn()));
    assert_eq!(admission.resources().constraint, Some(Constraint::MaxTurns));
    assert_eq!(admission.resources().waiting_turns, 2);

    drop(first);
    let second = second
        .try_recv()
        .expect("the oldest waiting turn goes first");
    assert!(third.try_recv().is_err());
    assert_eq!(admission.resources().running_turns, 1);
    drop(second);
    let third = third.try_recv().unwrap();
    drop(third);
    assert_eq!(admission.resources().running_turns, 0);
    assert_eq!(admission.resources().constraint, None);
}

#[test]
fn a_turn_never_overtakes_a_waiting_one() {
    let (admission, host) = admission(1);
    host.set(Some(Reading {
        memory_available: GIB,
        ..roomy()
    }));
    let mut first = waiting(admission.request(&turn()));
    // The host has room again before a recheck admitted the earlier turn: it still goes first.
    host.set(Some(roomy()));
    let mut second = waiting(admission.request(&turn()));
    let first = first.try_recv().unwrap();
    assert!(second.try_recv().is_err());
    drop(first);
    assert!(second.try_recv().is_ok());
}

#[test]
fn memory_short_turns_wait_until_a_recheck_finds_room() {
    let (admission, host) = admission(4);
    host.set(Some(Reading {
        memory_available: GIB,
        ..roomy()
    }));
    let mut turn = waiting(admission.request(&turn()));
    admission.recheck();
    assert!(turn.try_recv().is_err());
    assert_eq!(admission.resources().constraint, Some(Constraint::Memory));

    host.set(Some(roomy()));
    admission.recheck();
    let _permit = turn.try_recv().unwrap();
    assert_eq!(admission.resources().running_turns, 1);
}

#[test]
fn a_parked_turn_lends_its_slot_and_takes_it_back_ahead_of_the_line() {
    let (admission, _) = admission(1);
    let primary = turn();
    let permit = admitted(admission.request(&primary));
    let mut child = waiting(admission.request(&turn()));
    let parked = admission.park(&primary).unwrap();
    let child = child
        .try_recv()
        .expect("the parked slot goes to the waiting turn");
    let mut later = waiting(admission.request(&turn()));

    // Back from its tool call, the primary runs at once, one over the limit for now.
    drop(parked);
    assert_eq!(admission.resources().running_turns, 2);
    drop(child);
    assert!(
        later.try_recv().is_err(),
        "the primary still fills the limit"
    );
    drop(permit);
    let _later = later.try_recv().unwrap();
    assert_eq!(admission.resources().running_turns, 1);
}

#[test]
fn a_turn_that_ends_while_parked_takes_nothing_back() {
    let (admission, _) = admission(1);
    let primary = turn();
    let permit = admitted(admission.request(&primary));
    let first = admission.park(&primary).unwrap();
    let second = admission.park(&primary).unwrap();
    drop(first);
    assert_eq!(
        admission.resources().running_turns,
        0,
        "one call still parks it"
    );
    drop(permit);
    drop(second);
    assert_eq!(admission.resources().running_turns, 0);
    assert!(admission.park(&primary).is_none(), "it holds no slot");
}

#[test]
fn the_host_constraint_ignores_the_turn_limit() {
    let (admission, host) = admission(1);
    let _permit = admitted(admission.request(&turn()));
    assert_eq!(admission.resources().constraint, Some(Constraint::MaxTurns));
    assert_eq!(admission.host_constraint(), None);
    host.set(Some(Reading {
        memory_available: GIB,
        ..roomy()
    }));
    assert_eq!(admission.host_constraint(), Some(Constraint::Memory));
}

#[test]
fn a_turn_given_up_while_waiting_takes_no_slot() {
    let (admission, _) = admission(1);
    let first = admitted(admission.request(&turn()));
    let gone = waiting(admission.request(&turn()));
    let mut next = waiting(admission.request(&turn()));
    drop(gone);
    assert_eq!(admission.resources().waiting_turns, 1);
    drop(first);
    let _next = next.try_recv().unwrap();
    assert_eq!(admission.resources().running_turns, 1);
}

#[test]
fn an_unreadable_host_admits_by_the_turn_limit_only() {
    let (admission, host) = admission(1);
    host.set(None);
    let _permit = admitted(admission.request(&turn()));
    assert_eq!(admission.resources().constraint, Some(Constraint::MaxTurns));
}

#[test]
fn host_resources_are_published_when_they_change() {
    let (admission, host) = admission(1);
    let fanout = Fanout::default();
    let client = Arc::new(Outbox::default());
    fanout.connect(&client, Role::Member);
    let published = || std::iter::from_fn(|| client.pop()).collect::<Vec<_>>();

    admission.publish(&fanout);
    let [ServerMessage::HostResources(first)] = <[_; 1]>::try_from(published()).unwrap() else {
        panic!("expected host resources");
    };
    assert_eq!(
        first,
        HostResources {
            cpu_cores: 4,
            cpu_percent: 25.0,
            load_1m: 1.0,
            memory_total_bytes: 16 * GIB,
            memory_available_bytes: 8 * GIB,
            pressure: roomy().pressure,
            running_turns: 0,
            max_turns: 1,
            waiting_turns: 0,
            constraint: None,
        }
    );
    admission.publish(&fanout);
    assert!(published().is_empty(), "nothing changed");

    let _permit = admitted(admission.request(&turn()));
    host.set(Some(Reading {
        memory_available: GIB,
        ..roomy()
    }));
    let _waiting = waiting(admission.request(&turn()));
    admission.publish(&fanout);
    let [ServerMessage::HostResources(busy)] = <[_; 1]>::try_from(published()).unwrap() else {
        panic!("expected host resources");
    };
    assert_eq!(busy.running_turns, 1);
    assert_eq!(busy.waiting_turns, 1);
    assert_eq!(busy.constraint, Some(Constraint::MaxTurns));
}

#[test]
fn a_new_turn_limit_applies_at_once_and_never_stops_a_running_turn() {
    let (admission, _host) = admission(1);
    let first = admitted(admission.request(&turn()));
    let mut second = waiting(admission.request(&turn()));
    let mut third = waiting(admission.request(&turn()));

    admission.set_max_turns(2);
    let second = second
        .try_recv()
        .expect("the raised limit admits the next turn");
    assert!(
        third.try_recv().is_err(),
        "the limit has room for one more only"
    );

    admission.set_max_turns(1);
    let resources = admission.resources();
    assert_eq!(
        (resources.running_turns, resources.max_turns),
        (2, 1),
        "both turns run on"
    );
    drop(first);
    assert!(third.try_recv().is_err(), "one turn runs, the new limit");
    drop(second);
    third.try_recv().expect("admitted once under the limit");
}

#[tokio::test]
async fn a_new_turn_limit_is_published_at_once() {
    let (admission, _host) = admission(1);
    let admission = Arc::new(admission);
    let fanout = Arc::new(Fanout::default());
    let client = Arc::new(Outbox::default());
    fanout.connect(&client, Role::Member);
    let shutdown = CancellationToken::new();
    let run = tokio::spawn({
        let (admission, fanout, shutdown) = (admission.clone(), fanout.clone(), shutdown.clone());
        async move { admission.run(&fanout, shutdown).await }
    });
    let next = || async {
        tokio::time::timeout(RECHECK_INTERVAL / 2, async {
            loop {
                if let Some(ServerMessage::HostResources(resources)) = client.pop() {
                    return resources;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("published before the next tick")
    };
    assert_eq!(next().await.max_turns, 1);
    admission.set_max_turns(3);
    assert_eq!(next().await.max_turns, 3);
    shutdown.cancel();
    run.await.unwrap();
}

#[test]
fn proc_files_are_parsed() {
    assert_eq!(load("3.52 2.10 1.00 2/1234 5678\n"), Some(3.52));
    assert_eq!(load(""), None);

    let stat = "cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1 2 3 4 5 6 7 8 0 0\n";
    assert_eq!(cpu_times(stat), Some((150, 1000)));
    assert_eq!(cpu_times("intr 1\n"), None);
    assert_eq!(cpu_percent((150, 1000), (250, 1200)), 50.0);
    assert_eq!(cpu_percent((150, 1000), (150, 1000)), 0.0);

    let memory = "some avg10=12.34 avg60=1.00 avg300=0.50 total=1234\n\
                  full avg10=5.60 avg60=0.10 avg300=0.00 total=99\n";
    assert_eq!(avg10(memory, "some"), Some(12.34));
    assert_eq!(avg10(memory, "full"), Some(5.6));
    assert_eq!(avg10("some avg10=0.00\n", "full"), None);
}

#[test]
#[cfg(target_os = "linux")]
fn this_host_reads_from_proc() {
    let host = ProcHost::default();
    let reading = host.read().unwrap();
    assert!(reading.memory_total > 0);
    assert!(reading.memory_available <= reading.memory_total);
    assert!(reading.load_1m >= 0.0);
    assert_eq!(reading.cpu_percent, 0.0, "a first reading has no window");
    let pressure = std::path::Path::new("/proc/pressure/memory").exists();
    assert_eq!(reading.pressure.is_some(), pressure);
}

#[test]
fn sysinfo_reads_this_host_without_pressure() {
    let host = SysinfoHost::default();
    let first = host.read().unwrap();
    assert!(first.memory_total > 0);
    assert!(first.memory_available > 0, "some memory is always free");
    assert!(first.memory_available <= first.memory_total);
    assert!(first.load_1m.is_finite() && first.load_1m >= 0.0);
    assert_eq!(first.cpu_percent, 0.0, "a first reading has no window");
    assert_eq!(first.pressure, None);

    std::thread::sleep(CPU_WINDOW.max(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL));
    let second = host.read().unwrap();
    assert!((0.0..=100.0).contains(&second.cpu_percent));
    assert_eq!(second.memory_total, first.memory_total);
}

#[test]
fn this_host_reads_where_it_runs() {
    let reading = this_host().read().unwrap();
    assert!(reading.memory_total > 0);
    assert!(reading.memory_available <= reading.memory_total);
}

#[test]
fn cpu_share_is_a_percent_in_tenths() {
    assert_eq!(cpu_share(0.0), 0.0);
    assert_eq!(cpu_share(37.26), 37.3);
    assert_eq!(cpu_share(100.0), 100.0);
    assert_eq!(cpu_share(130.0), 100.0, "never more than every core");
    assert_eq!(cpu_share(-1.0), 0.0);
    assert_eq!(cpu_share(f32::NAN), 0.0);
}

#[tokio::test]
async fn a_hold_starts_no_turn_and_sees_the_running_ones_end() {
    let (admission, _host) = admission(4);
    let running = admitted(admission.request(&turn()));
    let parked_turn = turn();
    let parked = admitted(admission.request(&parked_turn));
    let _call = admission.park(&parked_turn).unwrap();

    let hold = admission.hold();
    let mut held = waiting(admission.request(&turn()));
    assert_eq!(hold.turns(), 2, "a parked turn still runs");

    let mut seen = Vec::new();
    let ends = async {
        tokio::task::yield_now().await;
        drop(running);
        tokio::task::yield_now().await;
        drop(parked);
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(hold.idle(|turns| seen.push(turns)), ends)
    })
    .await
    .expect("idle once both turns ended");
    assert_eq!(seen, [2, 1]);
    assert!(held.try_recv().is_err(), "no turn starts while held");

    drop(hold);
    held.try_recv()
        .expect("the held turn starts once the hold drops");
}

#[tokio::test]
async fn a_hold_counts_a_personal_agents_turn_that_starts_meanwhile() {
    let (admission, _host) = admission(4);
    let running = admitted(admission.request(&turn()));
    let hold = admission.hold();

    let (told, mut seen) = tokio::sync::mpsc::unbounded_channel();
    let turns = async {
        assert_eq!(seen.recv().await, Some(1));
        let agent = admitted(admission.admit_now(&turn()));
        assert_eq!(seen.recv().await, Some(2), "its turn counts at once");
        drop(running);
        assert_eq!(seen.recv().await, Some(1));
        drop(agent);
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(hold.idle(|turns| told.send(turns).unwrap()), turns)
    })
    .await
    .expect("idle once both turns ended");
}

#[test]
fn a_personal_agents_turn_starts_whatever_the_host_says() {
    let (admission, host) = admission(1);
    let other = admitted(admission.request(&turn()));
    let mut line = waiting(admission.request(&turn()));
    host.set(Some(Reading {
        memory_available: 0,
        ..roomy()
    }));
    let hold = admission.hold();

    let agent = admitted(admission.admit_now(&turn()));
    assert_eq!(admission.resources().running_turns, 2);
    assert_eq!(hold.turns(), 2, "an update waits for it too");
    assert!(line.try_recv().is_err(), "it lets nobody else through");

    drop(hold);
    host.set(Some(roomy()));
    drop(other);
    assert!(line.try_recv().is_err(), "it takes up a slot while it runs");
    drop(agent);
    assert!(line.try_recv().is_ok());
}

#[test]
fn a_closed_hold_lets_no_agent_start_and_waits_for_one_that_runs() {
    let (admission, _) = admission(1);
    let hold = admission.hold();
    let agent = admitted(admission.admit_now(&turn()));
    assert!(!hold.close(true), "its turn still runs");
    drop(agent);
    assert!(hold.close(true));
    let mut held = waiting(admission.admit_now(&turn()));
    admission.recheck();
    assert!(held.try_recv().is_err());
}

#[test]
fn a_call_that_outlives_its_turn_takes_no_slot_from_the_next() {
    let (admission, _) = admission(1);
    let agent = turn();
    let first = admitted(admission.request(&agent));
    let call = admission.park(&agent).unwrap();
    drop(first);
    let second = admitted(admission.request(&agent));
    drop(call);
    assert_eq!(admission.resources().running_turns, 1);
    drop(second);
    assert_eq!(admission.resources().running_turns, 0);
}
