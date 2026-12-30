//! A session's artifacts: each inline in the transcript, and the viewer. A picture shows at the
//! transcript's width, never enlarged, with one quiet line under it; a page with a public link
//! shows as the hub's preview of it. The web app renders none itself, so without a link a page
//! is that line alone. An artifact published again shows at its newest version, with its
//! earlier ones a menu away; where an earlier one was published, a quiet line stays.
//!
//! The viewer fills the window. A picture fits it, zooms with the wheel, a pinch or a double
//! click, and pans by dragging; other artifacts show as the hub's preview page of them, or
//! without a link as their machine's bytes (a picture, a recording, text) with Download.
//! Escape closes it.

use leptos::prelude::*;

use crate::fetch::{self, Fetched};
use crate::session::Artifact;
use crate::session_view::Here;
use crate::transcript::{
    self, ArtifactKind, caption, latest, link, meta, pan_at, same, sharing, title, version_of,
    versions, zoomed,
};

fn icon(kind: ArtifactKind) -> &'static str {
    match kind {
        ArtifactKind::Image => "▨",
        ArtifactKind::Video => "▶",
        ArtifactKind::Page => "◧",
        ArtifactKind::Pdf => "▤",
        ArtifactKind::Text => "≣",
        ArtifactKind::File => "▢",
    }
}

/// An artifact the agent published, inline in the transcript: the newest version of it in
/// full, an earlier one as a quiet line.
// screen: artifacts
#[component]
pub fn ArtifactCard(here: Here, at: usize, artifact: Artifact) -> impl IntoView {
    let artifacts = here.live.artifacts;
    let shown = artifact.clone();
    let number = Memo::new(move |_| artifacts.with(|all| version_of(all, &shown)));
    move || {
        let (number, count) = number.get();
        let artifact = artifact.clone();
        if number < count {
            let id = artifact.attachment.attachment_id.clone();
            let key = id.to_string();
            view! {
                <div class="entry artifact-earlier secondary-text" data-entry=at data-artifact=key>
                    <button class="link-button" on:click=move |_| here.ui.viewer.set(Some(id.clone()))>
                        {title(&artifact)}
                    </button>
                    {format!(" · version {number} of {count}, updated below")}
                </div>
            }
            .into_any()
        } else {
            view! { <Inline here=here at=at artifact=artifact count=count /> }.into_any()
        }
    }
}

/// The newest version of an artifact: its picture or preview, and its caption.
#[component]
fn Inline(here: Here, at: usize, artifact: Artifact, count: usize) -> impl IntoView {
    let kind = transcript::artifact_kind(&artifact.name);
    let id = artifact.attachment.attachment_id.clone();
    let open = {
        let id = id.clone();
        move || here.ui.viewer.set(Some(id.clone()))
    };
    let name = artifact.title.clone();
    let media = match (kind, link(&artifact)) {
        (ArtifactKind::Image, _) => {
            let file = here.files.get(&id);
            let open = open.clone();
            Some(
                view! {
                    <button class="artifact-media" title=format!("Open {}", title(&artifact)) on:click=move |_| open()>
                        {move || match file.get() {
                            Fetched::Ready { url, .. } => view! { <img src=url alt=name.clone() /> }.into_any(),
                            Fetched::Loading => view! { <span class="artifact-placeholder"><span class="spinner" aria-hidden="true"></span></span> }.into_any(),
                            Fetched::Missing(why) => view! { <span class="artifact-placeholder secondary-text">{why}</span> }.into_any(),
                        }}
                    </button>
                }
                .into_any(),
            )
        }
        // The hub's preview page, live; a click opens it in the viewer.
        (ArtifactKind::Page, Some(url)) => {
            let open = open.clone();
            Some(
                view! {
                    <div class="artifact-media artifact-page">
                        <iframe src=url title=name.clone() tabindex="-1" sandbox="allow-scripts allow-same-origin"></iframe>
                        <button class="artifact-page-cover" aria-label=format!("Open {}", title(&artifact)) on:click=move |_| open()></button>
                    </div>
                }
                .into_any(),
            )
        }
        _ => None,
    };
    let bare = media.is_none();
    view! {
        <figure class="entry artifact" class:bare=bare data-entry=at data-artifact=id.to_string()>
            {media}
            <Caption here=here artifact=artifact count=count />
        </figure>
    }
}

/// One quiet line: what it is, which version, and its actions.
#[component]
fn Caption(here: Here, artifact: Artifact, count: usize) -> impl IntoView {
    let kind = transcript::artifact_kind(&artifact.name);
    let id = artifact.attachment.attachment_id.clone();
    let more = RwSignal::new(false);
    let link = link(&artifact);
    let file = here.files.get(&id);
    let name = artifact.name.clone();
    let opened = id.clone();
    let open = move || here.ui.viewer.set(Some(opened.clone()));
    let text = caption(&artifact);
    let glyph =
        matches!(kind, ArtifactKind::Image) || matches!(kind, ArtifactKind::Page) && link.is_some();
    let versions = (count > 1).then(|| view! { <Versions here=here artifact=artifact.clone() /> });
    let new_tab = link.clone().map(|url| {
        view! {
            <a class="icon-button quiet" href=url target="_blank" rel="noopener" title="Open in a new tab" aria-label="Open in a new tab" data-action="open-link">
                <span aria-hidden="true">"↗"</span>
            </a>
        }
    });
    let copy = link.clone().map(|link| {
        view! {
            <button role="menuitem" data-action="copy-link" on:click=move |_| {
                more.set(false);
                fetch::copy(&link);
            }>"Copy link"</button>
        }
    });
    let download = move || match file.get() {
        Fetched::Ready { url, .. } => Some(view! {
            <a role="menuitem" href=url download=name.clone() data-action="download" on:click=move |_| more.set(false)>"Download"</a>
        }),
        _ => None,
    };
    let title_text = text.clone();
    view! {
        <figcaption class="artifact-caption">
            {(!glyph).then(|| view! { <span class="artifact-glyph" aria-hidden="true">{icon(kind)}</span> })}
            <button class="artifact-caption-text" title=title_text on:click={
                let open = open.clone();
                move |_| open()
            }>{text}</button>
            {versions}
            {new_tab}
            <div class="menu-anchor">
                <button
                    class="icon-button quiet"
                    title="More"
                    aria-label="More"
                    aria-expanded=move || more.get().to_string()
                    data-action="artifact-more"
                    on:click=move |_| more.update(|open| *open = !*open)
                >
                    <span aria-hidden="true">"⋯"</span>
                </button>
                <Show when=move || more.get()>
                    <div class="menu" role="menu">
                        <button role="menuitem" data-action="open" on:click={
                            let open = open.clone();
                            move |_| {
                                more.set(false);
                                open();
                            }
                        }>"Open"</button>
                        {copy.clone()}
                        {download.clone()}
                    </div>
                </Show>
            </div>
        </figcaption>
    }
}

/// "Version 3 of 3", which opens a menu of the artifact's versions, newest first; one opens in
/// the viewer.
#[component]
fn Versions(here: Here, artifact: Artifact) -> impl IntoView {
    let open = RwSignal::new(false);
    let artifacts = here.live.artifacts;
    let shown = artifact.clone();
    let label = move || {
        let (number, count) = artifacts.with(|all| version_of(all, &shown));
        format!("Version {number} of {count}")
    };
    let items = move || {
        let all = artifacts.get();
        let found = versions(&all, &artifact);
        let count = found.len();
        found
            .into_iter()
            .enumerate()
            .rev()
            .map(|(at, version)| {
                let id = version.attachment.attachment_id.clone();
                let current = here.ui.viewer.get().as_ref() == Some(&id);
                let label = if at + 1 == count {
                    format!("Version {} · latest · {}", at + 1, meta(&version))
                } else {
                    format!("Version {} · {}", at + 1, meta(&version))
                };
                view! {
                    <button role="menuitemradio" aria-checked=current.to_string() data-version=at + 1 on:click=move |_| {
                        open.set(false);
                        here.ui.viewer.set(Some(id.clone()));
                    }>{label}</button>
                }
            })
            .collect_view()
    };
    view! {
        <div class="menu-anchor">
            <button
                class="artifact-versions secondary-text"
                aria-expanded=move || open.get().to_string()
                aria-haspopup="menu"
                data-action="versions"
                on:click=move |_| open.update(|o| *o = !*o)
            >
                {label}
                <span aria-hidden="true">" ▾"</span>
            </button>
            {move || open.get().then(|| view! { <div class="menu" role="menu">{items.clone()}</div> })}
        </div>
    }
}

/// A picture's zoom in the viewer: fitting, or at a scale of its own, moved by `pan`.
#[derive(Clone, Copy)]
struct Zoom {
    scale: RwSignal<Option<f64>>,
    pan: RwSignal<(f64, f64)>,
    stage: NodeRef<leptos::html::Div>,
    img: NodeRef<leptos::html::Img>,
    /// The pointers down on the stage, for dragging and pinching.
    pointers: StoredValue<Vec<(i32, f64, f64)>>,
}

impl Zoom {
    fn new() -> Self {
        Self {
            scale: RwSignal::new(None),
            pan: RwSignal::new((0.0, 0.0)),
            stage: NodeRef::new(),
            img: NodeRef::new(),
            pointers: StoredValue::new(Vec::new()),
        }
    }

    fn reset(self) {
        self.scale.set(None);
        self.pan.set((0.0, 0.0));
    }

    /// The scale that fits the picture, never above actual size, and the scale it shows at.
    fn scales(self) -> Option<(f64, f64)> {
        let (img, stage) = (self.img.get_untracked()?, self.stage.get_untracked()?);
        let (w, h) = (
            f64::from(img.natural_width()),
            f64::from(img.natural_height()),
        );
        let (sw, sh) = (
            f64::from(stage.client_width()),
            f64::from(stage.client_height()),
        );
        if w <= 0.0 || h <= 0.0 || sw <= 0.0 || sh <= 0.0 {
            return None;
        }
        let fit = (sw / w).min(sh / h).min(1.0);
        Some((fit, self.scale.get_untracked().unwrap_or(fit)))
    }

    /// The point at client `x`, `y`, from the stage's center.
    fn centered(self, x: f64, y: f64) -> (f64, f64) {
        self.stage.get_untracked().map_or((0.0, 0.0), |stage| {
            let rect = stage.get_bounding_client_rect();
            (
                x - rect.left() - rect.width() / 2.0,
                y - rect.top() - rect.height() / 2.0,
            )
        })
    }

    /// Zooms by `factor` around `cursor`, from the stage's center.
    fn by(self, factor: f64, cursor: (f64, f64)) {
        let Some((fit, scale)) = self.scales() else {
            return;
        };
        match zoomed(scale, fit, factor) {
            Some(next) => {
                let pan = self.pan.get_untracked();
                self.pan.set(pan_at(pan, cursor, scale, next));
                self.scale.set(Some(next));
            }
            None => self.reset(),
        }
    }

    /// Zooms to `to`, around the center.
    fn to(self, to: f64) {
        if let Some((_, scale)) = self.scales() {
            self.by(to / scale, (0.0, 0.0));
        }
    }
}

/// The picture in the viewer, which zooms and pans.
#[component]
fn ZoomPicture(zoom: Zoom, url: String, name: String) -> impl IntoView {
    let wheel = move |ev: web_sys::WheelEvent| {
        ev.prevent_default();
        // A pinch on a touchpad comes as a wheel with Ctrl, in small steps.
        let speed = if ev.ctrl_key() { 0.01 } else { 0.002 };
        let cursor = zoom.centered(f64::from(ev.client_x()), f64::from(ev.client_y()));
        zoom.by((-ev.delta_y() * speed).exp(), cursor);
    };
    let down = move |ev: web_sys::PointerEvent| {
        if let Some(stage) = zoom.stage.get_untracked() {
            let _ = stage.set_pointer_capture(ev.pointer_id());
        }
        let point = (
            ev.pointer_id(),
            f64::from(ev.client_x()),
            f64::from(ev.client_y()),
        );
        zoom.pointers.update_value(|p| p.push(point));
    };
    let up = move |ev: web_sys::PointerEvent| {
        zoom.pointers
            .update_value(|p| p.retain(|(id, ..)| *id != ev.pointer_id()));
    };
    let moved = move |ev: web_sys::PointerEvent| {
        let (x, y) = (f64::from(ev.client_x()), f64::from(ev.client_y()));
        let before = zoom.pointers.get_value();
        let Some(at) = before.iter().position(|(id, ..)| *id == ev.pointer_id()) else {
            return;
        };
        zoom.pointers
            .update_value(|p| p[at] = (ev.pointer_id(), x, y));
        match before.as_slice() {
            [(_, bx, by)] => {
                if zoom.scale.get_untracked().is_some() {
                    zoom.pan.update(|(px, py)| {
                        *px += x - bx;
                        *py += y - by;
                    });
                }
            }
            [a, b] => {
                let after = zoom.pointers.get_value();
                let gap = |p: &[(i32, f64, f64)]| (p[0].1 - p[1].1).hypot(p[0].2 - p[1].2);
                let (old, new) = (gap(&[*a, *b]), gap(&after));
                if old > 0.0 {
                    let mid = (
                        (after[0].1 + after[1].1) / 2.0,
                        (after[0].2 + after[1].2) / 2.0,
                    );
                    zoom.by(new / old, zoom.centered(mid.0, mid.1));
                }
            }
            _ => {}
        }
    };
    let double = move |ev: web_sys::MouseEvent| {
        let cursor = zoom.centered(f64::from(ev.client_x()), f64::from(ev.client_y()));
        match zoom.scales() {
            Some((_, scale)) if zoom.scale.get_untracked().is_none() => {
                zoom.by((1.0 / scale).max(2.0), cursor);
            }
            _ => zoom.reset(),
        }
    };
    let style = move || match zoom.scale.get() {
        None => String::new(),
        Some(scale) => {
            let (x, y) = zoom.pan.get();
            let (w, h) = zoom
                .img
                .get()
                .map_or((0, 0), |img| (img.natural_width(), img.natural_height()));
            format!(
                "max-width:none;max-height:none;width:{}px;height:{}px;transform:translate(calc(-50% + {x}px), calc(-50% + {y}px))",
                f64::from(w) * scale,
                f64::from(h) * scale,
            )
        }
    };
    view! {
        <div
            class="zoom-stage"
            class:zoomed=move || zoom.scale.get().is_some()
            node_ref=zoom.stage
            on:wheel=wheel
            on:pointerdown=down
            on:pointermove=moved
            on:pointerup=up
            on:pointercancel=up
            on:dblclick=double
        >
            <img node_ref=zoom.img src=url alt=name style=style draggable="false" />
        </div>
    }
}

/// The zoom buttons: out, the scale (actual size), in, and fit.
#[component]
fn ZoomButtons(zoom: Zoom) -> impl IntoView {
    let label = move || match zoom.scale.get() {
        None => "Fit".to_owned(),
        Some(scale) => format!("{}%", (scale * 100.0).round()),
    };
    view! {
        <div class="zoom-buttons">
            <button class="icon-button" title="Zoom out" aria-label="Zoom out" data-action="zoom-out" on:click=move |_| zoom.by(1.0 / 1.25, (0.0, 0.0))>"−"</button>
            <button class="zoom-level secondary-text" title="Actual size" data-action="actual-size" on:click=move |_| zoom.to(1.0)>{label}</button>
            <button class="icon-button" title="Zoom in" aria-label="Zoom in" data-action="zoom-in" on:click=move |_| zoom.by(1.25, (0.0, 0.0))>"+"</button>
            <button class="icon-button" title="Fit" aria-label="Fit" data-action="zoom-fit" prop:disabled=move || zoom.scale.get().is_none() on:click=move |_| zoom.reset()>"⤢"</button>
        </div>
    }
}

/// The viewer: the artifact over the whole window, with the session's others a step away, its
/// versions, and its link and file.
#[component]
pub fn ArtifactViewer(here: Here) -> impl IntoView {
    let (ui, artifacts) = (here.ui, here.live.artifacts);
    let close = move || ui.viewer.set(None);
    let escape = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.key() == "Escape" && ui.viewer.get_untracked().is_some() && !ev.default_prevented() {
            ev.prevent_default();
            ev.stop_propagation();
            close();
        }
    });
    on_cleanup(move || escape.remove());
    let zoom = Zoom::new();
    // Another artifact shows fitting.
    Effect::new(move |_| {
        ui.viewer.track();
        zoom.reset();
    });
    move || {
        let id = ui.viewer.get()?;
        let all = artifacts.get();
        let artifact = all
            .iter()
            .find(|a| a.attachment.attachment_id == id)?
            .clone();
        let list = latest(&all);
        let at = list.iter().position(|a| same(a, &artifact))?;
        let (_, count) = version_of(&all, &artifact);
        let kind = transcript::artifact_kind(&artifact.name);
        let link = link(&artifact);
        let step = |to: Option<usize>| {
            let target = to
                .and_then(|to| list.get(to))
                .map(|a| a.attachment.attachment_id.clone());
            move |_| {
                if let Some(target) = target.clone() {
                    ui.viewer.set(Some(target));
                }
            }
        };
        let stepping = (list.len() > 1).then(|| {
            view! {
                <button class="icon-button" title="Previous artifact" aria-label="Previous artifact" prop:disabled=at == 0 on:click=step(at.checked_sub(1))>
                    "‹"
                </button>
                <button class="icon-button" title="Next artifact" aria-label="Next artifact" prop:disabled=at + 1 == list.len() on:click=step(Some(at + 1))>
                    "›"
                </button>
            }
        });
        let file = here.files.get(&artifact.attachment.attachment_id);
        let shown = file.clone();
        let name = artifact.name.clone();
        let download = move || {
            match file.get() {
            Fetched::Ready { url, .. } => view! {
                <a class="button secondary" href=url download=name.clone() data-action="download">"Download"</a>
            }
            .into_any(),
            _ => view! { <button class="secondary" disabled=true>"Download"</button> }.into_any(),
        }
        };
        let copy = {
            let link = link.clone();
            let tip = match (&artifact.url, &link) {
                (_, Some(_)) => "Copy link",
                (Some(_), None) => "The link expired",
                (None, None) => "Private: no public link",
            };
            view! {
                <button class="secondary" title=tip prop:disabled=link.is_none() on:click=move |_| {
                    if let Some(link) = &link {
                        fetch::copy(link);
                    }
                }>
                    "Copy link"
                </button>
            }
        };
        let open = link.clone().map(|url| view! {
            <a class="button secondary" href=url target="_blank" rel="noopener" data-action="open-link">"Open in a new tab"</a>
        });
        let picture = kind == ArtifactKind::Image;
        let body = match (&link, kind) {
            // The hub's preview page, which renders it as anyone with the link sees it.
            (Some(url), ArtifactKind::Page | ArtifactKind::Pdf) => view! {
                <iframe class="artifact-frame" src=url.clone() title=artifact.title.clone() sandbox="allow-scripts allow-same-origin allow-popups"></iframe>
            }
            .into_any(),
            _ => view! { <Shown file=shown.clone() kind=kind name=artifact.name.clone() zoom=zoom /> }.into_any(),
        };
        let title = title(&artifact);
        let versions =
            (count > 1).then(|| view! { <Versions here=here artifact=artifact.clone() /> });
        Some(view! {
            <div class="viewer artifact-viewer" class:picture=picture role="dialog" aria-modal="true" aria-label=title.clone()>
                <header class="viewer-head">
                    {stepping}
                    <div class="viewer-title">
                        <h2>{title.clone()}</h2>
                        <p class="secondary-text">{format!("{} · {}", meta(&artifact), sharing(&artifact))}</p>
                    </div>
                    {versions}
                    {picture.then(|| view! { <ZoomButtons zoom=zoom /> })}
                    <div class="viewer-actions">
                        {open}
                        {copy}
                        {download}
                    </div>
                    <button class="icon-button" aria-label="Close" title="Close (Esc)" on:click=move |_| close()>"×"</button>
                </header>
                <div class="viewer-body">{body}</div>
            </div>
        })
    }
}

/// The artifact's own bytes: a picture, a recording, text, or what it is with Download.
#[component]
fn Shown(
    file: ArcRwSignal<Fetched>,
    kind: ArtifactKind,
    name: String,
    zoom: Zoom,
) -> impl IntoView {
    move || {
        match file.get() {
        Fetched::Loading => view! { <p class="status"><span class="spinner" aria-hidden="true"></span>"Loading…"</p> }.into_any(),
        Fetched::Missing(why) => view! {
            <div class="empty">
                <p><strong>"This artifact cannot be shown"</strong></p>
                <p class="secondary-text">{why}</p>
            </div>
        }
        .into_any(),
        Fetched::Ready { url, text, .. } => match (kind, text) {
            (ArtifactKind::Image, _) => view! { <ZoomPicture zoom=zoom url=url name=name.clone() /> }.into_any(),
            (ArtifactKind::Video, _) => view! { <video class="artifact-video" src=url controls=true></video> }.into_any(),
            (_, Some(text)) => view! { <pre class="artifact-text mono">{text}</pre> }.into_any(),
            _ => view! {
                <div class="empty">
                    <p class="artifact-icon big" aria-hidden="true">{icon(kind)}</p>
                    <p><strong>{name.clone()}</strong></p>
                    <p class="secondary-text">"This project's artifacts get no public link: download it to open it."</p>
                </div>
            }
            .into_any(),
        },
    }
    }
}
