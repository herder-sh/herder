//! Signing in: the welcome page a browser with no machine opens on, and the form that adds a
//! machine or hub from what the person pastes, then signs in to it with a passkey or a code,
//! claims it, or joins it with an invite.

use herder_client_core::FleetMachine;
use herder_protocol::{PersonInfo, Timestamp};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::app::Ctx;
use crate::bridge::{self, Failure, Reach};
use crate::paste::{self, InviteLink, Pasted};
use crate::sign_in;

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

/// The page a browser with no machine opens on: what herder is here, and the form to sign in.
// screen: welcome
#[component]
pub fn Welcome(ctx: Ctx, demo: Callback<()>) -> impl IntoView {
    view! {
        <main class="welcome">
            <div class="welcome-card">
                <div class="brand">
                    <span class="brand-mark" aria-hidden="true"></span>
                    "herder"
                </div>
                <h1>"Sign in to your machines"</h1>
                <p class="lead">
                    "Paste a link from a device you already use herder on. It lets this browser \
                     sign in to your machines with your passkey."
                </p>
                <ol class="where" data-help="where-to-get">
                    <li>"On your Mac, iPhone or Linux app, open Hub."</li>
                    <li>"Choose + › A device of yours."</li>
                    <li>"Copy link, then paste it below."</li>
                </ol>
                <AddMachine ctx=ctx done=Callback::new(|()| ()) />
                <p class="footnote">
                    "This browser keeps its own key. You can sign it out from any of your devices."
                </p>
                <p class="footnote">
                    "No herder yet? "
                    <button class="link" data-action="explore-demo" on:click=move |_| demo.run(())>
                        "Explore the demo"
                    </button>
                </p>
            </div>
        </main>
    }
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
            _ => ctx
                .reach_this_computer(|| step.set(Step::Working(bridge::ASKING)))
                .await
                .map_err(Step::Failed)?,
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
