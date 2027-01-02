//! The window's lists as the Mac's draw them: a list's sort menu, its sections of tasks, a
//! project's tasks and Chats, the line that says open
//! work waits on an offline machine, and the demo's band.

use herder_protocol::Timestamp;
use leptos::prelude::*;
use wasm_bindgen::JsValue;

use crate::app::Ctx;
use crate::asks::HubAsk;
use crate::asks_view::{AskRow, Asks};
use crate::board::TaskRow;
use crate::icon::Icon;
use crate::lists::{self, Listed, Sort};
use crate::session_view::Opened;
use crate::shell::NeedsYouCount;

/// Where the Board's sort is kept in this browser, and a project's list's and Chats'.
pub const BOARD_SORT: &str = "herder.boardSort";
pub const SESSIONS_SORT: &str = "herder.sessionsSort";

/// The sort kept under `key`, else the default.
pub fn kept_sort(key: &str) -> Sort {
    storage()
        .and_then(|storage| storage.get_item(key).ok().flatten())
        .and_then(|title| Sort::named(&title))
        .unwrap_or_default()
}

/// Keeps `sort` under `key`; a browser that keeps nothing sorts by the default next time.
pub fn keep_sort(key: &str, sort: Sort) {
    if let Some(storage) = storage() {
        // Private browsing may refuse it: the sort holds for this page only.
        let _ = storage.set_item(key, sort.title());
    }
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

/// The day `at` falls on, in the browser's time zone: "Today", "Yesterday", the weekday within
/// a week, else the date.
pub fn day(at: Timestamp) -> String {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    const DAYS: [&str; 7] = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    // Milliseconds since 1970 fit an f64 exactly for any date a session has.
    let then = js_sys::Date::new(&JsValue::from_f64(at.as_millisecond() as f64));
    let now = js_sys::Date::new_0();
    let midnight = |date: &js_sys::Date| {
        js_sys::Date::new_with_year_month_day(
            date.get_full_year(),
            i32::try_from(date.get_month()).unwrap_or_default(),
            i32::try_from(date.get_date()).unwrap_or_default(),
        )
        .get_time()
    };
    // Whole days between the two midnights; a day of a clock change is an hour short or long.
    let ago = ((midnight(&now) - midnight(&then)) / 86_400_000.0).round() as i64;
    let month = MONTHS
        .get(usize::try_from(then.get_month()).unwrap_or_default())
        .copied()
        .unwrap_or_default();
    match ago {
        ..1 => "Today".to_owned(),
        1 => "Yesterday".to_owned(),
        2..7 => DAYS
            .get(usize::try_from(then.get_day()).unwrap_or_default())
            .copied()
            .unwrap_or_default()
            .to_owned(),
        _ if then.get_full_year() == now.get_full_year() => {
            format!("{month} {}", then.get_date())
        }
        _ => format!("{month} {}, {}", then.get_date(), then.get_full_year()),
    }
}

/// A list's sort menu: its choices, the one picked ticked.
// screen: board-sort
#[component]
pub fn SortMenu(sort: RwSignal<Sort>, choices: [Sort; 3]) -> impl IntoView {
    let options = choices
        .into_iter()
        .map(|choice| {
            view! {
                <option value=choice.title() selected=move || sort.get() == choice>
                    {choice.title()}
                </option>
            }
        })
        .collect_view();
    view! {
        <label class="sort-menu" title=move || format!("Sort the list: {}", sort.get().title())>
            <Icon name="arrow-up-down" class="sort-icon" />
            <span class="visually-hidden">"Sort by"</span>
            <select
                data-action="sort"
                aria-label="Sort by"
                prop:value=move || sort.get().title()
                on:change=move |ev| {
                    if let Some(picked) = Sort::named(&event_target_value(&ev))
                        .filter(|picked| choices.contains(picked))
                    {
                        sort.set(picked);
                    }
                }
            >
                {options}
            </select>
        </label>
    }
}

/// A list's tasks: each section under its heading.
/// `empty` says why there is nothing; nothing when it is empty itself.
#[component]
pub fn Tasks(
    listed: Memo<Listed>,
    open: Callback<Opened>,
    #[prop(into)] empty: Signal<&'static str>,
) -> impl IntoView {
    let sections = move || {
        let listed = listed.get();
        if listed.sections.is_empty() {
            let empty = empty.get();
            return (!empty.is_empty())
                .then(|| view! { <p class="empty">{empty}</p> })
                .into_any();
        }
        listed
            .sections
            .into_iter()
            .map(|section| {
                // Needs you carries its count: the attention dot, then the number.
                let count = if section.waiting {
                    section.tasks.len()
                } else {
                    0
                };
                let rows = section
                    .tasks
                    .into_iter()
                    .map(|(row, machine)| view! { <TaskRow row=row machine=machine open=open /> })
                    .collect_view();
                let heading = (!section.heading.is_empty()).then(|| {
                    view! {
                        <h2 class="section-heading">
                            {section.heading}
                            <NeedsYouCount count=count />
                        </h2>
                    }
                });
                view! {
                    <section class="board-section">
                        {heading}
                        <ul class="sessions card">{rows}</ul>
                    </section>
                }
            })
            .collect_view()
            .into_any()
    };
    view! {
        <div class="task-list">
            {sections}
        </div>
    }
}

/// A project's tasks, or the chats: its sort, then the asks of its sessions, answered in
/// place, then its tasks.
// screen: project-sessions
#[component]
pub fn ProjectSessions(
    listed: Memo<Listed>,
    sort: RwSignal<Sort>,
    open: Callback<Opened>,
    chats: bool,
    #[prop(optional)] asks: Option<Memo<Option<Vec<HubAsk>>>>,
) -> impl IntoView {
    let empty = if chats {
        "No chats yet. Start one with New session."
    } else {
        "No sessions in this project yet."
    };
    let shared = use_context::<Asks>();
    let asked = move || {
        let list = asks?.get().filter(|list| !list.is_empty())?;
        let shared = shared?;
        let rows = list
            .into_iter()
            .map(|ask| view! { <AskRow asks=shared ask=ask /> })
            .collect_view();
        Some(view! {
            <section class="board-section asks-section">
                <h2 class="section-heading">"Needs you"</h2>
                <ul class="sessions card">{rows}</ul>
            </section>
        })
    };
    let nothing = Memo::new(move |_| {
        listed.with(|l| l.sections.is_empty())
            && asks.is_none_or(|asks| asks.with(|a| a.as_ref().is_none_or(Vec::is_empty)))
    });
    let tasks_empty = move || if nothing.get() { empty } else { "" };
    view! {
        <div class="list-tools">
            <SortMenu sort=sort choices=Sort::SESSIONS />
        </div>
        {asked}
        <Tasks listed=listed open=open empty=Signal::derive(tasks_empty) />
    }
}

/// The one thing the sidebar says about the machines: that open work waits on one that is
/// offline; nothing while all is well. It opens that machine's page, or Machines for several.
// screen: stalled-work
#[component]
pub fn StalledWork(ctx: Ctx, open: Callback<Option<herder_protocol::HostId>>) -> impl IntoView {
    let machines = ctx.machines;
    let stalled = Memo::new(move |_| {
        machines.with(|machines| {
            let line = lists::stalled_line(machines)?;
            let one = match lists::stalled(machines).as_slice() {
                [(machine, _)] => Some(machine.host_id.clone()),
                _ => None,
            };
            Some((line, one))
        })
    });
    move || {
        stalled.get().map(|(line, one)| {
            view! {
                <button
                    class="stalled-work"
                    data-action="stalled-work"
                    title=line.clone()
                    on:click=move |_| open.run(one.clone())
                >
                    <span class="reach offline" aria-hidden="true"><Icon name="circle-dashed" /></span>
                    <span class="stalled-line">{line.clone()}</span>
                </button>
            }
        })
    }
}

/// The band across the top of the demo: that it is one, and the way out.
// screen: demo-banner
#[component]
pub fn DemoBanner(leave: Callback<()>) -> impl IntoView {
    view! {
        <div class="demo-banner" role="status">
            <span class="badge demo">"Demo"</span>
            <span class="secondary-text demo-text">"Sample machines and sessions, to look around."</span>
            <button class="secondary small" data-action="leave-demo" on:click=move |_| leave.run(())>
                "Leave demo"
            </button>
        </div>
    }
}
