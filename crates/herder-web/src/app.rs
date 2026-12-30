//! The app: the client, the passkeys it signs in with, and the machines as the client last
//! listed them, which every screen reads.

use std::collections::HashMap;
use std::sync::Arc;

use herder_client_core::{Client, Demo, Machine};
use herder_protocol::HostId;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::machine_view::HerderUpdates;
use crate::passkey::Passkeys;
use crate::providers_view::Runs;
use crate::session_view::Opened;
use crate::shell::Shell;
use crate::splash::Splash;
use crate::welcome::Welcome;
use crate::workload;

/// The demo fleet the apps offer, as recorded for them (scripts/record-demo.sh).
const DEMO: &str = include_str!("../../../apple/HerderKit/Sources/HerderKit/Resources/demo.json");

/// The IndexedDB database the browser's profile lives in: its machines and device keys.
const PROFILE: &str = "herder";

/// What every screen works with.
#[derive(Clone)]
pub struct Ctx {
    /// The browser's herder client.
    pub client: Client,
    /// How the person signs in.
    pub passkeys: Passkeys,
    /// Every machine this browser is signed in to, as the client last listed them.
    pub machines: RwSignal<Vec<Machine>>,
    /// The logins and installs this browser started, which Activity lists.
    pub runs: Runs,
    /// The herder updates this browser started, by machine.
    pub updates: HerderUpdates,
    /// Each machine's CPU and memory over the last ten minutes, as its hub's samples came in.
    pub workload: RwSignal<HashMap<HostId, workload::History>>,
    /// Whether the client holds loopback addresses back, as it does from a page load until the
    /// person lets the page reach herder on this computer (docs/specs/web-local-bridge.md).
    pub loopback_held: RwSignal<bool>,
    /// Whether the welcome page stays up though the browser is signed in, to say so until the
    /// person opens herder.
    pub welcome_held: RwSignal<bool>,
    /// The sessions open now: beside the sidebar, and in the personal agent's chat.
    shown: StoredValue<Vec<Opened>>,
}

impl Ctx {
    /// Tells the client that `opened` shows, or that it no longer does: after a reconnect the
    /// sessions that show catch up first.
    pub fn session_shows(&self, opened: &Opened, shows: bool) {
        let told = self.shown.try_update_value(|shown| {
            if shows {
                shown.push(opened.clone());
            } else if let Some(at) = shown.iter().position(|one| one == opened) {
                shown.remove(at);
            }
            let there = shown.iter().filter(|one| one.via == opened.via);
            there.map(|one| one.session_id.clone()).collect()
        });
        // A machine taken off this browser shows none.
        let _ = self
            .client
            .show_sessions(opened.via.clone(), told.unwrap_or_default());
    }

    /// Readies the page to reach herder on this computer, from a click, then lets the client
    /// dial loopback addresses. `asking` runs when the browser asks the person.
    pub async fn reach_this_computer(
        &self,
        asking: impl FnOnce(),
    ) -> Result<crate::bridge::Probed, String> {
        let probed = crate::bridge::prepare(asking).await?;
        self.client.allow_loopback();
        self.loopback_held.try_set(false);
        Ok(probed)
    }
}

/// Mounts the app on the page, with the browser's profile and passkeys, which also sign
/// what a machine wants a fresh assertion for. Loopback addresses, such as herder's bridge on
/// this computer, wait while the browser would ask the person to allow them: never on a page
/// load.
pub fn start() {
    // Leptos's executor starts with the mount, so this waits on the browser's own.
    wasm_bindgen_futures::spawn_local(async {
        let loopback = crate::bridge::allowed_on_load().await;
        mount(loopback);
    });
}

/// Mounts the app, its client dialling loopback addresses from the start when `loopback`.
fn mount(loopback: bool) {
    let passkeys = Passkeys::browser();
    // Named, so the person's devices tell this browser from their others.
    let name = format!(
        "{}/{} ({})",
        crate::people::THIS_CLIENT,
        env!("CARGO_PKG_VERSION"),
        crate::fleet_people::this_browser()
    );
    let authenticator = Arc::new(passkeys.clone());
    let client = if loopback {
        Client::open_with_passkey(PROFILE.to_owned(), name, authenticator)
    } else {
        Client::open_holding_loopback(PROFILE.to_owned(), name, authenticator)
    };
    match client {
        Ok(client) => leptos::mount::mount_to_body(move || {
            view! { <App client=client passkeys=passkeys loopback_held=!loopback /> }
        }),
        Err(err) => leptos::mount::mount_to_body(move || {
            view! {
                <main class="fatal">
                    <h1>"herder cannot start in this browser"</h1>
                    <p>{err.to_string()}</p>
                </main>
            }
        }),
    }
}

/// What every screen works with, over `client`, its machines following the client's.
fn ctx(client: Client, passkeys: Passkeys, loopback_held: bool) -> Ctx {
    let machines = RwSignal::new(client.machines());
    let mut first = HashMap::new();
    machines.with_untracked(|now| workload::record(now, &mut first));
    let histories = RwSignal::new(first);
    let updates = HerderUpdates::new(client.clone(), passkeys.clone());
    let watched = client.clone();
    spawn_local(async move {
        let changes = watched.changes();
        // Until the screens that read them are gone, as the demo's are once it is left.
        while changes.next().await {
            let now = watched.machines();
            updates.record(&now);
            // Most changes bring no new sample: only one redraws the lines.
            if histories.try_update_untracked(|histories| workload::record(&now, histories))
                == Some(true)
            {
                histories.notify();
            }
            if machines.try_set(now).is_some() {
                break;
            }
        }
    });
    Ctx {
        runs: Runs::new(client.clone(), passkeys.clone()),
        updates,
        client,
        passkeys,
        machines,
        workload: histories,
        loopback_held: RwSignal::new(loopback_held),
        welcome_held: RwSignal::new(false),
        shown: StoredValue::new(Vec::new()),
    }
}

/// The app over `client`, signing in with `passkeys`: the launch splash, then the welcome page
/// until the browser is signed in to a machine, and the window once it is. The welcome page
/// opens the demo, whose window has a band that leaves it. `loopback_held` says the client holds
/// loopback addresses back.
#[component]
pub fn App(
    client: Client,
    passkeys: Passkeys,
    #[prop(optional)] loopback_held: bool,
) -> impl IntoView {
    let ctx = ctx(client, passkeys, loopback_held);
    let machines = ctx.machines;
    let held = ctx.welcome_held;
    let signed_in = move || machines.with(|machines| !machines.is_empty()) && !held.get();
    let ready = Signal::derive(move || {
        machines.with(|machines| crate::lists::ready(machines, &crate::fleet::places(machines)))
    });
    let demo = RwSignal::new(None::<Client>);
    let explore = Callback::new(move |()| match serde_json::from_str::<Demo>(DEMO) {
        Ok(recorded) => demo.set(Some(Client::open_demo(recorded))),
        Err(err) => leptos::logging::error!("the demo is not one: {err}"),
    });
    let leave = Callback::new(move |()| demo.set(None));
    let welcome = ctx.clone();
    let passkeys = ctx.passkeys.clone();
    // The demo's screens, and what they read, live while it shows.
    let window = move || match demo.get() {
        Some(client) => {
            let demo = self::ctx(client, passkeys.clone(), false);
            view! { <Shell ctx=demo leave_demo=leave /> }.into_any()
        }
        None => {
            let welcome = welcome.clone();
            let ctx = ctx.clone();
            view! {
                <Show when=signed_in fallback=move || view! { <Welcome ctx=welcome.clone() demo=explore /> }>
                    <Shell ctx=ctx.clone() />
                </Show>
            }
            .into_any()
        }
    };
    view! {
        <Splash ready=ready />
        {window}
    }
}
