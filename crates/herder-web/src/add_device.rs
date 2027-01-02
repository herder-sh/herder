//! Hub › Add (P46, `docs/specs/add-device.md`): what are you adding, then the one step to
//! take on the new device. A phone scans the `herder://fleet` link's QR code, as on Linux: a
//! browser has no nearby pairing. A browser shows a code, which this one looks up on the hub
//! with `inspect_login` and approves with your passkey. A computer runs the install command
//! and its `herder://own` link is pasted here, for Add machine's approval.

use std::str::FromStr;

use herder_client_core::{FleetLink, Machine, OwnUri};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::app::Ctx;
use crate::approve::{ApprovalCard, Request};
use crate::fleet_people;
use crate::icon::Icon;
use crate::paste;
use crate::sheet::{Callout, CopyButton, QrCode, Sheet, Working};
use crate::sign_in_words::{
    self, INSTALL_COMMAND, NO_SUCH_CODE, NewDevice, expiry_words, no_herder_there, reach_words,
};
use crate::waiting::NOTHING_WAITS;
use crate::welcome::AddMachine;

/// Where the browser step stands.
#[derive(Clone, Debug, PartialEq)]
enum Browser {
    /// Waiting for the code.
    Code,
    /// Looking the code up on the hub.
    Looking,
    /// What asked, to approve.
    Found(Request),
    /// No herder on that computer: why, and a sign-in link when the hub has an address a
    /// browser reaches.
    NoHerder,
}

/// Add to herder: what are you adding, then the one step for it. Opens on `start` when given,
/// as the Hub's Machines opens on a computer to run agents.
// screen: add
#[component]
pub fn AddDeviceSheet(
    ctx: Ctx,
    close: Callback<()>,
    #[prop(optional)] start: Option<NewDevice>,
) -> impl IntoView {
    let chosen = RwSignal::new(start);
    let title = Signal::derive(move || {
        chosen
            .get()
            .map_or("Add to herder", NewDevice::title)
            .to_owned()
    });
    let subtitle = Signal::derive(move || {
        if chosen.get().is_none() {
            "What are you adding?".to_owned()
        } else {
            String::new()
        }
    });
    let back = Callback::new(move |()| chosen.set(None));
    let body = move || match chosen.get() {
        None => {
            let rows = NewDevice::ALL.map(|device| {
                view! {
                    <li class="group-row">
                        <button class="row-main" data-device=device.key() on:click=move |_| chosen.set(Some(device))>
                            <span class="row-text">
                                <span class="row-title">{device.label()}</span>
                                <span class="row-subtitle">{device.detail()}</span>
                            </span>
                            <Icon name="chevron-right" class="row-chevron" />
                        </button>
                    </li>
                }
            });
            view! {
                <ul class="group" data-help="choices">{rows}</ul>
                <div class="sheet-foot">
                    <button class="secondary" on:click=move |_| close.run(())>"Cancel"</button>
                </div>
            }
            .into_any()
        }
        Some(NewDevice::Phone) => {
            view! { <PhoneStep ctx=ctx.clone() back=back close=close /> }.into_any()
        }
        Some(NewDevice::Browser) => {
            view! { <BrowserStep ctx=ctx.clone() back=back close=close /> }.into_any()
        }
        Some(NewDevice::Computer) => {
            view! { <ComputerStep ctx=ctx.clone() back=back close=close /> }.into_any()
        }
    };
    view! {
        <Sheet title=title subtitle=subtitle close=close kind="add-device">
            <div data-adding=move || chosen.get().map_or("choices", NewDevice::key)>{body}</div>
        </Sheet>
    }
}

/// A `herder://fleet` link, with when it stops working when it says.
type Shared = (FleetLink, Option<String>);

/// The `herder://fleet` link of every machine this browser has, made once asked: with when it
/// stops working, when it says.
fn fleet_link(ctx: &Ctx) -> RwSignal<Option<Result<Shared, String>>> {
    let link = RwSignal::new(None);
    let ctx = ctx.clone();
    spawn_local(async move {
        let shared = ctx
            .client
            .share()
            .await
            .map(|link| {
                let until = expiry_words(paste::expires(&link));
                (link, until)
            })
            .map_err(sign_in_words::describe);
        link.try_set(Some(shared));
    });
    link
}

/// The phone's step: scan the link's QR code in herder on the phone.
// screen: add-device
#[component]
fn PhoneStep(ctx: Ctx, back: Callback<()>, close: Callback<()>) -> impl IntoView {
    let link = fleet_link(&ctx);
    let shown = move || match link.get() {
        None => view! { <Working doing="Making the code…" /> }.into_any(),
        Some(Err(why)) => {
            view! { <Callout tone="danger" title="Couldn't make the code" message=why /> }
                .into_any()
        }
        Some(Ok((link, until))) => {
            let text = link.to_string();
            view! {
                <div class="share">
                    <QrCode text=text.clone() label="QR code of the link" />
                    <div class="share-side">
                        {until.map(|until| view! { <p class="secondary-text" data-help="expires">{until}</p> })}
                        <p class="footnote">"Your phone still asks for your passkey."</p>
                        <CopyButton text=text action="copy-fleet" />
                    </div>
                </div>
            }
            .into_any()
        }
    };
    view! {
        <p class="instruction" data-help="instruction">{NewDevice::Phone.instruction()}</p>
        {shown}
        <div class="sheet-foot">
            <button class="secondary" data-action="back" on:click=move |_| back.run(())>"Back"</button>
            <button class="primary" on:click=move |_| close.run(())>"Done"</button>
        </div>
    }
}

/// The hub of this browser's machines, which browsers sign in to, else the first machine:
/// its host id and name.
fn hub_of(machines: &[Machine]) -> Option<&Machine> {
    machines
        .iter()
        .find(|machine| crate::hub::is_hub(machine))
        .or(machines.first())
}

/// The browser's step: type the code it shows; what asked shows in place, to approve with your
/// passkey. Under it, whose browsers reach the hub; and for a computer with no herder, why and
/// what to do.
// screen: add-browser
#[component]
fn BrowserStep(ctx: Ctx, back: Callback<()>, close: Callback<()>) -> impl IntoView {
    let stand = RwSignal::new(Browser::Code);
    let code = RwSignal::new(String::new());
    let problem = RwSignal::new(None::<String>);
    let machines = ctx.machines;
    let hub = Memo::new(move |_| {
        machines.with(|machines| {
            hub_of(machines).map(|hub| {
                let others: Vec<String> = machines
                    .iter()
                    .filter(|machine| machine.host_id != hub.host_id)
                    .map(|machine| machine.name.clone())
                    .collect();
                let reached = hub
                    .addresses
                    .iter()
                    .any(|address| paste::browser_opens(address));
                (
                    hub.host_id.clone(),
                    hub.name.clone(),
                    hub.fingerprint.clone(),
                    others,
                    reached,
                )
            })
        })
    });
    let look_ctx = ctx.clone();
    let look_up = move || {
        let typed = code.get_untracked().trim().to_uppercase();
        if typed.is_empty() || stand.get_untracked() == Browser::Looking {
            return;
        }
        let Some((host, name, fingerprint, _, _)) = hub.get_untracked() else {
            problem.set(Some("No machine of yours is connected.".to_owned()));
            return;
        };
        problem.set(None);
        stand.set(Browser::Looking);
        let ctx = look_ctx.clone();
        spawn_local(async move {
            let found = fleet_people::waiting_login(&ctx, &host, &typed).await;
            // Gone elsewhere meanwhile (back, or "No herder on that computer?"): stays there.
            if stand.try_get_untracked() != Some(Browser::Looking) {
                return;
            }
            match found {
                Ok(waiting) => {
                    stand.try_set(Browser::Found(Request::Login {
                        host,
                        machine: name,
                        code: typed,
                        fingerprint,
                        waiting,
                    }));
                }
                Err(err) => {
                    stand.try_set(Browser::Code);
                    let said = if err == NOTHING_WAITS {
                        NO_SUCH_CODE.to_owned()
                    } else {
                        err
                    };
                    problem.try_set(Some(said));
                }
            }
        });
    };
    let card_ctx = ctx.clone();
    let link_ctx = ctx.clone();
    let shown = move || {
        let look_up = look_up.clone();
        match stand.get() {
            Browser::Code | Browser::Looking => {
                let reach = hub
                    .get()
                    .map(|(_, name, _, others, _)| reach_words(&name, &others));
                let look = look_up.clone();
                view! {
                    <p class="instruction" data-help="instruction">{NewDevice::Browser.instruction()}</p>
                    <input
                        id="add-browser-code"
                        class="mono code-field"
                        autocomplete="off"
                        spellcheck="false"
                        placeholder="XXX-XXX"
                        aria-label="The code the browser shows"
                        prop:value=move || code.get()
                        on:input=move |ev| code.set(event_target_value(&ev))
                        on:keydown=move |ev| if ev.key() == "Enter" { look() }
                    />
                    {move || problem.get().map(|why| view! { <p class="error" role="alert" data-help="no-such-code">{why}</p> })}
                    {reach.map(|reach| view! { <p class="footnote" data-help="reach">{reach}</p> })}
                    <div class="sheet-foot">
                        <button class="link foot-left" data-action="no-herder-there" on:click=move |_| stand.set(Browser::NoHerder)>
                            "No herder on that computer?"
                        </button>
                        <button class="secondary" data-action="back" on:click=move |_| back.run(())>"Back"</button>
                        <button
                            class="primary"
                            data-action="look-up-code"
                            disabled=move || stand.get() == Browser::Looking
                            on:click=move |_| look_up()
                        >
                            {move || if stand.get() == Browser::Looking { "Looking…" } else { "Continue" }}
                        </button>
                    </div>
                }
                .into_any()
            }
            Browser::Found(request) => view! {
                <ApprovalCard ctx=card_ctx.clone() request=request done=close />
            }
            .into_any(),
            Browser::NoHerder => {
                let Some((_, name, _, _, reached)) = hub.get() else {
                    return view! { <p class="secondary-text">"No machine of yours is connected."</p> }
                        .into_any();
                };
                let [why, what] = no_herder_there(&name);
                let send = if reached {
                    view! { <SignInLink ctx=link_ctx.clone() /> }.into_any()
                } else {
                    view! {
                        <p class="footnote" data-help="remote-access">
                            "Or turn on "
                            <a href=paste::REMOTE_ACCESS target="_blank" rel="noopener">"Remote access"</a>
                            {format!(" for {name}, then send that browser a sign-in link.")}
                        </p>
                    }
                    .into_any()
                };
                view! {
                    <p class="instruction" data-help="no-herder-there">{why}</p>
                    <p class="instruction">{what}</p>
                    {send}
                    <div class="sheet-foot">
                        <button class="secondary" data-action="back" on:click=move |_| stand.set(Browser::Code)>"Back"</button>
                        <button class="primary" on:click=move |_| close.run(())>"Close"</button>
                    </div>
                }
                .into_any()
            }
        }
    };
    view! { {shown} }
}

/// A sign-in link (`https://app.herder.sh/#join=…`) to copy, for a browser on a computer with
/// no herder, when the hub has an address a browser reaches.
#[component]
fn SignInLink(ctx: Ctx) -> impl IntoView {
    let link = fleet_link(&ctx);
    move || match link.get() {
        None => view! { <Working doing="Making the link…" /> }.into_any(),
        Some(Err(why)) => {
            view! { <Callout tone="danger" title="Couldn't make the link" message=why /> }
                .into_any()
        }
        Some(Ok((link, until))) => {
            let text = paste::sign_in_link(&link.to_string());
            view! {
                <p class="instruction">
                    "Or open this link in the browser on that computer. It signs in with your \
                     passkey; nothing to paste."
                </p>
                <div class="actions">
                    <CopyButton text=text action="copy-sign-in-link" />
                </div>
                {until.map(|until| view! { <p class="footnote" data-help="expires">{until}</p> })}
            }
            .into_any()
        }
    }
}

/// A computer's step: run the install command there, then paste the link it prints, for Add
/// machine's approval. Other ways (an address, a claim code) are Add machine's form.
#[component]
fn ComputerStep(ctx: Ctx, back: Callback<()>, close: Callback<()>) -> impl IntoView {
    let text = RwSignal::new(String::new());
    let problem = RwSignal::new(None::<String>);
    let request = RwSignal::new(None::<Request>);
    let others = RwSignal::new(false);
    let read = move || {
        let pasted = text.get_untracked().trim().to_owned();
        if pasted.is_empty() {
            return;
        }
        match OwnUri::from_str(&pasted) {
            Ok(uri) => {
                problem.set(None);
                let name = uri
                    .name
                    .clone()
                    .or_else(|| uri.hosts.first().cloned())
                    .unwrap_or_else(|| "the computer".to_owned());
                request.set(Some(Request::Machine { uri, name }));
            }
            Err(_) => problem.set(Some(
                "That isn't the link herder prints when it installs: it starts herder://own."
                    .to_owned(),
            )),
        }
    };
    let card_ctx = ctx.clone();
    let shown = move || {
        let ctx = ctx.clone();
        match request.get() {
        Some(request) => {
            view! { <ApprovalCard ctx=card_ctx.clone() request=request done=close /> }.into_any()
        }
        None => view! {
            <p class="instruction" data-help="instruction">{NewDevice::Computer.instruction()}</p>
            <div class="command">
                <code class="mono" data-help="install-command">{INSTALL_COMMAND}</code>
                <CopyButton text=INSTALL_COMMAND.to_owned() action="copy-install" />
            </div>
            <p class="instruction">"It prints a link. Paste it here:"</p>
            <textarea
                class="mono link"
                rows="2"
                spellcheck="false"
                autocomplete="off"
                placeholder="herder://own?…"
                aria-label="The link it printed"
                data-link="own"
                prop:value=move || text.get()
                on:input=move |ev| text.set(event_target_value(&ev))
            ></textarea>
            {move || problem.get().map(|why| view! { <p class="error" role="alert">{why}</p> })}
            <Show when=move || others.get()>
                <AddMachine ctx=ctx.clone() done=close />
            </Show>
            <div class="sheet-foot">
                <button class="link foot-left" data-action="other-ways" on:click=move |_| others.update(|on| *on = !*on)>
                    "Other ways"
                </button>
                <button class="secondary" data-action="back" on:click=move |_| back.run(())>"Back"</button>
                <button
                    class="primary"
                    data-action="read-own-link"
                    on:click=move |_| read()
                >
                    "Continue"
                </button>
            </div>
        }
        .into_any(),
        }
    };
    view! { {shown} }
}
