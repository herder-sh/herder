# P44 · Machine workload

The Hub's Machines list shows what each machine is doing: how busy its CPU and memory are,
how many agents work on it, and when it is overloaded. A machine's page adds its load, swap,
disk and uptime, and the sessions running there. The owner asked for it after trash-can-01
reached a load of about 50 on 24 cores and a MacBook Air filled its disk and swap, both
unnoticed until work stalled.

## Decisions

### Data

- Each daemon samples its host every **15 seconds** with the `sysinfo` crate, the same code on
  macOS and Linux: CPU share, load averages, memory, swap, the free space of the volume that
  holds its worktrees, and uptime (`HostStats`).
- The daemon sends each sample to its hub (`HostMessage::HostStats`). A hub keeps the latest
  per host **in memory**, also after the host goes offline, and passes it to clients on the
  host list they already get (`FleetHost::stats`). A hub restart forgets them; an offline
  machine then shows its last-seen time without figures until it reconnects. No store
  migration.
- The hub resends `hosts` as stats arrive, **at most once every 15 seconds**, so the list costs
  one small message per interval whatever the number of machines.
- **The host judges overload**, and sends what it found as `warnings`, so every app shows the
  same:
  - `load`: the five-minute load average is at least 1.5 × the cores (trash-can-01's 50 on 24
    cores is 2.1 ×).
  - `swap`: swap in use reaches a quarter of physical memory, or under 5% of memory is
    available while swap is in use.
  - `disk`: under 5% or under 10 GiB free on the worktree volume.
- **Agents working** is the number of the machine's sessions running a turn, which every app
  already counts from the session list. Stats carry no session data.
- A machine whose daemon predates stats, or a hub that does, sends none. Apps then show **no
  figures**, never zeros.

### Screens

The same layout on Mac, iPhone, Linux and the web. Plain numbers and at most a small native
gauge, no tinted cards, glows or card-in-card (HerderKit/DESIGN.md).

- **Machines row:** the existing name, status and route line, then one secondary line such as
  `CPU 34% · 12.1 / 32 GB · 3 agents`. An overloaded machine adds a warning sign and the
  reason (`High load`, `Low memory`, `Disk almost full`) in the warning colour.
- **Machine page, Workload section:** CPU % with a small gauge; load average (1, 5 and 15
  minutes) with the core count; memory used / total with a gauge; swap used; disk free on the
  worktree volume; uptime. The warnings show as one line at the top of the section.
- **Machine page, Agents working:** each running session with its title, project, provider and
  how long its turn has run; tapping one opens the session.
- **Offline machine:** "Last seen 2 hours ago", and its last known figures, labelled as such,
  when the hub still has them.

## Work items

| Item | Scope |
| --- | --- |
| P44.1 · [CONTRACT] | `HostStats`, `HostWarning`, `HostMessage::HostStats`, `FleetHost::stats`, FFI records |
| P44.2 · Daemon and hub | Sampling, sending to the hub, keeping and resending on the hub |
| P44.3 · Mac and iPhone | Row and Machine page in HerderKit |
| P44.4 · Linux | Row and Machine page in herder-gtk |
| P44.5 · Web | Row and Machine page in herder-web |
