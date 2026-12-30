//! A machine's page (`MachinePage`), under its sessions: its workload and the agents working
//! there, its herder version and Update, how this browser reaches it, its round trips, how
//! many turns it runs at once, its public addresses and its hub work. What an owner changes
//! is the owner's alone: a member sees it read-only, and the machine refuses it anyway.

use std::collections::HashMap;

use herder_client_core::{Client, ConnectionState, Error, Machine};
use herder_protocol::{
    CommandBody, CommandResult, HostId, HostWarning, HubWorkSettings, MAX_TURNS_LIMIT, Role,
    Timestamp, UpdateWhen,
};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::app::Ctx;
use crate::machine::{self, Answer, MODES, UpdateJob, UpdateProgress};
use crate::passkey::Passkeys;
use crate::session_view::Opened;
use crate::workload::{self, History};

/// What a machine said when asked, or why it did not.
#[derive(Clone, Debug, PartialEq)]
enum Asked<T> {
    Asking,
    Answered(T),
    Failed(String),
}

/// How many round trips the bars show.
const TRIPS: usize = 40;

/// The herder updates this browser started, by machine: kept by the app, so that one outlives
/// the page that started it and the restart it ends with, which redraws that page.
#[derive(Clone, Copy)]
pub struct HerderUpdates {
    jobs: RwSignal<HashMap<HostId, UpdateJob>>,
    client: StoredValue<Client, LocalStorage>,
    /// What confirms an update with a passkey first.
    passkeys: StoredValue<Passkeys, LocalStorage>,
}

impl HerderUpdates {
    pub fn new(client: Client, passkeys: Passkeys) -> Self {
        Self {
            jobs: RwSignal::new(HashMap::new()),
            client: StoredValue::new_local(client),
            passkeys: StoredValue::new_local(passkeys),
        }
    }

    /// Asks `machine` to update its herder, restarting `when` asked, once a passkey confirms it.
    pub fn start(&self, machine: &Machine, when: UpdateWhen) {
        let host_id = machine.host_id.clone();
        self.jobs
            .update(|jobs| drop(jobs.insert(host_id.clone(), UpdateJob::new(machine))));
        let (jobs, client, passkeys) = (
            self.jobs,
            self.client.get_value(),
            self.passkeys.get_value(),
        );
        spawn_local(async move {
            let confirmed = crate::fleet_people::confirm(&client, &passkeys, &host_id).await;
            let answer = match confirmed {
                Err(message) => Answer::Refused(message),
                Ok(()) => match client
                    .send(host_id.clone(), CommandBody::UpdateDaemon { when })
                    .await
                {
                    Ok(_) => Answer::Accepted,
                    // Refused, or never sent: nothing changed.
                    Err(
                        err @ (Error::Rejected { .. }
                        | Error::Demo
                        | Error::Local { .. }
                        | Error::UnknownMachine { .. }),
                    ) => Answer::Refused(err.to_string()),
                    Err(err) => Answer::Unanswered(err.to_string()),
                },
            };
            jobs.try_update(|jobs| {
                if let Some(job) = jobs.get_mut(&host_id) {
                    job.answer = answer;
                }
            });
        });
    }

    /// Keeps the stage each machine of `machines` reports, which it forgets as it restarts.
    pub fn record(&self, machines: &[Machine]) {
        self.jobs.try_update(|jobs| {
            for machine in machines {
                if let Some(job) = jobs.get_mut(&machine.host_id) {
                    job.record(machine);
                }
            }
        });
    }

    /// Where the update this browser started on `machine` stands; `None` before one.
    pub fn progress(&self, machine: &Machine) -> Option<UpdateProgress> {
        self.jobs.with(|jobs| {
            jobs.get(&machine.host_id)
                .map(|job| machine::update_progress(job, machine))
        })
    }
}

/// The machine `host_id` as the client last listed it, while this browser is signed in to it.
pub fn watch(ctx: &Ctx, host_id: HostId) -> Memo<Option<Machine>> {
    let machines = ctx.machines;
    Memo::new(move |_| {
        machines.with(|machines| machines.iter().find(|m| m.host_id == host_id).cloned())
    })
}

/// A machine's page: its sections, each a card. A machine this browser reaches only through
/// its hub has none: it is not signed in there.
// screen: machine-page
#[component]
pub fn MachinePage(ctx: Ctx, host_id: HostId, open: Callback<Opened>) -> impl IntoView {
    let machine = watch(&ctx, host_id.clone());
    // What decides the sections, so that a round trip redraws none of them.
    let shape = Memo::new(move |_| {
        machine.with(|m| {
            m.as_ref().map(|m| {
                (
                    !m.hosts.is_empty(),
                    m.role == Some(Role::Owner),
                    m.connection == ConnectionState::Connected,
                )
            })
        })
    });
    move || {
        shape.get().map(|(hub, owner, connected)| {
            let (ctx, host_id) = (ctx.clone(), host_id.clone());
            let turns = (!hub).then(|| view! { <TurnLimit ctx=ctx.clone() machine=machine /> });
            // A machine says its settings and hub work to its owners only.
            let public = (owner && connected)
                .then(|| view! { <PublicAddresses ctx=ctx.clone() host_id=host_id.clone() /> });
            let hub_work = (owner && connected && !hub)
                .then(|| view! { <HubWork ctx=ctx.clone() host_id=host_id.clone() /> });
            let member = (!owner).then(|| {
                view! {
                    <p class="footnote">"You’re a member here: its owners change its settings."</p>
                }
            });
            view! {
                <div class="machine-page" data-host=host_id.to_string()>
                    {(!hub).then(|| view! {
                        <Workload ctx=ctx.clone() host_id=host_id.clone() />
                        <AgentsWorking machine=machine open=open />
                    })}
                    <HerderUpdate ctx=ctx.clone() machine=machine />
                    <ConnectionCard ctx=ctx.clone() machine=machine />
                    <LinkQuality machine=machine />
                    {turns}
                    {public}
                    {hub_work}
                    {member}
                </div>
            }
        })
    }
}

/// The machine's workload as its hub last heard it: why it is overloaded in a line of the
/// warning colour, then CPU and memory over the last ten minutes as two lines, then load
/// average with its cores, swap, free disk on its worktree volume and uptime as plain rows.
/// For a machine its hub no longer hears from, when it was last seen and the figures it last
/// sent, titled as last known, without the lines. A machine whose hub sends no stats shows no
/// figures.
// screen: machine-workload
#[component]
fn Workload(ctx: Ctx, host_id: HostId) -> impl IntoView {
    let machines = ctx.machines;
    let workloads = ctx.workloads;
    let heard = {
        let host_id = host_id.clone();
        Memo::new(move |_| {
            machines.with(|machines| {
                let connected = machines
                    .iter()
                    .any(|m| m.host_id == host_id && m.connection == ConnectionState::Connected);
                (connected, workload::heard(machines, &host_id))
            })
        })
    };
    let history =
        Memo::new(move |_| workloads.with(|w| w.get(&host_id).cloned().unwrap_or_default()));
    move || {
        let (connected, heard) = heard.get();
        let heard = heard?;
        // This browser's own connection is news its hub may not have yet.
        let online = connected || heard.online;
        if online && heard.stats.is_none() {
            return None;
        }
        // Figures a hub no longer hears are its last known ones.
        let live = heard.online;
        let seen = (!online).then(|| {
            row(
                "Last seen",
                workload::seen(heard.last_seen, Timestamp::now()),
                None,
                false,
            )
        });
        let warning = heard
            .stats
            .as_ref()
            .and_then(workload::warnings)
            .map(|warning| {
                view! { <p class="workload-warning" role="status">{warning}</p> }
            });
        let trends = heard.stats.as_ref().filter(|_| live).map(|stats| {
            let memory = (stats.memory_total_bytes > 0).then(|| {
                view! {
                    <Trend label="Memory" value=workload::memory_share(stats)
                        warns=stats.warnings.contains(&HostWarning::Swap)
                        points=Signal::derive(move || history.with(History::memory)) />
                }
            });
            view! {
                <p class="caption secondary-text trends-title">"Last 10 minutes"</p>
                <div class="card trends">
                    <Trend label="CPU" value=workload::percent(stats.cpu_percent)
                        warns=stats.warnings.contains(&HostWarning::Load)
                        points=Signal::derive(move || history.with(History::cpu)) />
                    {memory}
                </div>
            }
        });
        let figures = heard.stats.as_ref().map(|stats| {
            let known = (!live).then(|| {
                let memory = (stats.memory_total_bytes > 0)
                    .then(|| row("Memory", workload::memory_share(stats), None, false));
                view! {
                    {row("CPU", workload::percent(stats.cpu_percent), None, false)}
                    {memory}
                }
            });
            view! {
                {known}
                {row("Load average", workload::load(stats), Some(workload::cores(stats.cpu_cores)),
                    stats.warnings.contains(&HostWarning::Load))}
                {row("Swap", workload::swap(stats), None, false)}
                {row("Disk", workload::disk(stats), None, stats.warnings.contains(&HostWarning::Disk))}
                {row("Uptime", workload::uptime(stats.uptime_secs), None, false)}
            }
        });
        let title = if live {
            "Workload"
        } else {
            "Last known workload"
        };
        Some(view! {
            <section class="page-section workload">
                <h2 class="section-heading">{title}</h2>
                {warning}
                {trends}
                <div class="card padded">
                    <div class="kv">
                        {seen}
                        {figures}
                    </div>
                </div>
            </section>
        })
    }
}

/// A figure as a plain row: its name, and the value with its detail, the value in the warning
/// colour while the host warns of it.
fn row(label: &'static str, value: String, detail: Option<String>, warns: bool) -> impl IntoView {
    view! {
        <div class="kv-row">
            <span class="kv-label secondary-text">{label}</span>
            <span class="kv-value">
                <span>
                    <span class:warns=warns>{value}</span>
                    {detail.map(|d| view! { <span class="secondary-text">{format!(" · {d}")}</span> })}
                </span>
            </span>
        </div>
    }
}

/// A share over the last ten minutes: its name and the value now over a full-width line, both
/// in the warning colour while the host warns of it. Only the value until two samples have
/// come in.
#[component]
fn Trend(
    label: &'static str,
    value: String,
    warns: bool,
    points: Signal<Vec<(Timestamp, f64)>>,
) -> impl IntoView {
    // Drawn in a box this wide and stretched to the card's width; the stroke keeps its width.
    const WIDTH: f64 = 1000.0;
    const HEIGHT: f64 = 32.0;
    let path = move || {
        points
            .with(|points| workload::sparkline(points, History::WIDTH, History::GAP, WIDTH, HEIGHT))
    };
    let drawn = move || points.with(|points| points.len() >= 2);
    view! {
        <div class=if warns { "trend warns" } else { "trend" } data-trend=label>
            <div class="trend-head">
                <span>{label}</span>
                <span class="trend-value">{value}</span>
            </div>
            <Show when=drawn>
                <svg class="sparkline" viewBox=format!("0 0 {WIDTH} {HEIGHT}") preserveAspectRatio="none" aria-hidden="true">
                    <path d=path vector-effect="non-scaling-stroke"></path>
                </svg>
            </Show>
        </div>
    }
}

/// The sessions running on the machine now, each with its title, project, provider and how
/// long since it started; one opens its session. While this browser does not reach the
/// machine its list is stale, so there is none.
// screen: machine-agents
#[component]
fn AgentsWorking(machine: Memo<Option<Machine>>, open: Callback<Opened>) -> impl IntoView {
    let working = Memo::new(move |_| {
        machine.with(|m| {
            m.as_ref()
                .filter(|m| m.connection == ConnectionState::Connected)
                .map(workload::working)
        })
    });
    move || {
        let working = working.get()?;
        let now = Timestamp::now();
        let rows = if working.is_empty() {
            view! { <li class="session secondary-text">"None running now"</li> }.into_any()
        } else {
            working
                .into_iter()
                .map(|one| {
                    let line = one.line(now);
                    let opened = Opened {
                        via: one.row.via.clone(),
                        session_id: one.head.session_id.clone(),
                    };
                    view! {
                        <li class="session" data-session=one.row.id.clone()>
                            <button class="task-row" on:click=move |_| open.run(opened.clone())>
                                <span class="glyph running" aria-hidden="true"></span>
                                <span class="task-text">
                                    <span class="session-title">{one.row.title.clone()}</span>
                                    <span class="task-line secondary-text">{line}</span>
                                </span>
                                <span class="chevron" aria-hidden="true">"›"</span>
                            </button>
                        </li>
                    }
                })
                .collect_view()
                .into_any()
        };
        Some(view! {
            <section class="page-section agents-working">
                <h2 class="section-heading">"Agents working"</h2>
                <ul class="sessions card">{rows}</ul>
            </section>
        })
    }
}

/// A section of the page: a heading, a caption, and its card.
#[component]
fn Section(
    title: &'static str,
    #[prop(optional)] caption: Option<&'static str>,
    #[prop(optional)] class: &'static str,
    children: Children,
) -> impl IntoView {
    view! {
        <section class=format!("page-section {class}")>
            <h2 class="section-heading">{title}</h2>
            {caption.map(|caption| view! { <p class="caption secondary-text">{caption}</p> })}
            <div class="card padded">{children()}</div>
        </section>
    }
}

/// The machine's herder version; for its owners, whether a newer one is out and Update: the
/// latest release, then a restart, which the card follows until the machine is back on the new
/// version. With turns running it asks first: when idle, or now, which ends them. A machine
/// too old to update from here gets the command to run there once. A member sees the version
/// alone.
// screen: herder-update
#[component]
fn HerderUpdate(ctx: Ctx, machine: Memo<Option<Machine>>) -> impl IntoView {
    let asking = RwSignal::new(false);
    let updates = ctx.updates;
    let update = Callback::new(move |when: UpdateWhen| {
        asking.set(false);
        machine.with_untracked(|m| {
            if let Some(m) = m {
                updates.start(m, when);
            }
        });
    });
    let machines = ctx.machines;
    let shown = Memo::new(move |_| {
        let newest = machines.with(|all| crate::hub::newest_herder(all, Some(crate::hub::RELEASE)));
        machine.with(|m| {
            m.as_ref().map(|m| {
                let owner = m.role == Some(Role::Owner);
                (
                    m.name.clone(),
                    m.herder_version.clone(),
                    newest,
                    owner.then(|| updates.progress(m)).flatten(),
                    m.resources.as_ref().map_or(0, |r| r.running_turns),
                    owner,
                    m.connection == ConnectionState::Connected,
                )
            })
        })
    });
    let body = move || {
        let (name, version, newest, progress, running, owner, connected) = shown.get()?;
        let underway = progress.as_ref().is_some_and(|p| !p.finished());
        let behind = match (&version, &newest) {
            (Some(version), Some(newest)) => crate::hub::is_newer(newest, version),
            _ => false,
        };
        let action = match &version {
            _ if !owner => ().into_any(),
            None => view! {
                <p class="secondary-text">
                    "Run " <code>"herder update"</code> {format!(" on {name} once to update herder there; after that it updates from here.")}
                </p>
            }
            .into_any(),
            Some(_) => view! {
                <button
                    class=if behind && !underway { "primary" } else { "secondary" }
                    data-action="update"
                    disabled=underway || !connected
                    on:click=move |_| if running == 0 { update.run(UpdateWhen::Idle) } else { asking.set(true) }
                >
                    {if underway { "Updating…" } else { "Update" }}
                </button>
            }
            .into_any(),
        };
        let available = (owner && behind && !underway)
            .then(|| newest.map(|newest| view! { <p class="secondary-text" data-update-available="">{format!("herder {newest} is out")}</p> }))
            .flatten();
        let ask = move || {
            asking.get().then(|| {
                let turns = if running == 1 {
                    "the running turn".to_owned()
                } else {
                    format!("the {running} running turns")
                };
                view! {
                    <div class="confirm" role="alertdialog">
                        <p>{format!("Updating restarts herder. Now ends {turns}; when idle waits for them to finish and starts no new turn meanwhile.")}</p>
                        <div class="actions">
                            <button class="secondary" on:click=move |_| asking.set(false)>"Cancel"</button>
                            <button class="secondary" on:click=move |_| update.run(UpdateWhen::Now)>"Update now"</button>
                            <button class="primary" on:click=move |_| update.run(UpdateWhen::Idle)>"Update when idle"</button>
                        </div>
                    </div>
                }
            })
        };
        let stage = progress.map(|progress| {
            let failed = matches!(progress, UpdateProgress::Failed(_));
            let text = progress.text(&name);
            if failed {
                view! { <p class="error" role="alert" data-update-stage="">{text}</p> }.into_any()
            } else {
                view! { <p class="status" role="status" data-update-stage="">{text}</p> }.into_any()
            }
        });
        Some(view! {
            <div class="kv-row">
                <span class="kv-label secondary-text">"herder"</span>
                <span class="kv-value mono">{version.unwrap_or_else(|| "Unknown".to_owned())}</span>
                {action}
            </div>
            {available}
            {stage}
            {ask}
        }
        .into_any())
    };
    view! {
        <Section title="herder" class="herder-update">
            {body}
        </Section>
    }
}

/// How this browser reaches the machine: its route, round trip, how long it has been up,
/// reconnects and why it is offline; then its addresses, tried first to last, each one
/// removable, and one to add.
// screen: connection-card
#[component]
fn ConnectionCard(ctx: Ctx, machine: Memo<Option<Machine>>) -> impl IntoView {
    let machines = ctx.machines;
    let error = RwSignal::new(None::<String>);
    let typed = RwSignal::new(String::new());
    let client = ctx.client.clone();
    let save = Callback::new(move |addresses: Vec<String>| {
        let Some(host_id) = machine.with_untracked(|m| m.as_ref().map(|m| m.host_id.clone()))
        else {
            return;
        };
        match client.set_addresses(host_id, addresses) {
            Ok(()) => {
                error.set(None);
                typed.set(String::new());
            }
            Err(err) => error.set(Some(err.to_string())),
        }
    });
    let rows = move || {
        let m = machine.get()?;
        let rows = machines.with(|all| machine::connection_rows(&m, all, Timestamp::now()));
        if rows.is_empty() {
            return Some(view! { <p class="secondary-text">"Not connected yet"</p> }.into_any());
        }
        Some(
            rows.into_iter()
                .map(|(label, value, mono)| {
                    view! {
                        <div class="kv-row">
                            <span class="kv-label secondary-text">{label}</span>
                            <span class="kv-value" class:mono=mono>{value}</span>
                        </div>
                    }
                })
                .collect_view()
                .into_any(),
        )
    };
    // The addresses and the one in use: the list redraws only when they change.
    let listed = Memo::new(move |_| {
        machine.with(|m| {
            m.as_ref().map(|m| {
                let in_use = (m.connection == ConnectionState::Connected)
                    .then(|| m.address.clone())
                    .flatten();
                (m.addresses.clone(), in_use)
            })
        })
    });
    let addresses = move || {
        let (all, in_use) = listed.get()?;
        let lines = all
            .iter()
            .enumerate()
            .map(|(at, address)| {
                let label = machines.with(|ms| machine::address_label(address, ms));
                let used = in_use.as_ref() == Some(address);
                let reaches = machine::browser_reaches(address);
                let kept: Vec<String> = all.iter().filter(|a| *a != address).cloned().collect();
                let mut raised = all.clone();
                if at > 0 {
                    raised.swap(at, at - 1);
                }
                let only = all.len() == 1;
                view! {
                    <li class="address-line">
                        <span class="secondary-text">{at + 1}</span>
                        <span class="mono address">{label}</span>
                        {used.then(|| view! { <span class="tag success">"In use"</span> })}
                        {(!reaches).then(|| view! {
                            <span class="tag" title="A browser reaches a machine only through a wss:// tunnel or a hub">"Not from a browser"</span>
                        })}
                        <span class="spacer"></span>
                        <button class="icon" title="Move up" aria-label="Move up" disabled=at == 0
                            on:click=move |_| save.run(raised.clone())>"↑"</button>
                        <button class="icon" title="Remove" aria-label="Remove" disabled=only
                            on:click=move |_| save.run(kept.clone())>"✕"</button>
                    </li>
                }
            })
            .collect_view();
        let add = move |_| {
            let text = typed.get_untracked().trim().to_owned();
            if text.is_empty() {
                return;
            }
            let mut wanted = machine
                .with_untracked(|m| m.as_ref().map(|m| m.addresses.clone()))
                .unwrap_or_default();
            wanted.push(text);
            save.run(wanted);
        };
        Some(view! {
            <h3 class="sub-heading">"Addresses"</h3>
            <p class="caption secondary-text">
                "Tried first to last: each gets a head start over the ones below it, so the first that answers wins. A browser uses only a tunnel’s wss:// address or a route through a hub."
            </p>
            <ol class="addresses">{lines}</ol>
            <form class="inline-add" on:submit=move |ev| { ev.prevent_default(); add(()); }>
                <input
                    class="mono"
                    name="address"
                    placeholder="wss://box.example.com"
                    aria-label="Add an address"
                    autocomplete="off"
                    spellcheck="false"
                    prop:value=move || typed.get()
                    on:input=move |ev| typed.set(event_target_value(&ev))
                />
                <button class="secondary" type="submit" disabled=move || typed.with(|t| t.trim().is_empty())>
                    "Add"
                </button>
            </form>
        }
        .into_any())
    };
    // A machine reached through herder on this computer waits, after a page load, until the
    // person lets the page reach it: the browser asks them on a click.
    let held = ctx.loopback_held;
    let reaching = RwSignal::new(None::<&'static str>);
    let reach_ctx = ctx.clone();
    let connect = move || {
        let waits = held.get()
            && machine.with(|m| {
                m.as_ref().is_some_and(|m| {
                    m.connection != ConnectionState::Connected
                        && m.addresses.iter().any(|a| crate::bridge::is_bridge(a))
                })
            });
        waits.then(|| {
            let ctx = reach_ctx.clone();
            let reach = move |_| {
                if reaching.get_untracked().is_some() {
                    return;
                }
                reaching.set(Some("Connecting…"));
                let ctx = ctx.clone();
                spawn_local(async move {
                    let asking = || {
                        reaching.try_set(Some(crate::bridge::ASKING));
                    };
                    let reached = ctx.reach_this_computer(asking).await;
                    reaching.try_set(None);
                    if let Err(err) = reached {
                        error.try_set(Some(err));
                    }
                });
            };
            view! {
                <div class="actions">
                    <button class="primary" data-action="reach-this-computer" on:click=reach>
                        "Connect to herder on this computer"
                    </button>
                </div>
                {move || reaching.get().map(|doing| view! { <p class="secondary-text">{doing}</p> })}
            }
        })
    };
    view! {
        <Section title="Connection" class="connection-card">
            {connect}
            <div class="kv">{rows}</div>
            {addresses}
            {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
        </Section>
    }
}

/// The machine's round trips: the numbers, a verdict, and the recent ones as bars.
// screen: link-quality
#[component]
fn LinkQuality(machine: Memo<Option<Machine>>) -> impl IntoView {
    // The round trips seen while the page is open; the client keeps only the latest.
    let trips = RwSignal::new(Vec::<u32>::new());
    let last = Memo::new(move |_| {
        machine.with(|m| {
            m.as_ref().and_then(|m| {
                m.quality
                    .last_rtt_ms
                    .map(|ms| (ms, m.quality.average_rtt_ms))
            })
        })
    });
    Effect::new(move |_| {
        if let Some((ms, _)) = last.get() {
            trips.update(|trips| {
                trips.push(ms);
                if trips.len() > TRIPS {
                    trips.remove(0);
                }
            });
        }
    });
    let body = move || {
        let m = machine.get()?;
        let stats = machine::trip_stats(&m.quality)
            .into_iter()
            .map(|(label, value)| {
                view! {
                    <div class="stat">
                        <span class="stat-value">{value}</span>
                        <span class="caption secondary-text">{label}</span>
                    </div>
                }
            })
            .collect_view();
        let bars = trips.with(|trips| {
            (trips.len() > 1).then(|| {
                let top = trips.iter().copied().max().unwrap_or(1).max(50);
                trips
                    .iter()
                    .map(|ms| {
                        let height = (36 * ms / top).max(2);
                        view! {
                            <span
                                class=format!("trip {}", machine::trip_class(*ms))
                                style=format!("height: {height}px")
                                title=format!("{ms} ms")
                            ></span>
                        }
                    })
                    .collect_view()
            })
        });
        let verdict = match machine::verdict(&m.quality) {
            Some(verdict) => view! {
                <div class="verdict">
                    <span class=format!("reach {}", verdict.level.class()) aria-hidden="true"></span>
                    <div>
                        <p class="verdict-summary">{verdict.summary}</p>
                        {(!verdict.advice.is_empty()).then(|| view! { <p class="caption secondary-text">{verdict.advice}</p> })}
                    </div>
                </div>
            }
            .into_any(),
            None => view! { <p class="secondary-text">"Measuring…"</p> }.into_any(),
        };
        Some(
            view! {
                <div class="stats">{stats}</div>
                {bars.map(|bars| view! { <div class="trips">{bars}</div> })}
                {verdict}
            }
            .into_any(),
        )
    };
    view! {
        <Section title="Round trips" class="link-quality">
            {body}
        </Section>
    }
}

/// The machine's Turns at once: its limit, which owners change; what fits on the machine,
/// and how many turns run and wait now.
// screen: turn-limit
#[component]
fn TurnLimit(ctx: Ctx, machine: Memo<Option<Machine>>) -> impl IntoView {
    let error = RwSignal::new(None::<String>);
    let saving = RwSignal::new(None::<u32>);
    let client = ctx.client.clone();
    let pick = Callback::new(move |value: u32| {
        let Some(host_id) = machine.with_untracked(|m| m.as_ref().map(|m| m.host_id.clone()))
        else {
            return;
        };
        saving.set(Some(value));
        error.set(None);
        let client = client.clone();
        spawn_local(async move {
            let sent = client
                .send(host_id, CommandBody::SetResourceLimits { max_turns: value })
                .await;
            // A later pick supersedes this one.
            if saving.get_untracked() == Some(value) {
                saving.set(None);
            }
            if let Err(err) = sent {
                error.set(Some(err.to_string()));
            }
        });
    });
    // What the row shows, without the load that changes every few seconds.
    let shown = Memo::new(move |_| {
        machine.with(|m| {
            m.as_ref().map(|m| {
                let owner = m.role == Some(Role::Owner);
                let turns = m.resources.as_ref().map(|r| {
                    (
                        r.max_turns,
                        machine::fit_hint(r.cpu_cores, r.memory_total_bytes),
                        format!("{} running · {} waiting", r.running_turns, r.waiting_turns),
                    )
                });
                (owner, turns)
            })
        })
    });
    let body = move || {
        let (owner, turns) = shown.get()?;
        let Some((max_turns, hint, now)) = turns else {
            return Some(view! { <p class="secondary-text">"Not reported yet"</p> }.into_any());
        };
        let value = saving.get().unwrap_or(max_turns);
        let control = if owner {
            view! {
                <input
                    class="turns"
                    type="number"
                    name="max-turns"
                    aria-label="Turns at once"
                    min="1"
                    max=MAX_TURNS_LIMIT.to_string()
                    prop:value=value.to_string()
                    on:change=move |ev| {
                        if let Ok(value) = event_target_value(&ev).trim().parse::<u32>() {
                            pick.run(value.clamp(1, MAX_TURNS_LIMIT));
                        }
                    }
                />
            }
            .into_any()
        } else {
            view! { <span class="stat-value">{value}</span> }.into_any()
        };
        Some(
            view! {
                <div class="kv-row">
                    <div class="kv-value">
                        <p>"Turns at once"</p>
                        <p class="caption secondary-text">{hint}</p>
                        <p class="caption secondary-text">{now}</p>
                    </div>
                    {control}
                </div>
                {move || saving.get().map(|_| view! { <p class="status">"Saving…"</p> })}
            }
            .into_any(),
        )
    };
    view! {
        <Section
            title="Capacity"
            caption="Agent turns this machine runs at the same time; more turns use more CPU and memory. The rest wait for a free slot."
            class="turn-limit"
        >
            {body}
            {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
        </Section>
    }
}

/// Where devices reach the machine from outside its own networks: each removable, and one to
/// add. The machine advertises them in its hello, invites and claim links, and refuses one no
/// other device could reach.
// screen: public-addresses
#[component]
fn PublicAddresses(ctx: Ctx, host_id: HostId) -> impl IntoView {
    let asked = RwSignal::new(Asked::<Vec<String>>::Asking);
    let error = RwSignal::new(None::<String>);
    let typed = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let client = ctx.client.clone();
    // Reads the settings, and with `wanted` saves them with those addresses.
    let sync = Callback::new(move |wanted: Option<Vec<String>>| {
        let (client, host_id) = (client.clone(), host_id.clone());
        busy.set(true);
        spawn_local(async move {
            let result = async {
                let settings = match client.send(host_id.clone(), CommandBody::GetSettings).await {
                    Ok(CommandResult::Settings { settings, .. }) => settings,
                    Ok(_) => return Err("the machine did not send its settings".to_owned()),
                    Err(err) => return Err(err.to_string()),
                };
                let Some(wanted) = wanted else {
                    return Ok(settings.public_addresses);
                };
                let mut settings = *settings;
                settings.public_addresses = wanted;
                match client
                    .send(
                        host_id,
                        CommandBody::SetSettings {
                            settings: Box::new(settings),
                        },
                    )
                    .await
                {
                    Ok(CommandResult::Settings { settings, .. }) => Ok(settings.public_addresses),
                    Ok(_) => Err("the machine did not send its settings".to_owned()),
                    Err(err) => Err(err.to_string()),
                }
            }
            .await;
            busy.set(false);
            match result {
                Ok(addresses) => {
                    asked.set(Asked::Answered(addresses));
                    error.set(None);
                    typed.set(String::new());
                }
                // The page may have closed meanwhile.
                Err(err) if matches!(asked.try_get_untracked(), Some(Asked::Answered(_))) => {
                    error.set(Some(err))
                }
                Err(err) => asked.set(Asked::Failed(err)),
            }
        });
    });
    sync.run(None);
    let body = move || match asked.get() {
        Asked::Asking => {
            view! { <p class="secondary-text">"Reading its addresses…"</p> }.into_any()
        }
        Asked::Failed(why) => view! {
            <p class="error" role="alert">{format!("Couldn’t read its public addresses: {why}")}</p>
            <button class="secondary" on:click=move |_| sync.run(None)>"Try again"</button>
        }
        .into_any(),
        Asked::Answered(addresses) => {
            let none = addresses.is_empty().then(|| {
                view! { <p class="secondary-text">"None yet: reached only on its own networks, or through a hub"</p> }
            });
            let lines = addresses
                .iter()
                .map(|address| {
                    let kept: Vec<String> =
                        addresses.iter().filter(|a| *a != address).cloned().collect();
                    view! {
                        <li class="address-line" data-address=address.clone()>
                            <span class="mono address">{address.clone()}</span>
                            <span class="spacer"></span>
                            <button class="icon" title="Remove" aria-label=format!("Remove {address}")
                                disabled=move || busy.get()
                                on:click=move |_| sync.run(Some(kept.clone()))>"✕"</button>
                        </li>
                    }
                })
                .collect_view();
            let add = move || {
                let text = typed.get_untracked().trim().to_owned();
                if text.is_empty() {
                    return;
                }
                let mut wanted = addresses.clone();
                wanted.push(text);
                sync.run(Some(wanted));
            };
            view! {
                {none}
                <ul class="addresses public">{lines}</ul>
                <form class="inline-add" on:submit=move |ev| { ev.prevent_default(); add(); }>
                    <input
                        class="mono"
                        name="public-address"
                        placeholder="host:port or https://host"
                        aria-label="Add a public address"
                        autocomplete="off"
                        spellcheck="false"
                        prop:value=move || typed.get()
                        on:input=move |ev| typed.set(event_target_value(&ev))
                    />
                    <button
                        class="secondary"
                        type="submit"
                        data-action="add-public-address"
                        disabled=move || busy.get() || typed.with(|t| t.trim().is_empty())
                    >
                        "Add"
                    </button>
                </form>
            }
            .into_any()
        }
    };
    view! {
        <Section
            title="Public addresses"
            caption="A port forward or TCP proxy to port 7447, or a VPN address, as host:port; or a tunnel that unwraps HTTPS, such as a Cloudflare Tunnel, as its https:// URL. A browser reaches it only through a tunnel."
            class="public-addresses"
        >
            {body}
            {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
        </Section>
    }
}

/// The machine's Hub work: the most the scheduled jobs and agents' work its hub sends it may
/// do there. Whether the hub sends it any is its 24/7 mark, kept as it is here.
// screen: machine-hub-work
#[component]
fn HubWork(ctx: Ctx, host_id: HostId) -> impl IntoView {
    let asked = RwSignal::new(Asked::<HubWorkSettings>::Asking);
    let error = RwSignal::new(None::<String>);
    let client = ctx.client.clone();
    let send = Callback::new(move |command: CommandBody| {
        let (client, host_id) = (client.clone(), host_id.clone());
        spawn_local(async move {
            match client.send(host_id, command).await {
                Ok(CommandResult::HubWork { settings }) => {
                    asked.set(Asked::Answered(settings));
                    error.set(None);
                }
                Ok(_) => error.set(Some("the machine did not send its hub work".to_owned())),
                // The page may have closed meanwhile.
                Err(err) if matches!(asked.try_get_untracked(), Some(Asked::Answered(_))) => {
                    error.set(Some(err.to_string()))
                }
                Err(err) => asked.set(Asked::Failed(err.to_string())),
            }
        });
    });
    send.run(CommandBody::GetHubWork);
    let body = move || {
        match asked.get() {
        Asked::Asking => view! { <p class="secondary-text">"Reading its hub work…"</p> }.into_any(),
        Asked::Failed(why) => {
            view! { <p class="error" role="alert">{format!("Couldn’t read the hub work: {why}")}</p> }
                .into_any()
        }
        Asked::Answered(settings) => {
            let options = MODES
                .iter()
                .map(|mode| {
                    view! {
                        <option value=machine::mode_key(*mode) selected=*mode == settings.max_permission>
                            {machine::mode_label(*mode)}
                        </option>
                    }
                })
                .collect_view();
            view! {
                <label class="kv-row" for="hub-work-mode">
                    <span class="kv-value">
                        <span>"Highest permission for hub work"</span>
                        <span class="caption secondary-text">" · Hub work never runs with more"</span>
                    </span>
                    <select
                        id="hub-work-mode"
                        on:change=move |ev| {
                            let key = event_target_value(&ev);
                            if let Some(mode) = MODES.iter().find(|m| machine::mode_key(**m) == key) {
                                send.run(CommandBody::SetHubWork {
                                    settings: HubWorkSettings { max_permission: *mode, ..settings },
                                });
                            }
                        }
                    >
                        {options}
                    </select>
                </label>
            }
            .into_any()
        }
    }
    };
    view! {
        <Section
            title="Hub work"
            caption="Scheduled jobs and agents’ work your hub sends to this machine."
            class="hub-work"
        >
            {body}
            {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
        </Section>
    }
}
