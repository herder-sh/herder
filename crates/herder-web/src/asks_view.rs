//! The person's pending asks on the page (`docs/specs/asks.md`, Where the asks show): what
//! answers one in place, the row the project's view and the Hub list them in, and the browser
//! notification for each that joins the list while the page is hidden.

use std::collections::{BTreeMap, BTreeSet};

use herder_protocol::{ApprovalDecision, Timestamp};
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::closure::Closure;
use web_sys::{Notification, NotificationOptions, NotificationPermission};

use crate::app::Ctx;
use crate::asks::{self, AskId, HubAsk, Reply, Way};
use crate::session_view::Opened;

/// Where an answer to an ask stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Standing {
    /// Sent, and not refused: its buttons stay off until the ask leaves the list.
    sending: bool,
    /// Why the last answer did not go, briefly.
    error: Option<String>,
}

/// The hubs' pending asks, kept by the window: the list every surface reads, and where each
/// answer given here stands.
#[derive(Clone, Copy)]
pub struct Asks {
    ctx: StoredValue<Ctx>,
    /// Every ask the connected hubs list, oldest first.
    pub list: Memo<Vec<HubAsk>>,
    standing: RwSignal<BTreeMap<AskId, Standing>>,
    /// What is typed in each reply field, kept as the surfaces draw it again.
    drafts: StoredValue<BTreeMap<AskId, String>>,
    open: Callback<Opened>,
}

impl Asks {
    /// The asks of `ctx`'s hubs; `open` opens a session.
    pub fn new(ctx: &Ctx, open: Callback<Opened>) -> Self {
        let machines = ctx.machines;
        let list = Memo::new(move |_| machines.with(|machines| asks::all(machines)));
        let standing = RwSignal::new(BTreeMap::<AskId, Standing>::new());
        let drafts = StoredValue::new(BTreeMap::<AskId, String>::new());
        // An ask that left the list takes where its answer stood with it.
        Effect::new(move |_| {
            let ids: BTreeSet<AskId> = list.with(|list| list.iter().map(HubAsk::id).collect());
            if standing.with_untracked(|s| s.keys().any(|id| !ids.contains(id))) {
                standing.update(|s| s.retain(|id, _| ids.contains(id)));
            }
            drafts.update_value(|d| d.retain(|id, _| ids.contains(id)));
        });
        let asks = Self {
            ctx: StoredValue::new(ctx.clone()),
            list,
            standing,
            drafts,
            open,
        };
        asks.notify();
        asks
    }

    /// The asks of `project`.
    pub fn of_project(&self, project: &herder_protocol::ProjectId) -> Vec<HubAsk> {
        self.list.with(|list| {
            list.iter()
                .filter(|ask| ask.ask.project_id == *project)
                .cloned()
                .collect()
        })
    }

    /// Opens the session that asks: through its own machine when this browser is signed in to
    /// it, else through the hub that listed it.
    pub fn open(&self, ask: &HubAsk) {
        let host = &ask.ask.host_id;
        let direct = self.ctx.with_value(|ctx| {
            ctx.machines.with_untracked(|machines| {
                machines.iter().any(|m| {
                    m.host_id == *host
                        && m.connection == herder_client_core::ConnectionState::Connected
                        && m.sessions
                            .iter()
                            .any(|head| head.session_id == ask.ask.session_id)
                })
            })
        });
        self.open.run(Opened {
            via: if direct {
                host.clone()
            } else {
                ask.hub.clone()
            },
            session_id: ask.ask.session_id.clone(),
        });
    }

    /// Answers `ask` with `reply`, through the hub that listed it.
    pub fn answer(&self, ask: &HubAsk, reply: Reply) {
        let Some(body) = reply.body(&ask.ask) else {
            return;
        };
        let id = ask.id();
        let standing = self.standing;
        standing.update(|s| {
            s.insert(
                id.clone(),
                Standing {
                    sending: true,
                    error: None,
                },
            );
        });
        let client = self.ctx.with_value(|ctx| ctx.client.clone());
        let (hub, host, session) = (
            ask.hub.clone(),
            ask.ask.host_id.clone(),
            ask.ask.session_id.clone(),
        );
        spawn_local(async move {
            if let Err(err) = client.answer_ask(hub, host, session, body).await {
                // The window may be gone by the answer.
                let _ = standing.try_update(|s| {
                    s.insert(
                        id,
                        Standing {
                            sending: false,
                            error: Some(format!("Couldn’t answer: {err}")),
                        },
                    );
                });
            }
        });
    }

    fn sending(&self, id: &AskId) -> bool {
        self.standing
            .with(|s| s.get(id).is_some_and(|standing| standing.sending))
    }

    fn error(&self, id: &AskId) -> Option<String> {
        self.standing
            .with(|s| s.get(id).and_then(|standing| standing.error.clone()))
    }

    /// Why the last answer to the oldest ask did not go, for the agent's line.
    pub fn oldest(&self) -> Option<(HubAsk, Option<String>)> {
        let ask = self.list.with(|list| list.first().cloned())?;
        let error = self.error(&ask.id());
        Some((ask, error))
    }

    /// Shows a browser notification for each ask that joins the list while the page is hidden,
    /// once per ask, when the person allowed them.
    fn notify(&self) {
        let list = self.list;
        let this = *self;
        let seen = StoredValue::new(BTreeSet::<AskId>::new());
        let since = Timestamp::now();
        Effect::new(move |_| {
            let now = list.get();
            let joined = seen
                .try_update_value(|seen| asks::joined(seen, &now, since))
                .unwrap_or_default();
            if joined.is_empty()
                || !document().hidden()
                || permission() != Some(NotificationPermission::Granted)
            {
                return;
            }
            for ask in joined {
                let options = NotificationOptions::new();
                options.set_body(&ask.line());
                options.set_tag(&ask.id().attr());
                let Ok(shown) = Notification::new_with_options(&ask.title(), &options) else {
                    continue;
                };
                // Clicking it brings the page back on the session that asks.
                let clicked = Closure::once_into_js(move || {
                    let _ = window().focus();
                    // The window may be gone by the click, as after signing out.
                    if this.ctx.try_with_value(|_| ()).is_some() {
                        this.open(&ask);
                    }
                });
                shown.set_onclick(Some(clicked.unchecked_ref()));
            }
        });
    }
}

/// Whether the person allowed notifications; none where the browser has none, such as Safari
/// on an iPhone outside a home-screen app, whose `Notification` is not there to ask.
fn permission() -> Option<NotificationPermission> {
    js_sys::Reflect::has(&window(), &"Notification".into())
        .unwrap_or(false)
        .then(Notification::permission)
}

/// Whether the browser may still ask the person to allow notifications.
pub fn may_ask_to_notify() -> bool {
    permission() == Some(NotificationPermission::Default)
}

/// Asks the browser to allow notifications, from a click.
pub fn ask_to_notify(then: impl FnOnce() + 'static) {
    if permission().is_none() {
        return;
    }
    if let Ok(asked) = Notification::request_permission() {
        spawn_local(async move {
            let _ = wasm_bindgen_futures::JsFuture::from(asked).await;
            then();
        });
    }
}

/// An ask's answers, in place: Deny and Allow for an approval, a button per choice or a reply
/// field for a question, Open for a secret's request; off while an answer is on its way, and
/// why the last did not go. `class` is the buttons' (the board's quiet buttons, or the lists'
/// secondary ones), and `line` the agent's line, which has room for a few short answers only.
#[component]
pub fn AskAnswers(
    asks: Asks,
    ask: HubAsk,
    class: &'static str,
    #[prop(optional)] line: bool,
) -> impl IntoView {
    let id = ask.id();
    let busy = {
        let id = id.clone();
        Signal::derive(move || asks.sending(&id))
    };
    let button = {
        let ask = ask.clone();
        move |label: String, reply: Option<Reply>| {
            let ask = ask.clone();
            let action = match &reply {
                None => "ask-open",
                Some(Reply::Decide(ApprovalDecision::Allow)) => "ask-allow",
                Some(Reply::Decide(ApprovalDecision::Deny)) => "ask-deny",
                Some(_) => "ask-choice",
            };
            let answers = reply.is_some();
            view! {
                <button
                    class=class
                    data-action=action
                    prop:disabled=move || answers && busy.get()
                    on:click=move |ev| {
                        ev.stop_propagation();
                        match &reply {
                            Some(reply) => asks.answer(&ask, reply.clone()),
                            None => asks.open(&ask),
                        }
                    }
                >
                    {label}
                </button>
            }
            .into_any()
        }
    };
    let way = asks::way(&ask.ask);
    let buttons = if line {
        match asks::line_answers(&ask.ask) {
            Some(answers) => answers
                .into_iter()
                .map(|(label, reply)| button(label, Some(reply)))
                .collect_view()
                .into_any(),
            None => button("Open".to_owned(), None),
        }
    } else {
        match way {
            Way::Decide => view! {
                {button("Deny".to_owned(), Some(Reply::Decide(ApprovalDecision::Deny)))}
                {button("Allow".to_owned(), Some(Reply::Decide(ApprovalDecision::Allow)))}
            }
            .into_any(),
            Way::Choices(choices) => (0u32..)
                .zip(choices)
                .map(|(index, choice)| button(choice, Some(Reply::Choose(index))))
                .collect_view()
                .into_any(),
            Way::Reply => {
                view! { <ReplyField asks=asks ask=ask.clone() class=class busy=busy /> }.into_any()
            }
            Way::Open => button("Open".to_owned(), None),
        }
    };
    let error = {
        let id = id.clone();
        move || {
            asks.error(&id)
                .map(|why| view! { <span class="ask-error error" role="alert">{why}</span> })
        }
    };
    view! {
        <span class="ask-answers" class:line=line data-ask=id.attr()>
            {buttons}
            {error}
        </span>
    }
}

/// A question's reply field, with Send.
#[component]
fn ReplyField(asks: Asks, ask: HubAsk, class: &'static str, busy: Signal<bool>) -> impl IntoView {
    let id = ask.id();
    let kept = asks
        .drafts
        .with_value(|d| d.get(&id).cloned())
        .unwrap_or_default();
    let text = RwSignal::new(kept);
    let send = {
        let ask = ask.clone();
        move || {
            let reply = Reply::Text(text.get_untracked());
            if reply.body(&ask.ask).is_some() {
                asks.answer(&ask, reply);
            }
        }
    };
    let on_send = send.clone();
    view! {
        <span class="ask-reply">
            <input
                type="text"
                placeholder="Reply"
                aria-label="Reply"
                prop:value=move || text.get()
                prop:disabled=move || busy.get()
                on:click=|ev| ev.stop_propagation()
                on:input=move |ev| {
                    let value = event_target_value(&ev);
                    asks.drafts.update_value(|d| {
                        d.insert(id.clone(), value.clone());
                    });
                    text.set(value);
                }
                on:keydown=move |ev| {
                    // The card around it takes Enter and the space bar too.
                    ev.stop_propagation();
                    if ev.key() == "Enter" {
                        ev.prevent_default();
                        send();
                    }
                }
            />
            <button
                class=class
                data-action="ask-send"
                prop:disabled=move || busy.get() || text.with(|t| t.trim().is_empty())
                on:click=move |ev| {
                    ev.stop_propagation();
                    on_send();
                }
            >
                "Send"
            </button>
        </span>
    }
}

/// An ask as a row of a list: the session that asks, what it asks, and its answers. The row
/// opens the session.
#[component]
pub fn AskRow(asks: Asks, ask: HubAsk) -> impl IntoView {
    let open = ask.clone();
    let line = ask.line();
    let id = ask.id().attr();
    let title = ask.title();
    view! {
        <li class="session ask-row" data-ask-row=id>
            <button class="task-row" data-action="open-ask" on:click=move |_| asks.open(&open)>
                <span class="glyph needs-you" aria-hidden="true"></span>
                <span class="task-text">
                    <span class="session-title">{title}</span>
                    <span class="task-line ask-line secondary-text" title=line.clone()>{line.clone()}</span>
                </span>
            </button>
            <AskAnswers asks=asks ask=ask class="secondary small" />
        </li>
    }
}
