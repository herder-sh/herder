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

The same layout on Mac, iPhone, Linux and the web, drawn as a well-made native app draws it
(Activity Monitor, Stats): plain words and numbers, at most two bare lines, no gauges, rings,
bar meters, tinted cards, pills, glows or card-in-card (HerderKit/DESIGN.md).

- **History:** the hub sends only the latest sample, so each app keeps the last **10 minutes**
  per machine itself (40 samples), adding each sample newer than its last. The lines start
  when the app does; with fewer than two samples a figure shows without its line.
- **Machines row:** the status dot, the name and one secondary line, the route ("Local
  network · This Mac"). An overloaded machine's line starts with the reason in the warning
  colour, as plain words (`High load`, `Low memory`, `Disk almost full`; the first when there
  are several, which the page lists all of), then " · " and the route, on one line. At the
  trailing edge, before the chevron: CPU and memory as two small lines (0–100%, 1.25 pt, the
  secondary label colour; an overloaded figure's line and number in the warning colour: CPU
  with `load`, memory with `swap`), each with "CPU 34%" / "Mem 38%" under it, then the agents
  working as a number with "agents" under it. A machine that sends no stats shows only its
  agents; none working, no count.
- **Machine page, Workload section:** the warnings as one line of the warning colour at the
  top; under "Last 10 minutes", CPU and memory as full-width lines with the value now; then
  plain rows: load average (1 · 5 · 15 minutes) with the core count, swap, disk free on the
  worktree volume and uptime, a warned-of figure in the warning colour.
- **Machine page, Agents working:** each running session with its title, project, provider and
  how long its turn has run; tapping one opens the session.
- **Offline machine:** its row says "Offline · 12m ago" and nothing more: no lines, figures or
  agents. Its page says "Last seen 12 minutes ago", and its last known figures as plain rows,
  labelled as such, when the hub still has them; no lines.

## Work items

| Item | Scope |
| --- | --- |
| P44.1 · [CONTRACT] | `HostStats`, `HostWarning`, `HostMessage::HostStats`, `FleetHost::stats`, FFI records |
| P44.2 · Daemon and hub | Sampling, sending to the hub, keeping and resending on the hub |
| P44.3 · Mac and iPhone | Row and Machine page in HerderKit |
| P44.4 · Linux | Row and Machine page in herder-gtk |
| P44.5 · Web | Row and Machine page in herder-web |
| P44.6 · Mac and iPhone | Rows with sparklines and the page's lines, kept history (#1629) |
| P44.7 · Linux | The same rows, page lines and kept history in herder-gtk |
