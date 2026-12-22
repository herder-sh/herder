//! What the web app shows over a page, as the Mac shows a sheet: a dialog over a dimmed
//! window, which Escape, the close button or a click beside it closes. A narrow window shows it
//! from the bottom, full width, as the iPhone's. And the parts the people pages share.

use leptos::prelude::*;

/// A sheet titled `title`, over the page until `close` runs.
#[component]
pub fn Sheet(
    #[prop(into)] title: Signal<String>,
    #[prop(optional, into)] subtitle: Option<Signal<String>>,
    close: Callback<()>,
    /// Its `data-sheet`, which tests find it by.
    #[prop(into)]
    id: String,
    children: Children,
) -> impl IntoView {
    view! {
        <div
            class="sheet-backdrop"
            on:click=move |ev| {
                if ev.target() == ev.current_target() {
                    close.run(());
                }
            }
            on:keydown=move |ev| {
                if ev.key() == "Escape" {
                    close.run(());
                }
            }
        >
            <section class="sheet" role="dialog" aria-modal="true" aria-label=title data-sheet=id>
                <header class="sheet-header">
                    <div>
                        <h2>{title}</h2>
                        {subtitle.map(|s| view! { <p class="secondary-text">{s}</p> })}
                    </div>
                    <button class="close" aria-label="Close" data-action="close" on:click=move |_| close.run(())>
                        "×"
                    </button>
                </header>
                <div class="sheet-body">{children()}</div>
            </section>
        </div>
    }
}

/// A section's heading, with its count when it has one.
#[component]
pub fn SectionHead(
    #[prop(into)] title: String,
    #[prop(optional)] count: Option<usize>,
) -> impl IntoView {
    view! {
        <h2 class="section-head">
            {title}
            {count.map(|n| view! { <span class="count">{n}</span> })}
        </h2>
    }
}

/// A callout: what went wrong, what to do, or that all is well.
#[component]
pub fn Callout(
    /// `danger`, `warning` or `success`.
    tone: &'static str,
    #[prop(into)] title: String,
    #[prop(into)] message: String,
    #[prop(optional)] children: Option<Children>,
) -> impl IntoView {
    let role = if tone == "danger" { "alert" } else { "status" };
    view! {
        <div class=format!("callout {tone}") role=role>
            <strong>{title}</strong>
            <p>{message}</p>
            {children.map(|c| c())}
        </div>
    }
}

/// A round avatar with a person's initial.
#[component]
pub fn Avatar(#[prop(into)] name: String) -> impl IntoView {
    let initial = name
        .chars()
        .next()
        .map(|c| c.to_uppercase().collect::<String>())
        .unwrap_or_default();
    // A fill picked by the name, so one person keeps theirs.
    let hue = name
        .bytes()
        .fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(u32::from(b)))
        % 5;
    view! { <span class=format!("avatar fill-{hue}") aria-hidden="true">{initial}</span> }
}

/// A spinner and what is under way.
#[component]
pub fn Working(#[prop(into)] doing: String) -> impl IntoView {
    view! {
        <p class="status" role="status">
            <span class="spinner" aria-hidden="true"></span>
            {doing}
        </p>
    }
}

/// `text` as a QR code, to scan with a phone's camera.
#[component]
pub fn QrCode(#[prop(into)] text: String, #[prop(into)] label: String) -> impl IntoView {
    let svg = qr_svg(&text);
    view! { <div class="qr" role="img" aria-label=label inner_html=svg></div> }
}

/// `text` as an SVG QR code, black modules on white with the quiet zone; empty when too long.
fn qr_svg(text: &str) -> String {
    const QUIET: usize = 2;
    let Ok(code) = qrcode::QrCode::new(text.as_bytes()) else {
        return String::new();
    };
    let width = code.width();
    let side = width + 2 * QUIET;
    let mut path = String::new();
    for (index, color) in code.to_colors().iter().enumerate() {
        if *color == qrcode::Color::Dark {
            let (x, y) = (index % width + QUIET, index / width + QUIET);
            path.push_str(&format!("M{x} {y}h1v1h-1z"));
        }
    }
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {side} {side}\" \
         shape-rendering=\"crispEdges\"><rect width=\"{side}\" height=\"{side}\" fill=\"#fff\"/>\
         <path d=\"{path}\" fill=\"#000\"/></svg>"
    )
}

/// Copies `text` to the clipboard; a button that says so for a moment.
#[component]
pub fn CopyButton(
    #[prop(into)] text: Signal<String>,
    #[prop(into)] action: String,
) -> impl IntoView {
    let copied = RwSignal::new(false);
    let copy = move |_| {
        let Some(window) = web_sys::window() else {
            return;
        };
        let promise = window
            .navigator()
            .clipboard()
            .write_text(&text.get_untracked());
        copied.set(true);
        leptos::task::spawn_local(async move {
            let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
            gloo_timers::future::sleep(std::time::Duration::from_millis(1500)).await;
            copied.try_set(false);
        });
    };
    view! {
        <button class="secondary" data-action=action on:click=copy>
            {move || if copied.get() { "Copied" } else { "Copy link" }}
        </button>
    }
}
