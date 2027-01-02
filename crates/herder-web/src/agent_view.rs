//! The personal agent's line at the foot of every page, and its chat over the page
//! (`docs/specs/personal-agent.md`, Decided in P39.20). What the line says is decided by
//! [`herder_agent_line`], from what [`MyAgent`] follows of the agent whatever page shows: its
//! session, the helpers that ask, and what its hub says of it.

use std::collections::HashMap;

use futures_util::FutureExt as _;
use futures_util::future::{AbortHandle, Abortable};
use herder_agent_line::{Answers, Ask, Badge, Line, Seen, Tone};
use herder_client_core::Machine;
use herder_protocol::{Answer, CommandBody, CommandResult, HostId, PersonId, PersonalAgent, Seq};
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::JsCast as _;

use crate::agent_line::{self, Key};
use crate::app::Ctx;
use crate::asks_view::{AskAnswers, Asks};
use crate::composer::{Attached, Thumbnails, catch_images};
use crate::fleet::{Place, SessionRow};
use crate::icon::Icon;
use crate::lists;
use crate::session::Session;
use crate::session_view::{InChat, Opened, SessionView};

/// Where this browser keeps how far the person has seen their agent, and the words written to
/// it that are not sent.
const SEEN: &str = "herder.agentSeen";
const DRAFT: &str = "herder.agentDraft";
/// Where its chat was moved to: how far its right and its bottom are from the window's.
const PLACE_KEPT: &str = "herder.agentChatPlace";

/// What shows over the window, and takes the keys.
const OVER: &str = ".sheet-backdrop, .viewer, .dialog";

/// Where the agent works, as its chat's header says it.
const PLACE: &str = "Your agent · All machines";

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

fn read(key: &str) -> Option<String> {
    storage()?.get_item(key).ok().flatten()
}

/// What the ledger was asked for: its hub, the agent, and the end of the agent's latest turn.
type LedgerAsked = (HostId, Key, Seq);

/// The person's agent, followed while the window shows.
#[derive(Clone, Copy)]
pub struct MyAgent {
    ctx: StoredValue<Ctx>,
    /// Its session as listed.
    row: Memo<Option<SessionRow>>,
    pub name: Memo<Option<String>>,
    line: Memo<Option<Line>>,
    /// Whether its chat is open.
    open: RwSignal<bool>,
    /// Whether its session is open in full.
    full: Memo<bool>,
    /// The one unsent prompt to it, whichever session it runs in, also while it runs in none.
    pub text: RwSignal<String>,
    pub images: RwSignal<Vec<Attached>>,
    /// The page the person added to the next message from its chat.
    page: RwSignal<Option<String>>,
    /// Where its chat was moved to: how far its right and its bottom are from the window's.
    place: RwSignal<Option<(f64, f64)>>,
    /// Whether this browser keeps the place.
    keeps: bool,
    /// Why the answer given in the line did not go.
    refused: RwSignal<Option<String>>,
    /// Whether an answer given in the line is on its way.
    answering: RwSignal<bool>,
}

impl MyAgent {
    /// Follows the agent of the person at `ctx`'s machines. `shown` is the session open in full,
    /// if any, and `visits` tells of each page opened. `keeps` is off in the demo, which leaves
    /// nothing behind.
    pub fn follow(
        ctx: &Ctx,
        places: Memo<Vec<Place>>,
        shown: Signal<Option<Opened>>,
        visits: Signal<()>,
        keeps: bool,
    ) -> Self {
        let machines = ctx.machines;
        let kept = |key: &str| keeps.then(|| read(key)).flatten();
        let row = Memo::new(move |_| places.with(|places| agent_line::listed(places).cloned()));
        let key = Memo::new(move |_| row.with(|row| row.as_ref().map(agent_line::key)));
        let helpers = Memo::new(move |_| {
            let Some(key) = key.get() else {
                return Vec::new();
            };
            machines.with(|machines| agent_line::asking_helpers(machines, &key))
        });
        let sessions = follow_sessions(ctx, key, helpers);
        let ended = Memo::new(move |_| {
            let key = key.get()?;
            Some(sessions.with(|sessions| sessions.get(&key).map_or(0, |s| s.turns.ended())))
        });
        let hub = Memo::new(move |_| {
            machines.with(|machines| lists::agent_hub(machines).map(|hub| hub.host_id.clone()))
        });
        let open = RwSignal::new(false);
        let said = follow_hub(ctx, hub, row, visits, open);
        let following = follow_ledger(ctx, hub, key, ended);

        let full = Memo::new(move |_| {
            let shown = shown.get();
            let key = key.get();
            shown.is_some_and(|shown| key == Some((shown.via, shown.session_id)))
        });
        // What the person has seen of it on this device: its chat, or its session in full.
        let seen = RwSignal::new(kept(SEEN).and_then(|kept| Seen::read(&kept)));
        Effect::new(move |_| {
            let (visible, _) = (open.get() || full.get(), ended.track());
            let Some((key, head_seq)) =
                row.with(|row| Some((agent_line::key(row.as_ref()?), row.as_ref()?.head_seq)))
            else {
                return;
            };
            let before = seen.get_untracked();
            let mut now = before
                .clone()
                .filter(|seen| seen.is_of(&key.1))
                .unwrap_or_else(|| Seen::met(key.1.clone(), head_seq));
            if visible {
                sessions.with_untracked(|sessions| {
                    if let Some(own) = sessions.get(&key) {
                        now.see(&own.turns);
                    }
                });
            }
            if before.as_ref() == Some(&now) {
                return;
            }
            if keeps && let Some(storage) = storage() {
                // Private browsing may refuse it: it holds for this page only.
                let _ = storage.set_item(SEEN, &now.kept());
            }
            seen.set(Some(now));
        });

        let line = Memo::new(move |_| {
            let facts = row.with(|row| {
                let row = row.as_ref()?;
                Some(sessions.with(|sessions| {
                    helpers.with(|helpers| {
                        seen.with(|seen| agent_line::facts(row, helpers, sessions, seen.as_ref()))
                    })
                }))
            });
            said.with(|said| {
                let connected = hub.with(Option::is_some);
                herder_agent_line::line(said.as_ref(), connected, facts.as_ref(), following.get())
            })
        });
        // While its hub does not say, it goes by the name its machine lists it with.
        let name = Memo::new(move |_| {
            let said = said.with(|said| said.as_ref().map(|said| said.name.clone()));
            said.or_else(|| row.with(|row| row.as_ref().map(|row| row.title.clone())))
        });
        // Its chat goes with the line, and when its session opens in full.
        let gone = Memo::new(move |_| full.get() || line.with(Option::is_none));
        Effect::new(move |_| {
            if gone.get() && open.get_untracked() {
                open.set(false);
            }
        });

        // Closing its chat takes the page off.
        let page = RwSignal::new(None);
        Effect::new(move |_| {
            if !open.get() {
                page.set(None);
            }
        });

        let refused = RwSignal::new(None);
        // Why an answer did not go is about the question the line asked then.
        let asks = Memo::new(move |_| line.with(|line| Some(line.as_ref()?.answers.clone())));
        Effect::new(move |_| {
            asks.track();
            refused.set(None);
        });
        let text = RwSignal::new(String::new());
        if keeps {
            keep_draft(machines, text);
        }
        Self {
            ctx: StoredValue::new(ctx.clone()),
            row,
            name,
            line,
            open,
            full,
            text,
            images: RwSignal::new(Vec::new()),
            page,
            place: RwSignal::new(kept(PLACE_KEPT).and_then(|kept| read_place(&kept))),
            keeps,
            refused,
            answering: RwSignal::new(false),
        }
    }

    /// Whether `opened` is its session.
    pub fn is(&self, opened: &Opened) -> bool {
        self.opened().as_ref() == Some(opened)
    }

    /// Its session, while one is listed.
    fn opened(&self) -> Option<Opened> {
        let key = self.row.with(|row| row.as_ref().map(agent_line::key));
        key.map(|(via, session_id)| Opened { via, session_id })
    }

    /// Opens its chat, or closes it; nothing while its session is open in full.
    pub fn toggle(&self) {
        if self.open.get_untracked() {
            self.close();
        } else {
            self.show();
        }
    }

    /// Its key: as the line, but not under something open over the window.
    pub fn press(&self) {
        if !covered() {
            self.toggle();
        }
    }

    fn show(&self) {
        self.refused.set(None);
        if !self.full.get_untracked() && self.line.with_untracked(Option::is_some) {
            self.open.set(true);
        }
    }

    /// Closes its chat; the line has the keyboard back when the chat had it.
    pub fn close(&self) {
        let chat = document().query_selector(".agent-chat").ok().flatten();
        let inside = chat.zip(document().active_element());
        let had = inside.is_some_and(|(chat, focus)| chat.contains(Some(&focus)));
        self.open.set(false);
        if had {
            focus(".agent-line-open");
        }
    }

    /// Keeps where its chat was moved to.
    fn keep_place(&self) {
        if let Some((right, bottom)) = self.place.get_untracked()
            && self.keeps
            && let Some(storage) = storage()
        {
            let _ = storage.set_item(PLACE_KEPT, &format!("{right} {bottom}"));
        }
    }

    /// Answers `ask` with its choice `index`, in the session that asked.
    fn choose(&self, ask: Ask, index: u32) {
        let (refused, answering, line) = (self.refused, self.answering, self.line);
        let asked = Answers::Choices(ask.clone());
        refused.set(None);
        answering.set(true);
        let client = self.ctx.with_value(|ctx| ctx.client.clone());
        spawn_local(async move {
            let command = CommandBody::AnswerQuestion {
                session_id: ask.session_id,
                question_id: ask.question_id,
                answer: Answer::Choice { index },
                images: Vec::new(),
                files: Vec::new(),
            };
            // The window may be gone by the answer.
            if let Err(err) = client.send(ask.host_id, command).await
                // It says nothing of what the line asks by now.
                && line.try_get_untracked().flatten().is_some_and(|line| line.answers == asked)
            {
                let _ = refused.try_set(Some(err.to_string()));
            }
            let _ = answering.try_set(false);
        });
    }
}

/// Whether something shows over the window.
fn covered() -> bool {
    document().query_selector(OVER).ok().flatten().is_some()
}

/// Keeps `text` in this browser, with whom it is of: another person who signs in here later
/// does not get it, and signing out of the last machine, which closes the window, forgets it.
fn keep_draft(machines: RwSignal<Vec<Machine>>, text: RwSignal<String>) {
    let people = Memo::new(move |_| {
        machines.with(|machines| -> Vec<PersonId> {
            let people = machines.iter().filter_map(|m| m.person_id.clone());
            people.collect()
        })
    });
    let read_it = StoredValue::new(false);
    Effect::new(move |_| {
        let words = text.get();
        let Some(person) = people.with(|people| people.first().cloned()) else {
            return;
        };
        if !read_it.get_value() {
            read_it.set_value(true);
            let kept = read(DRAFT).unwrap_or_default();
            if let Some((of, kept)) = kept.split_once('\n')
                && words.is_empty()
                && !kept.is_empty()
                && people.with_untracked(|people| people.iter().any(|one| one.as_str() == of))
            {
                text.set(kept.to_owned());
                return;
            }
        }
        // Private browsing may refuse it: it holds for this page only.
        if let Some(storage) = storage() {
            let _ = if words.is_empty() {
                storage.remove_item(DRAFT)
            } else {
                storage.set_item(DRAFT, &format!("{person}\n{words}"))
            };
        }
    });
    on_cleanup(|| {
        if let Some(storage) = storage() {
            let _ = storage.remove_item(DRAFT);
        }
    });
}

/// Streams the agent's session and its `helpers`', each folded as it goes.
fn follow_sessions(
    ctx: &Ctx,
    agent: Memo<Option<Key>>,
    helpers: Memo<Vec<Key>>,
) -> RwSignal<HashMap<Key, Session>> {
    let sessions = RwSignal::new(HashMap::<Key, Session>::new());
    let streams = StoredValue::new(HashMap::<Key, AbortHandle>::new());
    let client = ctx.client.clone();
    Effect::new(move |_| {
        let wanted: Vec<Key> = agent.get().into_iter().chain(helpers.get()).collect();
        let mut now = streams.with_value(Clone::clone);
        now.retain(|key, stream| {
            let stays = wanted.contains(key);
            if !stays {
                stream.abort();
                sessions.update(|sessions| drop(sessions.remove(key)));
            }
            stays
        });
        for key in wanted {
            if now.contains_key(&key) {
                continue;
            }
            // A machine taken off this browser meanwhile has none.
            let Ok(subscription) = client.subscribe_session(key.0.clone(), key.1.clone()) else {
                continue;
            };
            let (abort, registration) = AbortHandle::new_pair();
            let of = key.clone();
            let follow = async move {
                while let Some(update) = subscription.next().await {
                    // What streams now says nothing the line shows.
                    if update.events.is_empty() {
                        continue;
                    }
                    let folded = sessions.try_update(|sessions| {
                        sessions.entry(of.clone()).or_default().apply(&update);
                    });
                    if folded.is_none() {
                        break;
                    }
                }
            };
            spawn_local(Abortable::new(follow, registration).map(drop));
            now.insert(key, abort);
        }
        streams.set_value(now);
    });
    on_cleanup(move || {
        streams.with_value(|streams| streams.values().for_each(AbortHandle::abort));
    });
    sessions
}

/// What the hub the person's agent lives on last said of it: asked when the hub connects,
/// whenever the agent's session changes, or its title, as on a rename, and since nothing tells
/// of the rest, as why none runs: with each page opened, as its chat opens, and as the hub's
/// machines come and go. One request at a time: what changes meanwhile asks once more. It
/// stays while that hub is away.
fn follow_hub(
    ctx: &Ctx,
    hub: Memo<Option<HostId>>,
    row: Memo<Option<SessionRow>>,
    visits: Signal<()>,
    open: RwSignal<bool>,
) -> RwSignal<Option<PersonalAgent>> {
    let said = RwSignal::new(None::<PersonalAgent>);
    let of = StoredValue::new(None::<HostId>);
    let (waits, missed) = (StoredValue::new(false), StoredValue::new(false));
    let again = RwSignal::new(0u32);
    let listed = Memo::new(move |_| {
        row.with(|row| row.as_ref().map(|row| (row.id.clone(), row.title.clone())))
    });
    let machines = ctx.machines;
    let hosts = Memo::new(move |_| {
        machines.with(|machines| lists::agent_hub(machines).map(agent_line::online_hosts))
    });
    let client = ctx.client.clone();
    Effect::new(move |_| {
        listed.track();
        visits.track();
        open.track();
        hosts.track();
        again.track();
        let Some(asked) = hub.get() else {
            return;
        };
        if of.with_value(|of| of.as_ref() != Some(&asked)) {
            of.set_value(Some(asked.clone()));
            said.set(None);
        }
        if waits.get_value() {
            missed.set_value(true);
            return;
        }
        waits.set_value(true);
        let client = client.clone();
        spawn_local(async move {
            let answer = client
                .send(asked.clone(), CommandBody::GetPersonalAgent)
                .await;
            if let Ok(CommandResult::PersonalAgent { agent }) = answer
                && of.try_with_value(|of| of.as_ref() == Some(&asked)) == Some(true)
            {
                let _ = said.try_set(Some(agent));
            }
            // The window may be gone by the answer.
            let _ = waits.try_set_value(false);
            if missed.try_update_value(std::mem::take) == Some(true) {
                let _ = again.try_update(|again| *again = again.wrapping_add(1));
            }
        });
    });
    said
}

/// How many sessions the agent follows, as its hub's ledger has it: asked when the agent is
/// first listed, each time its turn ends and as its hub is back, one request at a time.
fn follow_ledger(
    ctx: &Ctx,
    hub: Memo<Option<HostId>>,
    agent: Memo<Option<Key>>,
    ended: Memo<Option<Seq>>,
) -> RwSignal<usize> {
    let following = RwSignal::new(0);
    let waits = RwSignal::new(false);
    let last = StoredValue::new(None::<LedgerAsked>);
    let was_away = StoredValue::new(false);
    let client = ctx.client.clone();
    Effect::new(move |_| {
        let (hub, agent, ended) = (hub.get(), agent.get(), ended.get());
        let Some(hub) = hub else {
            // Its tasks may change while it is away.
            was_away.set_value(true);
            return;
        };
        let (Some(agent), Some(ended)) = (agent, ended) else {
            return;
        };
        if waits.get() {
            return;
        }
        let asked = Some((hub.clone(), agent, ended));
        let before = last.get_value();
        if before == asked && !was_away.get_value() {
            return;
        }
        was_away.set_value(false);
        if before.is_some_and(|(before, ..)| before != hub) {
            following.set(0);
        }
        last.set_value(asked);
        waits.set(true);
        let client = client.clone();
        spawn_local(async move {
            // When it fails, as on an older hub, the line keeps what it last said.
            let answer = client.send(hub, CommandBody::ListLedger).await;
            if let Ok(CommandResult::Ledger { entries }) = answer {
                let _ = following.try_set(herder_agent_line::following(&entries));
            }
            let _ = waits.try_set(false);
        });
    });
    following
}

/// The agent's mark, wherever it is named: a filled round letter in the accent, where an
/// ordinary session has an outlined state.
#[component]
pub fn AgentMark(#[prop(into)] name: Signal<String>) -> impl IntoView {
    let letter = move || {
        let first = name.with(|name| name.trim().chars().next());
        first.map_or_else(|| "A".to_owned(), |first| first.to_uppercase().collect())
    };
    view! { <span class="agent-mark" aria-hidden="true">{letter}</span> }
}

fn tone_class(tone: Tone) -> &'static str {
    match tone {
        Tone::Attention => "attention",
        Tone::Error => "error",
        Tone::Primary => "primary",
        Tone::Tertiary => "tertiary",
    }
}

/// The line: the agent's mark with what it needs, its name, how things stand, and the answers
/// to a simple question. It opens the chat, and closes it. A narrow window leaves out the name
/// and the answers, which the chat has.
// screen: personal-agent-row
#[component]
pub fn AgentLine(agent: MyAgent) -> impl IntoView {
    let name = Signal::derive(move || agent.name.get().unwrap_or_default());
    // With no request of its own, the line names the oldest ask on the hubs' list, with its
    // answers or Open (docs/specs/asks.md).
    let asks = use_context::<Asks>();
    let named = Memo::new(move |_| {
        let free = agent
            .line
            .with(|line| line.as_ref().map(|l| l.badge.is_none()))?;
        free.then(|| asks?.oldest()).flatten()
    });
    let line = Memo::new(move |_| {
        let line = agent.line.get()?;
        Some(match named.get() {
            Some((ask, error)) => Line {
                tone: if error.is_some() {
                    Tone::Error
                } else {
                    Tone::Attention
                },
                text: error.unwrap_or_else(|| format!("{}: {}", ask.title(), ask.line())),
                badge: Some(Badge::NeedsYou),
                answers: Answers::None,
            },
            None => line,
        })
    });
    // Each part follows its own piece, so the line keeps the keyboard while its words change.
    let shows = Memo::new(move |_| line.with(Option::is_some));
    let part = move |of: fn(&Line) -> String| {
        move || line.with(|line| line.as_ref().map(of).unwrap_or_default())
    };
    let badge = Memo::new(move |_| line.with(|line| line.as_ref()?.badge));
    let badge = move || {
        let (class, words, glyph) = match badge.get()? {
            Badge::NeedsYou => ("needs-you", "Needs you", "circle-alert"),
            Badge::Error => ("failed", "Error", "x"),
        };
        Some(view! {
            <span class=format!("agent-badge {class}") role="img" aria-label=words title=words><Icon name=glyph /></span>
        })
    };
    let answers = Memo::new(move |_| line.with(|line| Some(line.as_ref()?.answers.clone())));
    let named_ask =
        Memo::new(move |_| named.with(|named| named.as_ref().map(|(ask, _)| ask.clone())));
    let answers = move || {
        if let (Some(ask), Some(asks)) = (named_ask.get(), asks) {
            return view! { <AskAnswers asks=asks ask=ask class="secondary small" line=true /> }
                .into_any();
        }
        match answers.get() {
        None | Some(Answers::None) => ().into_any(),
        Some(Answers::Chat(label)) => view! {
            <button class="secondary small" data-action="agent-answer" on:click=move |_| agent.show()>
                {label}
            </button>
        }
        .into_any(),
        Some(Answers::Choices(ask)) => (0u32..)
            .zip(ask.choices.clone())
            .map(|(index, choice)| {
                let ask = ask.clone();
                view! {
                    <button
                        class="secondary small"
                        data-action="agent-choice"
                        prop:disabled=move || agent.answering.get()
                        on:click=move |_| agent.choose(ask.clone(), index)
                    >
                        {choice}
                    </button>
                }
            })
            .collect_view()
            .into_any(),
    }
    };
    view! {
        <Show when=move || shows.get()>
            <div class="agent-line">
                {move || agent.refused.get().map(|why| view! {
                    <p class="agent-refused error" role="alert">{why}</p>
                })}
                <button
                    class="agent-line-open"
                    data-action="agent-chat"
                    aria-expanded=move || agent.open.get().to_string()
                    on:click=move |_| agent.toggle()
                >
                    <span class="agent-corner">
                        <AgentMark name=name />
                        {badge}
                    </span>
                    <span class="agent-line-name">{name}</span>
                    <span class=move || format!("agent-line-text {}", part(|line| tone_class(line.tone).to_owned())())>
                        {part(|line| line.text.clone())}
                    </span>
                </button>
                <span class="agent-line-answers">{answers}</span>
            </div>
        </Show>
    }
}

/// The chat: over the page from the line, a sheet in a narrow window. The agent's session as
/// anywhere else under a header of its own, which moves it; while none runs, why, and a box that
/// keeps what is written. `behind` names the page behind it; `open` opens a session in full.
// screen: personal-agent-chat
#[component]
pub fn AgentChat(
    ctx: Ctx,
    agent: MyAgent,
    behind: Memo<Option<String>>,
    open: Callback<Opened>,
) -> impl IntoView {
    let root = NodeRef::<leptos::html::Section>::new();
    let name = Signal::derive(move || agent.name.get().unwrap_or_default());
    // Escape closes it, also from its composer, unless something over the window or the
    // composer's own list took the key.
    let escape = window_event_listener(leptos::ev::keydown, move |ev| {
        let on_page = root.get_untracked().is_some_and(|root| root.is_connected());
        if on_page
            && ev.key() == "Escape"
            && !ev.is_composing()
            && !ev.default_prevented()
            && !covered()
        {
            ev.prevent_default();
            agent.close();
        }
    });
    on_cleanup(move || escape.remove());
    // Open, it takes the keyboard.
    Effect::new(move |_| {
        if agent.open.get() {
            request_animation_frame(|| focus(".agent-chat textarea"));
        }
    });
    let session = Memo::new(move |_| agent.opened());
    let show = Callback::new(move |opened: Opened| {
        agent.close();
        open.run(opened);
    });
    let body = move || match session.get() {
        Some(opened) => view! {
            <SessionView
                ctx=ctx.clone()
                opened=opened
                agent=agent
                back=Callback::new(move |()| agent.close())
                open=show
                chat=InChat { behind, added: agent.page }
            />
        }
        .into_any(),
        None => view! { <NoAgent agent=agent /> }.into_any(),
    };
    // Dragging the header moves it. The styles hold it whole in the window, whatever its size.
    let grabbed = StoredValue::new(None::<Grabbed>);
    let grab = move |ev: web_sys::PointerEvent| {
        let on_button = ev
            .target()
            .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
            .is_some_and(|on| on.closest("button").ok().flatten().is_some());
        let Some(chat) = root
            .get_untracked()
            .filter(|_| ev.button() == 0 && !on_button)
        else {
            return;
        };
        let sheet = web_sys::window()
            .and_then(|window| window.match_media("(max-width: 720px)").ok().flatten())
            .is_some_and(|narrow| narrow.matches());
        let Some(within) = chat.offset_parent().filter(|_| !sheet) else {
            return;
        };
        if let Some(header) = ev.current_target() {
            let header: web_sys::Element = header.unchecked_into();
            let _ = header.set_pointer_capture(ev.pointer_id());
        }
        let (at, within) = (
            chat.get_bounding_client_rect(),
            within.get_bounding_client_rect(),
        );
        grabbed.set_value(Some(Grabbed {
            pointer: (f64::from(ev.client_x()), f64::from(ev.client_y())),
            place: (within.right() - at.right(), within.bottom() - at.bottom()),
            room: (within.width() - at.width(), within.height() - at.height()),
        }));
    };
    let drag = move |ev: web_sys::PointerEvent| {
        // Closed while it was dragged, the chat never heard the button go up.
        if ev.buttons() == 0 {
            grabbed.set_value(None);
        }
        if let Some(from) = grabbed.get_value() {
            let to = from.moved(f64::from(ev.client_x()), f64::from(ev.client_y()));
            if to != from.place {
                agent.place.set(Some(to));
            }
        }
    };
    let drop_it = move |_: web_sys::PointerEvent| {
        if grabbed.get_value().is_some() {
            grabbed.set_value(None);
            agent.keep_place();
        }
    };
    let away = move |of: fn((f64, f64)) -> f64| {
        move || agent.place.get().map(|place| format!("{}px", of(place)))
    };
    view! {
        <Show when=move || agent.open.get()>
            <div class="agent-scrim" on:click=move |_| agent.close()></div>
            <section
                class="agent-chat"
                node_ref=root
                aria-label=move || format!("{}, your agent", name.get())
                style:--agent-right=away(|place| place.0)
                style:--agent-bottom=away(|place| place.1)
            >
                <header
                    class="pane-header agent-header"
                    on:pointerdown=grab
                    on:pointermove=drag
                    on:pointerup=drop_it
                    on:pointercancel=drop_it
                >
                    <AgentMark name=name />
                    <div class="session-heading">
                        <h1>{name}</h1>
                        <p class="status-line secondary-text">{PLACE}</p>
                    </div>
                    <div class="header-actions">
                        {move || session.get().map(|opened| view! {
                            <button
                                class="icon-button"
                                title="Open in full"
                                aria-label="Open in full"
                                data-action="agent-full"
                                on:click=move |_| show.run(opened.clone())
                            >
                                <Icon name="maximize-2" />
                            </button>
                        })}
                        <button
                            class="icon-button"
                            title="Close"
                            aria-label="Close"
                            data-action="agent-close"
                            on:click=move |_| agent.close()
                        >
                            <Icon name="x" />
                        </button>
                    </div>
                </header>
                {body.clone()}
            </section>
        </Show>
    }
}

/// The chat's header under the pointer, as it was taken.
#[derive(Clone, Copy)]
struct Grabbed {
    pointer: (f64, f64),
    /// How far the chat's right and bottom were from the window's.
    place: (f64, f64),
    /// The furthest they can be.
    room: (f64, f64),
}

impl Grabbed {
    /// Where the chat is with the pointer at `x`, `y`.
    fn moved(&self, x: f64, y: f64) -> (f64, f64) {
        (
            (self.place.0 + self.pointer.0 - x)
                .min(self.room.0)
                .max(0.0),
            (self.place.1 + self.pointer.1 - y)
                .min(self.room.1)
                .max(0.0),
        )
    }
}

/// The place `kept` says, if it says one.
fn read_place(kept: &str) -> Option<(f64, f64)> {
    let (right, bottom) = kept.split_once(' ')?;
    let far = |text: &str| text.parse::<f64>().ok().filter(|far| far.is_finite());
    Some((far(right)?, far(bottom)?))
}

/// Gives the first element `selector` matches the keyboard.
fn focus(selector: &str) {
    let found = document().query_selector(selector).ok().flatten();
    if let Some(found) = found.and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok()) {
        let _ = found.focus();
    }
}

/// The chat while no agent runs: the line's words, and a box that keeps the person's.
#[component]
fn NoAgent(agent: MyAgent) -> impl IntoView {
    let name = move || agent.name.get().unwrap_or_default();
    let says = move || {
        agent.line.with(|line| {
            let line = line.as_ref()?;
            Some(view! {
                <p class=format!("agent-line-text {}", tone_class(line.tone))>{line.text.clone()}</p>
            })
        })
    };
    let root = NodeRef::<leptos::html::Div>::new();
    let error = RwSignal::new(None::<String>);
    catch_images(root, agent.images, error);
    view! {
        <div class="no-agent">
            {says}
            <p class="secondary-text">{move || herder_agent_line::kept_words(&name())}</p>
        </div>
        <div class="session-foot">
            <div class="composer" node_ref=root>
                {move || error.get().map(|error| view! { <p class="composer-error error">{error}</p> })}
                <Thumbnails images=agent.images />
                <textarea
                    class="prompt"
                    rows="3"
                    aria-label="Message"
                    placeholder=move || herder_agent_line::placeholder(&name())
                    prop:value=move || agent.text.get()
                    on:input=move |ev| agent.text.set(event_target_value(&ev))
                ></textarea>
                <div class="composer-row">
                    <div class="composer-menus"></div>
                    <button
                        class="send"
                        disabled
                        title="Nothing can be sent while your agent does not run"
                        aria-label="Send"
                    >
                        <Icon name="arrow-up" />
                    </button>
                </div>
            </div>
        </div>
    }
}
