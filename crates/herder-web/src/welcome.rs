//! Signing in: the welcome page a browser with no machine opens on, which signs in with a code
//! through herder on this computer or with a sign-in link, and the form that adds a machine or
//! hub from what the person pastes, then signs in to it with a passkey or a code, claims it, or
//! joins it with an invite.

use herder_client_core::{FleetLink, FleetMachine};
use herder_protocol::{PersonInfo, Timestamp};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::app::Ctx;
use crate::bridge::{self, Failure, Reach};
use crate::icon::Icon;
use crate::paste::{self, InviteLink, Pasted};
use crate::sheet::QrCode;
use crate::sign_in;
use crate::sign_in_words::{INSTALL_URL, welcome as words};

/// Where signing in stands.
#[derive(Clone, Debug, PartialEq)]
enum Step {
    /// Waiting for the person.
    Ready,
    /// Signing in; what it is doing.
    Working(&'static str),
    /// A login code, waiting for another device of the person to approve it; with `app`, the
    /// `herder://login` link that opens its approval in the herder app on this computer.
    Code {
        code: String,
        expires: Timestamp,
        app: Option<String>,
    },
    /// It failed, and why.
    Failed(String),
    /// It reached no machine through herder on this computer either, and which of the two
    /// didn't answer: said calmly, as nothing is wrong with what was pasted.
    Unreached(String),
    /// Herder on this computer didn't reach the link's machines either: P40.30's words for a
    /// link out of a browser's reach, and where to set up remote access.
    OutOfReach(String),
}

/// Where the welcome page's sign-in through herder on this computer stands (P46.3).
#[derive(Clone, Debug, PartialEq)]
enum Stage {
    /// Waiting for the person to press Sign in.
    Start,
    /// Signing in; what it is doing.
    Working(&'static str),
    /// A code another device of the person approves, until `expires`; with `link`, the
    /// `herder://login` link the QR code carries and the herder app on this computer opens.
    Code {
        code: String,
        expires: Timestamp,
        link: Option<String>,
    },
    /// Signed in to the hub `hub` and `machines` others; shown until the person opens herder.
    SignedIn { hub: String, machines: usize },
    /// Nobody approved the code in the `minutes` it lasted.
    Expired(i64),
    /// Nothing answered on herder's port.
    NoHerder,
    /// herder on this computer answered and reached no hub, named when it ever said its name.
    CantReach(Option<String>),
    /// Anything else, in words that say what to do.
    Failed(String),
    /// Opened from a sign-in link (`#join=`): signing in with it and the passkey.
    Join(FleetLink),
    /// Signing in with the sign-in link failed, saying why; trying again signs in with it again.
    JoinFailed(FleetLink, String),
}

/// The page a browser with no machine opens on: one Sign in, which asks herder on this
/// computer which hub it is linked to and signs in to it with a code another device approves.
/// A sign-in link (`#join=`) opens on signing in with it; a pasted link waits under "Have a
/// link?" (`docs/specs/add-device.md`).
// screen: welcome
#[component]
pub fn Welcome(ctx: Ctx, demo: Callback<()>) -> impl IntoView {
    let stage = RwSignal::new(Stage::Start);
    let have_link = RwSignal::new(false);
    if let Some(link) = take_join_link()
        && let Ok(Pasted::Fleet(link)) = paste::read(&link)
    {
        stage.set(Stage::Join(link));
    }
    // The code's time left, by the second.
    let now = RwSignal::new(Timestamp::now());
    if let Ok(handle) = set_interval_with_handle(
        move || {
            now.try_set(Timestamp::now());
        },
        std::time::Duration::from_secs(1),
    ) {
        on_cleanup(move || handle.clear());
    }
    let sign_in_ctx = ctx.clone();
    let sign_in = move || {
        if matches!(
            stage.get_untracked(),
            Stage::Working(_) | Stage::Code { .. }
        ) {
            return;
        }
        stage.set(Stage::Working(words::LOOKING));
        let ctx = sign_in_ctx.clone();
        spawn_local(async move {
            let next = with_code_here(&ctx, stage).await;
            stage.try_set(next);
        });
    };
    let join_ctx = ctx.clone();
    let join = move |link: FleetLink| {
        if matches!(stage.get_untracked(), Stage::Working(_)) {
            return;
        }
        stage.set(Stage::Working("Signing in…"));
        let ctx = join_ctx.clone();
        spawn_local(async move {
            let pasted = Pasted::Fleet(link.clone());
            let signed = match pasted.sign_in_targets("") {
                Ok(targets) => {
                    sign_in::with_passkey(&ctx, targets, pasted.passkeys(), pasted.expires()).await
                }
                Err(err) => Err(err),
            };
            if let Err(err) = signed {
                stage.try_set(Stage::JoinFailed(link, err));
            }
        });
    };
    let open_ctx = ctx.clone();
    let try_again = sign_in.clone();
    let body = move || {
        let try_again = try_again.clone();
        let again = move |_| try_again();
        match stage.get() {
            Stage::Start => view! {
                <h1>{words::TITLE}</h1>
                <p class="lead">{words::LEAD}</p>
                <div class="actions">
                    <button class="primary" data-action="sign-in" on:click=again>"Sign in"</button>
                </div>
            }
            .into_any(),
            Stage::Working(doing) => view! {
                <h1>{words::TITLE}</h1>
                <p class="status" role="status">
                    <span class="spinner" aria-hidden="true"></span>
                    {doing}
                </p>
            }
            .into_any(),
            Stage::Code { code, expires, link } => view! {
                <h1>{words::APPROVE_TITLE}</h1>
                <p class="lead">{words::APPROVE_STEP}</p>
                <div class="login-code" data-help="code">
                    <p class="code">{code}</p>
                    {link.clone().map(|link| view! { <QrCode text=link label="QR code of the sign-in" /> })}
                </div>
                {link.map(|link| view! {
                    <div class="actions">
                        <a class="button secondary" href=link data-action="approve-in-app">
                            {words::APPROVE_HERE}
                        </a>
                    </div>
                })}
                <p class="status" role="status" data-help="waiting">
                    <span class="spinner" aria-hidden="true"></span>
                    {move || words::waiting(expires, now.get())}
                </p>
            }
            .into_any(),
            Stage::SignedIn { hub, machines } => {
                let ctx = open_ctx.clone();
                view! {
                    <h1>{words::SIGNED_IN}</h1>
                    <p class="check" data-help="signed-in">
                        <span class="done-mark" aria-hidden="true"><Icon name="check" /></span>
                        {words::signed_in(&hub, machines)}
                    </p>
                    <div class="actions">
                        <button class="primary" data-action="open-herder" on:click=move |_| ctx.welcome_held.set(false)>
                            {words::OPEN}
                        </button>
                    </div>
                }
                .into_any()
            }
            Stage::Expired(minutes) => view! {
                <h1>{words::EXPIRED_TITLE}</h1>
                <p class="lead">{words::expired(minutes)}</p>
                <div class="actions">
                    <button class="primary" data-action="new-code" on:click=again>{words::NEW_CODE}</button>
                </div>
            }
            .into_any(),
            Stage::NoHerder => view! {
                <h1 data-help="no-herder">{words::NO_HERDER_TITLE}</h1>
                <p class="lead">{words::NO_HERDER}</p>
                <div class="actions">
                    <button class="primary" data-action="try-again" on:click=again>{words::TRY_AGAIN}</button>
                    <a class="button secondary" href=INSTALL_URL target="_blank" rel="noopener" data-action="install">
                        {words::INSTALL}
                    </a>
                </div>
                <p class="footnote" data-help="borrowed">{words::BORROWED}</p>
            }
            .into_any(),
            Stage::CantReach(hub) => {
                let (title, why) = words::cant_reach(hub.as_deref());
                view! {
                    <h1 data-help="cant-reach">{title}</h1>
                    <p class="lead">{why}</p>
                    <div class="actions">
                        <button class="primary" data-action="try-again" on:click=again>{words::TRY_AGAIN}</button>
                    </div>
                }
                .into_any()
            }
            Stage::Failed(why) => view! {
                <h1>{words::FAILED_TITLE}</h1>
                <p class="lead" role="alert" data-help="failed">{why}</p>
                <div class="actions">
                    <button class="primary" data-action="try-again" on:click=again>{words::TRY_AGAIN}</button>
                </div>
            }
            .into_any(),
            Stage::Join(link) => {
                let (hub, others) = join_names(&link);
                let (title, what) = words::join(&hub, others);
                let join = join.clone();
                view! {
                    <h1>{title}</h1>
                    <p class="lead" data-help="join">{what}</p>
                    <div class="actions">
                        <button class="primary" data-action="join-passkey" on:click=move |_| join(link.clone())>
                            "Sign in with Passkey"
                        </button>
                    </div>
                }
                .into_any()
            }
            Stage::JoinFailed(link, why) => {
                let join = join.clone();
                view! {
                    <h1>{words::FAILED_TITLE}</h1>
                    <p class="lead" role="alert" data-help="failed">{why}</p>
                    <div class="actions">
                        <button class="primary" data-action="try-again" on:click=move |_| join(link.clone())>
                            {words::TRY_AGAIN}
                        </button>
                    </div>
                }
                .into_any()
            }
        }
    };
    // Waiting for a code, or signed in, the way out to the demo and a link would only distract.
    let more = move || {
        matches!(
            stage.get(),
            Stage::Start
                | Stage::NoHerder
                | Stage::CantReach(_)
                | Stage::Failed(_)
                | Stage::JoinFailed(..)
        )
    };
    view! {
        <main class="welcome">
            <div class="welcome-card">
                <div class="brand">
                    <span class="brand-mark" aria-hidden="true"></span>
                    "herder"
                </div>
                {body}
                <Show when=more>
                    <p class="footnote" data-help="no-herder-yet">
                        "No herder yet? "
                        <a href=INSTALL_URL target="_blank" rel="noopener">"Install it"</a>
                        " or "
                        <button class="link" data-action="explore-demo" on:click=move |_| demo.run(())>
                            "explore the demo"
                        </button>
                        ". "
                        <button class="link" data-action="have-link" on:click=move |_| have_link.update(|on| *on = !*on)>
                            "Have a link?"
                        </button>
                    </p>
                </Show>
                <Show when=move || have_link.get() && more()>
                    <section class="sub-form have-link">
                        <p class="secondary-text" data-help="where-to-get">
                            "Paste a sign-in link, or a link from an older herder app. "
                            {paste::WHERE_TO_GET}
                        </p>
                        <AddMachine ctx=ctx.clone() done=Callback::new(|()| ()) />
                    </section>
                </Show>
            </div>
        </main>
    }
}

/// How many seconds before a code's end a failed wait counts as the code expiring: the hub's
/// clock, which sets the end, and the browser's may differ by that much.
const EXPIRY_SLACK: i64 = 30;

/// Signs in with a code through herder on this computer, from the click: probes it for the hub
/// it is linked to (or itself, linked to none), asks that machine for a code through its
/// bridge, shows it on `stage` and waits for another device to approve it. What the page shows
/// next.
async fn with_code_here(ctx: &Ctx, stage: RwSignal<Stage>) -> Stage {
    let asking = || {
        stage.try_set(Stage::Working(bridge::ASKING));
    };
    let probed = match ctx.reach_this_computer(asking).await {
        Ok(probed) => probed,
        Err(why) => return Stage::Failed(why),
    };
    let Some(hello) = probed.hello else {
        // A herder that answered but named nothing is older than the probe's hello.
        return if probed.answered {
            Stage::Failed(words::TOO_OLD.to_owned())
        } else {
            Stage::NoHerder
        };
    };
    let Some(target) = bridge::target(&hello) else {
        return Stage::Failed(words::TOO_OLD.to_owned());
    };
    stage.try_set(Stage::Working(words::ASKING_CODE));
    // Signed in, the page says so before the window replaces it.
    ctx.welcome_held.set(true);
    let (named, fingerprint) = (target.name.clone(), target.fingerprint.clone());
    let started = Timestamp::now();
    let shown_target = target.clone();
    let shown = move |code: String, expires: Timestamp| {
        let link = bridge::login_link(&shown_target, &code);
        stage.try_set(Stage::Code {
            code,
            expires,
            link,
        });
    };
    match sign_in::with_code(ctx, target, None, shown).await {
        Ok(()) => {
            let machines = ctx.client.machines();
            let hub = machines
                .iter()
                .find(|machine| machine.fingerprint.eq_ignore_ascii_case(&fingerprint))
                .map(|machine| machine.name.clone())
                .or(named)
                .unwrap_or_else(|| "your hub".to_owned());
            Stage::SignedIn {
                hub,
                machines: machines.len().saturating_sub(1),
            }
        }
        Err(err) => {
            ctx.welcome_held.set(false);
            match stage.get_untracked() {
                // Within half a minute of the end: the hub's clock and the browser's may differ.
                Stage::Code { expires, .. }
                    if expires.duration_since(Timestamp::now()).as_secs() <= EXPIRY_SLACK =>
                {
                    let minutes = (expires.duration_since(started).as_secs() + 30) / 60;
                    Stage::Expired(minutes)
                }
                _ if bridge::reached_nothing(&err) => Stage::CantReach(named),
                _ => Stage::Failed(err),
            }
        }
    }
}

/// The hub a sign-in link names, the machine a browser reaches at an address of its own, and
/// how many machines it signs in to besides.
fn join_names(link: &FleetLink) -> (String, usize) {
    let hub = link
        .machines
        .iter()
        .find(|machine| !machine.hosts.iter().all(|host| host.starts_with("hub://")))
        .or(link.machines.first())
        .and_then(|machine| machine.name.clone())
        .unwrap_or_else(|| "your hub".to_owned());
    (hub, link.machines.len().saturating_sub(1))
}

/// The `herder://fleet` link the page was opened with as a sign-in link (`#join=`), taken
/// out of the address bar so it isn't kept in the history or reloaded.
fn take_join_link() -> Option<String> {
    let window = web_sys::window()?;
    let location = window.location();
    let link = paste::join_link(&location.hash().ok()?)?;
    let rest = format!(
        "{}{}",
        location.pathname().unwrap_or_default(),
        location.search().unwrap_or_default()
    );
    if let Ok(history) = window.history() {
        let _ = history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&rest));
    }
    Some(link)
}

/// The form that adds a machine or hub: paste its link or address, then sign in, claim it or
/// join it, as what was pasted allows. `done` runs once it is added. A fleet link signs in to
/// each of its machines (`join-fleet`).
// screen: add-machine
// screen: join-fleet
#[component]
pub fn AddMachine(ctx: Ctx, done: Callback<()>) -> impl IntoView {
    let text = RwSignal::new(String::new());
    let fingerprint = RwSignal::new(String::new());
    let claiming = RwSignal::new(false);
    let step = RwSignal::new(Step::Ready);
    let pasted = Memo::new(move |_| text.with(|text| paste::read(text)));

    // Runs `action` unless another runs, showing `doing` meanwhile.
    let run =
        move |doing: &'static str,
              action: std::pin::Pin<Box<dyn Future<Output = Result<(), Step>>>>| {
            if matches!(step.get_untracked(), Step::Working(_) | Step::Code { .. }) {
                return;
            }
            step.set(Step::Working(doing));
            spawn_local(async move {
                match action.await {
                    Ok(()) => {
                        step.set(Step::Ready);
                        text.set(String::new());
                        // Signed in, the app may already have left this page.
                        done.try_run(());
                    }
                    Err(failed) => step.set(failed),
                }
            });
        };

    let targets = move || {
        pasted
            .get()
            .and_then(|pasted| pasted.sign_in_targets(&fingerprint.get()))
    };
    // For a link a browser can't reach itself (`reach`), signing in first readies the page to
    // reach herder on this computer, and reaches the machines through its bridge; P40.30's
    // words show once that reaches nothing either (docs/specs/web-local-bridge.md). Where the
    // page probed herder on this computer, `nothing` says, calmly, which of the two didn't
    // answer: the hub, or herder here too.
    let failed = |reach: Reach, nothing: Option<String>| {
        move |err: String| match bridge::failure(reach, nothing, err) {
            Failure::Failed(err) => Step::Failed(err),
            Failure::Unreached(nothing) => Step::Unreached(nothing),
            Failure::OutOfReach(why) => Step::OutOfReach(why),
        }
    };
    // Readies the page to reach herder on this computer, from the click, then gives `targets`
    // their way through its bridge, with what to say if that reaches nothing of them.
    let bridged = move |ctx: Ctx, reach: Reach, targets: Vec<FleetMachine>, doing: &'static str| async move {
        let found = match &reach {
            Reach::Itself => return Ok((targets, None)),
            _ => {
                ctx.reach_this_computer(|| step.set(Step::Working(bridge::ASKING)))
                    .await
                    .map_err(Step::Failed)?
                    .found
            }
        };
        step.set(Step::Working(doing));
        Ok(match reach {
            Reach::Itself => (targets, None),
            Reach::OutOfReach(_) => {
                let said = bridge::home_address(&targets)
                    .and_then(|address| bridge::reached_nothing_words(found, &address));
                (bridge::through(targets), said)
            }
            Reach::BehindHub(machine) => (
                bridge::to_itself(targets),
                bridge::behind_hub_words(found, &machine),
            ),
        })
    };
    let passkey_ctx = ctx.clone();
    let with_passkey = move |reach: Reach| {
        let Ok(pasted) = pasted.get() else { return };
        match targets() {
            Ok(targets) => {
                let ctx = passkey_ctx.clone();
                let expires = pasted.expires();
                run(
                    "Signing in…",
                    Box::pin(async move {
                        let (targets, said) =
                            bridged(ctx.clone(), reach.clone(), targets, "Signing in…").await?;
                        sign_in::with_passkey(&ctx, targets, pasted.passkeys(), expires)
                            .await
                            .map_err(failed(reach, said))
                    }),
                );
            }
            Err(err) => step.set(Step::Failed(err)),
        }
    };
    let code_ctx = ctx.clone();
    let with_code = move |reach: Reach| match targets() {
        Ok(targets) => {
            let Some(target) = targets.into_iter().next() else {
                return;
            };
            let ctx = code_ctx.clone();
            let link_expires = pasted
                .get_untracked()
                .ok()
                .and_then(|pasted| pasted.expires());
            run(
                "Asking for a code…",
                Box::pin(async move {
                    let (mut targets, said) = bridged(
                        ctx.clone(),
                        reach.clone(),
                        vec![target],
                        "Asking for a code…",
                    )
                    .await?;
                    let target = targets.remove(0);
                    // Through herder on this computer, its app can approve with one tap.
                    let approved = target.clone();
                    let shown = move |code: String, expires| {
                        let app = bridge::app_link(&approved, &code);
                        step.set(Step::Code { code, expires, app });
                    };
                    sign_in::with_code(&ctx, target, link_expires, shown)
                        .await
                        .map_err(failed(reach, said))
                }),
            );
        }
        Err(err) => step.set(Step::Failed(err)),
    };

    let error = move || match (text.with(|text| text.trim().is_empty()), pasted.get()) {
        (false, Err(err)) => Some(view! { <p class="error">{err}</p> }),
        _ => None,
    };
    let kind = move || pasted.get().ok();
    // Whose link it is and until when, so a person sees which passkey it asks for.
    let about = move || {
        let Some(Pasted::Fleet(link)) = kind() else {
            return None;
        };
        let about = crate::sign_in_words::link_about(
            &link.person.name,
            paste::expires(&link),
            Timestamp::now(),
        );
        Some(view! {
            <p class="secondary-text" data-help="link">
                {about}
            </p>
        })
    };
    let claim_ctx = ctx.clone();
    let invite_ctx = ctx.clone();
    let held_ctx = ctx.clone();
    let actions = move || {
        let pasted = kind()?;
        // Signing in to machines a browser can't reach would only fail, as if they were off.
        let machines = held_ctx.client.machines();
        let held: Vec<String> = machines.iter().map(|m| m.fingerprint.clone()).collect();
        let held_hubs: Vec<String> = machines.iter().map(|m| m.host_id.to_string()).collect();
        // Signing in may still reach them through herder on this computer: the words wait
        // until that fails too. Claiming and invites don't try.
        let out_of_reach = pasted.out_of_reach(&held);
        if let Some(why) = &out_of_reach
            && !pasted.through_this_computer()
        {
            return Some(out_of_reach_view(why.clone()).into_any());
        }
        let reach = match (&out_of_reach, pasted.behind_unknown_hub(&held, &held_hubs)) {
            (Some(why), _) => Reach::OutOfReach(why.clone()),
            (None, Some(machine)) => Reach::BehindHub(machine),
            (None, None) => Reach::Itself,
        };
        let view = match pasted {
            Pasted::Own(own) => {
                let target = FleetMachine::at(own.hosts.clone(), own.fingerprint.clone());
                view! {
                    <Claim
                        ctx=claim_ctx.clone()
                        target=target
                        code=own.code.clone()
                        machine=own.name.clone()
                        done=done
                    />
                }
                .into_any()
            }
            Pasted::Invite(invite) => {
                view! { <JoinInvite ctx=invite_ctx.clone() invite=invite done=done /> }.into_any()
            }
            Pasted::Address(_) if claiming.get() => match targets() {
                Ok(targets) => view! {
                    <Claim
                        ctx=claim_ctx.clone()
                        target=targets[0].clone()
                        code=String::new()
                        machine=None
                        done=done
                    />
                }
                .into_any(),
                Err(err) => view! { <p class="error">{err}</p> }.into_any(),
            },
            Pasted::Address(_) | Pasted::Fleet(_) | Pasted::Login(_) => {
                let address = matches!(pasted, Pasted::Address(_));
                let (with_passkey, with_code) = (with_passkey.clone(), with_code.clone());
                let for_code = reach.clone();
                view! {
                    <div class="actions">
                        <button class="primary" data-action="passkey" on:click=move |_| with_passkey(reach.clone())>
                            "Sign in with a passkey"
                        </button>
                        <button class="secondary" data-action="code" on:click=move |_| with_code(for_code.clone())>
                            "Sign in with a code"
                        </button>
                    </div>
                    <Show when=move || address>
                        <button class="link" data-action="claim" on:click=move |_| claiming.set(true)>
                            "A new machine? Claim it with its code"
                        </button>
                    </Show>
                }
                .into_any()
            }
        };
        Some(view)
    };

    view! {
        <form class="add-machine" on:submit=|ev| ev.prevent_default()>
            <label for="paste">"Link"</label>
            <textarea
                id="paste"
                name="paste"
                rows="3"
                spellcheck="false"
                autocomplete="off"
                placeholder="herder://fleet?… or a machine's wss:// address"
                prop:value=move || text.get()
                on:input=move |ev| {
                    text.set(event_target_value(&ev));
                    claiming.set(false);
                    step.set(Step::Ready);
                }
            ></textarea>
            {error}
            {about}
            <Show when=move || kind().is_some_and(|pasted| pasted.needs_fingerprint())>
                <label for="fingerprint">"Fingerprint"</label>
                <input
                    id="fingerprint"
                    name="fingerprint"
                    class="mono"
                    spellcheck="false"
                    autocomplete="off"
                    placeholder="64 hex digits: run herder status on the machine"
                    prop:value=move || fingerprint.get()
                    on:input=move |ev| fingerprint.set(event_target_value(&ev))
                />
            </Show>
            {actions}
            <StepView step=step />
        </form>
    }
}

/// Claims a fresh daemon at `target` as its first owner, with its claim `code` (as the
/// `herder://own` link carries it, or typed): with the passkey the person's machines know them
/// by when this browser is on one, else with a new passkey for their name.
// screen: claim
#[component]
fn Claim(
    ctx: Ctx,
    target: FleetMachine,
    code: String,
    machine: Option<String>,
    done: Callback<()>,
) -> impl IntoView {
    let code = RwSignal::new(code);
    let name = RwSignal::new(String::new());
    let step = RwSignal::new(Step::Ready);
    let (me, fresh) = known_me(&ctx);
    let claim = move |_| {
        let me = me
            .get_untracked()
            .flatten()
            .filter(|_| !fresh.get_untracked());
        let (code, name) = (code.get().trim().to_owned(), name.get().trim().to_owned());
        if code.is_empty() || (name.is_empty() && me.is_none()) {
            step.set(Step::Failed(
                "Give the claim code and your name.".to_owned(),
            ));
            return;
        }
        if matches!(step.get_untracked(), Step::Working(_)) {
            return;
        }
        step.set(Step::Working("Claiming…"));
        let (ctx, target) = (ctx.clone(), target.clone());
        spawn_local(async move {
            match sign_in::claim(&ctx, target, code, name, me).await {
                Ok(()) => {
                    step.set(Step::Ready);
                    // Signed in, the app may already have left this page.
                    done.try_run(());
                }
                Err(err) => step.set(Step::Failed(err)),
            }
        });
    };
    let title = match machine {
        Some(machine) => format!("Claim {machine}"),
        None => "Claim this machine".to_owned(),
    };
    let reusing = move || me.get().flatten().is_some() && !fresh.get();
    view! {
        <section class="sub-form">
            <h2>{title}</h2>
            <p class="secondary-text">
                {move || match me.get().flatten().filter(|_| !fresh.get()) {
                    Some(me) => format!(
                        "You become its owner as {}, with the passkey your machines know you by. \
                         The code is the one its terminal shows.",
                        me.name
                    ),
                    None => "You become its owner, with a new passkey. The code is the one its \
                             terminal shows."
                        .to_owned(),
                }}
            </p>
            <label for="claim-code">"Claim code"</label>
            <input
                id="claim-code"
                class="mono"
                autocomplete="off"
                prop:value=move || code.get()
                on:input=move |ev| code.set(event_target_value(&ev))
            />
            <Show when=move || !reusing()>
                <label for="claim-name">"Your name"</label>
                <input
                    id="claim-name"
                    autocomplete="name"
                    prop:value=move || name.get()
                    on:input=move |ev| name.set(event_target_value(&ev))
                />
            </Show>
            <div class="actions">
                <button class="primary" data-action="claim-now" on:click=claim>
                    {move || if reusing() { "Claim with your passkey" } else { "Claim with a new passkey" }}
                </button>
            </div>
            <PasskeyChoice me=me fresh=fresh />
            <StepView step=step />
        </section>
    }
}

/// You as this browser's machines know you, once asked (`None` until then), and whether the
/// person chose a new passkey over it.
fn known_me(ctx: &Ctx) -> (RwSignal<Option<Option<PersonInfo>>>, RwSignal<bool>) {
    let me = RwSignal::new(None);
    let fresh = RwSignal::new(false);
    let ctx = ctx.clone();
    spawn_local(async move {
        let known = sign_in::known_me(&ctx).await;
        me.try_set(Some(known));
    });
    (me, fresh)
}

/// The other way, for someone whose machines know them: a new passkey, or back to theirs.
#[component]
fn PasskeyChoice(me: RwSignal<Option<Option<PersonInfo>>>, fresh: RwSignal<bool>) -> impl IntoView {
    move || {
        me.get().flatten().map(|_| {
            view! {
                <button class="link" data-action="other-passkey" on:click=move |_| fresh.update(|f| *f = !*f)>
                    {move || if fresh.get() { "Use the passkey you have" } else { "Use a new passkey instead" }}
                </button>
            }
        })
    }
}

/// Joins the machines of a `herder://invite` link: with the passkey the person's machines
/// know them by when this browser is on one, else as their name with a new passkey.
// screen: join-invite
#[component]
fn JoinInvite(ctx: Ctx, invite: InviteLink, done: Callback<()>) -> impl IntoView {
    let name = RwSignal::new(String::new());
    let step = RwSignal::new(Step::Ready);
    let (me, fresh) = known_me(&ctx);
    let names: Vec<String> = invite
        .machines
        .iter()
        .map(|machine| {
            machine
                .name
                .clone()
                .unwrap_or_else(|| "a machine".to_owned())
        })
        .collect();
    let role = if invite.owner { "an owner" } else { "a member" };
    let by = invite.by.clone().unwrap_or_else(|| "Someone".to_owned());
    let summary = format!("{by} invited you to {} as {role}.", names.join(", "));
    let join = move |_| {
        let me = me
            .get_untracked()
            .flatten()
            .filter(|_| !fresh.get_untracked());
        let name = name.get().trim().to_owned();
        if name.is_empty() && me.is_none() {
            step.set(Step::Failed(
                "Give your name, as others will see it.".to_owned(),
            ));
            return;
        }
        if matches!(step.get_untracked(), Step::Working(_)) {
            return;
        }
        step.set(Step::Working("Joining…"));
        let (ctx, invite) = (ctx.clone(), invite.clone());
        spawn_local(async move {
            match sign_in::join(&ctx, invite, name, me).await {
                Ok(()) => {
                    step.set(Step::Ready);
                    // Signed in, the app may already have left this page.
                    done.try_run(());
                }
                Err(err) => step.set(Step::Failed(err)),
            }
        });
    };
    let reusing = move || me.get().flatten().is_some() && !fresh.get();
    view! {
        <section class="sub-form">
            <h2>"Accept the invite"</h2>
            <p class="secondary-text">{summary}</p>
            <Show
                when=move || !reusing()
                fallback=move || {
                    view! {
                        <p class="secondary-text">
                            {move || me.get().flatten().map(|me| format!(
                                "You join as {}, with the passkey your machines know you by.",
                                me.name
                            ))}
                        </p>
                    }
                }
            >
                <label for="join-name">"Your name"</label>
                <input
                    id="join-name"
                    autocomplete="name"
                    prop:value=move || name.get()
                    on:input=move |ev| name.set(event_target_value(&ev))
                />
            </Show>
            <div class="actions">
                <button class="primary" data-action="join" on:click=join>
                    {move || if reusing() { "Join with your passkey" } else { "Join with a new passkey" }}
                </button>
            </div>
            <PasskeyChoice me=me fresh=fresh />
            <StepView step=step />
        </section>
    }
}

/// Where signing in stands, under the form.
#[component]
fn StepView(step: RwSignal<Step>) -> impl IntoView {
    move || match step.get() {
        Step::Ready => None,
        Step::Working(doing) => Some(
            view! {
                <p class="status" role="status">
                    <span class="spinner" aria-hidden="true"></span>
                    {doing}
                </p>
            }
            .into_any(),
        ),
        Step::Code { code, expires, app } => {
            let minutes = expires.duration_since(Timestamp::now()).as_secs().max(0) / 60 + 1;
            Some(
                view! {
                    <div class="login-code" role="status">
                        <p>"Approve this code in herder on a device you're signed in on:"</p>
                        <p class="code">{code}</p>
                        <p class="secondary-text">{format!("It expires in {minutes} min.")}</p>
                        {app.map(|link| view! {
                            <div class="actions">
                                <a class="button primary" href=link data-action="approve-in-app">
                                    "Approve in the herder app"
                                </a>
                            </div>
                        })}
                    </div>
                }
                .into_any(),
            )
        }
        // Reaching no machine is said calmly: nothing is wrong with what was pasted.
        Step::Failed(err) if crate::sign_in_words::unreached(&err) => Some(
            view! { <p class="secondary-text" role="alert" data-help="unreached">{err}</p> }
                .into_any(),
        ),
        Step::Failed(err) => Some(view! { <p class="error" role="alert">{err}</p> }.into_any()),
        Step::Unreached(why) => Some(
            view! { <p class="secondary-text" role="alert" data-help="unreached">{why}</p> }
                .into_any(),
        ),
        Step::OutOfReach(why) => Some(out_of_reach_view(why).into_any()),
    }
}

/// What the form says of a link none of whose machines a browser reaches (P40.30's words),
/// with where to set up remote access.
fn out_of_reach_view(why: String) -> impl IntoView {
    view! {
        <p class="error" role="alert" data-help="out-of-reach">
            {why}
            " "
            <a href=paste::REMOTE_ACCESS target="_blank" rel="noopener">
                "Set up remote access"
            </a>
        </p>
    }
}
