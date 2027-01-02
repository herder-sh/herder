//! The composer (`ComposerBox`): the prompt, the images attached to it, the model menu and
//! send, which turns into stop while a turn runs with an empty prompt. A session and a draft
//! use it alike; what sending does is theirs.

use herder_client_core::catalog_entry;
use herder_protocol::{
    Account, AccountId, IMAGE_MEDIA_TYPES, Image, MAX_IMAGE_BYTES, PermissionMode, Provider,
    SessionSkill,
};
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::JsCast;

use crate::fetch;
use crate::icon::Icon;
use crate::session::{MODES, mode_description, mode_label};
use crate::skill_picker::{self, SkillPicker};
use crate::starting;

/// An image attached to the prompt, with its file's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attached {
    pub name: String,
    pub image: Image,
}

/// The composer: `text` and `images` are the prompt, which `send` takes; `error` shows above
/// it. While `running`, an empty prompt's button is stop, which runs `stop`. Typing `$` offers
/// `skills`. `page` is what the attach menu offers besides images, which `add_page` adds.
/// Images also come by paste and by a drop anywhere on the session around it. The model menu
/// goes in as its children.
// screen: composer
#[component]
pub fn Composer(
    text: RwSignal<String>,
    images: RwSignal<Vec<Attached>>,
    error: RwSignal<Option<String>>,
    #[prop(into)] running: Signal<bool>,
    #[prop(into)] disabled: Signal<bool>,
    #[prop(into)] placeholder: Signal<String>,
    send: Callback<()>,
    stop: Callback<()>,
    #[prop(optional, into)] skills: Option<Signal<Vec<SessionSkill>>>,
    #[prop(optional, into)] page: Option<Signal<Option<String>>>,
    #[prop(optional)] add_page: Option<Callback<String>>,
    children: Children,
) -> impl IntoView {
    let closed = RwSignal::new(None::<String>);
    let offered = skill_picker::shown(text, skills.unwrap_or_default(), closed);
    let prompt = NodeRef::<leptos::html::Textarea>::new();
    let choose = Callback::new(move |name: String| {
        text.update(|text| *text = starting::complete(text, &name));
        if let Some(prompt) = prompt.get_untracked() {
            let _ = prompt.focus();
        }
    });
    let empty = move || text.with(|text| text.trim().is_empty()) && images.with(Vec::is_empty);
    let stops = move || running.get() && empty();
    let submit = move || {
        if disabled.get_untracked() {
            return;
        }
        if stops() {
            stop.run(());
        } else if !empty() {
            send.run(());
        }
    };
    let keydown = move |ev: web_sys::KeyboardEvent| {
        // While skills are offered, Return or Tab takes the first and Escape closes the list.
        let first = offered.with_untracked(|offered| offered.first().map(|s| s.name.clone()));
        if let Some(first) = first {
            match ev.key().as_str() {
                "Enter" | "Tab" if !ev.shift_key() && !ev.is_composing() => {
                    ev.prevent_default();
                    choose.run(first);
                    return;
                }
                "Escape" => {
                    ev.prevent_default();
                    closed.set(Some(text.get_untracked()));
                    return;
                }
                _ => {}
            }
        }
        // Return sends; Shift-Return, or Return while an input method composes, is a newline.
        if ev.key() == "Enter" && !ev.shift_key() && !ev.is_composing() {
            ev.prevent_default();
            if !empty() {
                submit();
            }
        }
    };
    let attach = move |ev: leptos::ev::Event| {
        let Some(input) = ev
            .target()
            .and_then(|target| target.dyn_into::<web_sys::HtmlInputElement>().ok())
        else {
            return;
        };
        let files: Vec<web_sys::File> = input
            .files()
            .map(|list| (0..list.length()).filter_map(|at| list.get(at)).collect())
            .unwrap_or_default();
        input.set_value("");
        take(files, images, error);
    };
    let root = NodeRef::<leptos::html::Div>::new();
    catch_images(root, images, error);

    let picker = NodeRef::<leptos::html::Input>::new();
    let pick = move || {
        if let Some(picker) = picker.get_untracked() {
            picker.click();
        }
    };
    let offers = move || page.and_then(|page| page.get());
    let menu = RwSignal::new(false);
    let attaching = NodeRef::<leptos::html::Div>::new();
    let elsewhere = window_event_listener(leptos::ev::pointerdown, move |ev| {
        let on = ev
            .target()
            .and_then(|on| on.dyn_into::<web_sys::Node>().ok());
        let inside = attaching
            .get_untracked()
            .is_some_and(|attaching| attaching.contains(on.as_ref()));
        if menu.get_untracked() && !inside {
            menu.set(false);
        }
    });
    on_cleanup(move || elsewhere.remove());
    // The menu has the keyboard while it shows, and the prompt after it.
    let first = NodeRef::<leptos::html::Button>::new();
    Effect::new(move |_| {
        if let Some(first) = first.get() {
            request_animation_frame(move || drop(first.focus()));
        }
    });
    let back = move || {
        if let Some(prompt) = prompt.get_untracked() {
            let _ = prompt.focus();
        }
    };
    let attach_menu = move || {
        offers().filter(|_| menu.get()).map(|page| {
            let words = herder_agent_line::this_page(&page);
            view! {
                <div class="attach-menu" role="menu" aria-label="Attach">
                    <button
                        node_ref=first
                        role="menuitem"
                        data-action="attach-images"
                        on:click=move |_| {
                            menu.set(false);
                            back();
                            pick();
                        }
                    >
                        "Images…"
                    </button>
                    <button
                        role="menuitem"
                        data-action="attach-page"
                        on:click=move |_| {
                            menu.set(false);
                            if let Some(add_page) = add_page {
                                add_page.run(page.clone());
                            }
                            back();
                        }
                    >
                        {words}
                    </button>
                </div>
            }
        })
    };
    view! {
        <div class="composer" node_ref=root>
            {move || error.get().map(|error| view! { <p class="composer-error error">{error}</p> })}
            <Thumbnails images=images />
            <SkillPicker shown=offered choose=choose />
            <textarea
                node_ref=prompt
                class="prompt"
                rows="1"
                placeholder=move || placeholder.get()
                aria-label="Message"
                prop:value=move || text.get()
                prop:disabled=move || disabled.get()
                on:input=move |ev| text.set(event_target_value(&ev))
                on:keydown=keydown
            ></textarea>
            <div class="composer-row">
                <div
                    class="attaching"
                    node_ref=attaching
                    on:keydown=move |ev| {
                        if ev.key() == "Escape" && menu.get_untracked() {
                            ev.prevent_default();
                            menu.set(false);
                            back();
                        }
                    }
                    on:focusout=move |ev| {
                        let to = ev.related_target().and_then(|to| to.dyn_into::<web_sys::Node>().ok());
                        let left = attaching.get_untracked().zip(to).is_some_and(|(attaching, to)| !attaching.contains(Some(&to)));
                        if left {
                            menu.set(false);
                        }
                    }
                >
                    <input
                        node_ref=picker
                        type="file"
                        accept=IMAGE_MEDIA_TYPES.join(",")
                        multiple
                        hidden
                        on:change=attach
                    />
                    <button
                        class="icon-button attach"
                        data-action="attach"
                        title=move || if offers().is_some() { "Attach" } else { "Attach images" }
                        aria-label=move || if offers().is_some() { "Attach" } else { "Attach images" }
                        aria-haspopup=move || offers().map(|_| "menu")
                        aria-expanded=move || offers().map(|_| menu.get().to_string())
                        on:click=move |_| {
                            if offers().is_some() {
                                menu.update(|menu| *menu = !*menu);
                            } else {
                                pick();
                            }
                        }
                    >
                        <Icon name="plus" />
                    </button>
                    {attach_menu}
                </div>
                <div class="composer-menus">{children()}</div>
                <button
                    class="send"
                    class:stop=stops
                    data-action=move || if stops() { "stop" } else { "send" }
                    title=move || if stops() { "Stop" } else { "Send" }
                    aria-label=move || if stops() { "Stop" } else { "Send" }
                    prop:disabled=move || disabled.get() || (empty() && !running.get())
                    on:click=move |_| submit()
                >
                    {move || if stops() { view! { <Icon name="square" class="stop" /> } } else { view! { <Icon name="arrow-up" /> } }}
                </button>
            </div>
        </div>
    }
}

/// Attaches to `images` what is pasted for the composer `root`, or dropped anywhere on the session
/// or chat around it.
pub fn catch_images(
    root: NodeRef<leptos::html::Div>,
    images: RwSignal<Vec<Attached>>,
    error: RwSignal<Option<String>>,
) {
    // One that does not show, as under a terminal, takes nothing.
    let shown = |root: NodeRef<leptos::html::Div>| {
        root.get_untracked().filter(|root| root.offset_height() > 0)
    };
    // A paste with the keyboard in no field goes to the agent's chat while it is open, else to
    // the page's composer.
    let paste = window_event_listener(leptos::ev::paste, move |ev| {
        let Some(root) = shown(root).filter(|_| !ev.default_prevented()) else {
            return;
        };
        if ev.target().is_some_and(|on| in_reach(&root, &on))
            && let Some(files) = ev.clipboard_data().and_then(|data| pasted_images(&data))
        {
            ev.prevent_default();
            take(files, images, error);
        }
    });
    on_cleanup(move || paste.remove());
    let dropped = move |ev: &web_sys::DragEvent| {
        let root = shown(root)?;
        let data = ev.data_transfer().filter(|_| !ev.default_prevented())?;
        let on = ev.target()?.dyn_into::<web_sys::Node>().ok()?;
        let files = data.types().includes(&"Files".into(), 0);
        (files && around(&root).contains(Some(&on))).then_some(data)
    };
    // Without this the browser opens the file instead.
    let over = window_event_listener(leptos::ev::dragover, move |ev| {
        if let Some(data) = dropped(&ev) {
            ev.prevent_default();
            data.set_drop_effect("copy");
        }
    });
    on_cleanup(move || over.remove());
    let put = window_event_listener(leptos::ev::drop, move |ev| {
        if let Some(data) = dropped(&ev) {
            ev.prevent_default();
            take(files_of(&data), images, error);
        }
    });
    on_cleanup(move || put.remove());
}

/// The images attached to a prompt, each with a button that takes it off.
#[component]
pub fn Thumbnails(images: RwSignal<Vec<Attached>>) -> impl IntoView {
    let each = move |(at, attached): (usize, Attached)| {
        let url = fetch::blob_url(&attached.image.data.0, &attached.image.media_type).ok();
        if let Some(url) = url.clone() {
            on_cleanup(move || drop(web_sys::Url::revoke_object_url(&url)));
        }
        let remove = move |_| {
            images.update(|images| {
                if at < images.len() {
                    images.remove(at);
                }
            });
        };
        view! {
            <span class="attachment" title=attached.name.clone()>
                // Dragged, it would come back as a file.
                <img src=url alt=attached.name.clone() draggable="false" />
                <button
                    class="chip-remove"
                    title="Remove"
                    aria-label="Remove image"
                    on:click=remove
                >
                    <Icon name="x" />
                </button>
            </span>
        }
    };
    view! {
        <Show when=move || images.with(|images| !images.is_empty())>
            <div class="attachments">
                {move || images.get().into_iter().enumerate().map(each).collect_view()}
            </div>
        </Show>
    }
}

/// The session `composer` belongs to, or the agent's chat with its header: a drop on it is the
/// composer's.
fn around(composer: &web_sys::Element) -> web_sys::Element {
    [".agent-chat", ".session-view"]
        .into_iter()
        .find_map(|around| composer.closest(around).ok().flatten())
        .unwrap_or_else(|| composer.clone())
}

/// Whether a paste at `on` is for `composer`: on what is around it but another field, or, with
/// the keyboard nowhere, for the one in front.
fn in_reach(composer: &web_sys::Element, on: &web_sys::EventTarget) -> bool {
    let Some(on) = on.dyn_ref::<web_sys::Element>() else {
        return false;
    };
    if on.tag_name() == "BODY" {
        let find = |selector| document().query_selector(selector).ok().flatten();
        let over = find(".sheet-backdrop, .viewer, .dialog").is_some();
        return !over && find(".agent-chat").is_none_or(|chat| chat.contains(Some(composer)));
    }
    let field = on.closest("input, textarea, [contenteditable], .terminal");
    match field.ok().flatten() {
        Some(field) => composer.contains(Some(&field)),
        None => around(composer).contains(Some(on)),
    }
}

/// The files in `data`.
fn files_of(data: &web_sys::DataTransfer) -> Vec<web_sys::File> {
    let list = data.files();
    let files = list.map(|list| (0..list.length()).filter_map(|at| list.get(at)).collect());
    files.unwrap_or_default()
}

/// The files pasted, when one is an image. Text copied from a document brings a picture of
/// itself along; it pastes as text.
fn pasted_images(data: &web_sys::DataTransfer) -> Option<Vec<web_sys::File>> {
    let has = |kind| {
        data.get_data(kind)
            .is_ok_and(|text| !text.trim().is_empty())
    };
    let files = files_of(data);
    let image = files.iter().any(|file| file.type_().starts_with("image/"));
    (image && !(has("text/plain") && has("text/html"))).then_some(files)
}

/// Attaches the images among `files`, and says why another is not. The view may be gone by the
/// time they are read, while the agent's prompt stays.
fn take(
    files: Vec<web_sys::File>,
    images: RwSignal<Vec<Attached>>,
    error: RwSignal<Option<String>>,
) {
    spawn_local(async move {
        for file in files {
            match read_image(&file).await {
                Ok(image) => {
                    let name = file.name();
                    let _ = images.try_update(|images| images.push(Attached { name, image }));
                }
                Err(why) => {
                    let _ = error.try_set(Some(why));
                }
            }
        }
    });
}

/// The image `file`, when it is one a prompt can carry.
async fn read_image(file: &web_sys::File) -> Result<Image, String> {
    let name = file.name();
    let media_type = file.type_();
    if !IMAGE_MEDIA_TYPES.contains(&media_type.as_str()) {
        return Err(format!("{name} is not a PNG, JPEG, GIF or WebP image."));
    }
    if file.size() > MAX_IMAGE_BYTES as f64 {
        return Err(format!(
            "{name} is over {} MB.",
            MAX_IMAGE_BYTES / 1024 / 1024
        ));
    }
    let buffer = wasm_bindgen_futures::JsFuture::from(file.array_buffer())
        .await
        .map_err(|_| format!("Cannot read {name}."))?;
    Ok(Image {
        media_type,
        data: herder_protocol::Bytes(js_sys::Uint8Array::new(&buffer).to_vec()),
    })
}

/// A provider's name, as the catalog gives it.
pub fn provider_name(provider: &Provider) -> String {
    catalog_entry(provider).map_or_else(
        || provider.as_str().to_owned(),
        |entry| entry.display_name.to_owned(),
    )
}

/// The account, model and permission mode menu (`ModelPicker`): a chip with the model's
/// name that opens the menu. `accounts` are the machine's; picking one, a model or a mode runs
/// `pick_account`, `pick_model` or `pick_mode`.
// screen: model-picker
#[component]
pub fn ModelPicker(
    #[prop(into)] accounts: Signal<Vec<Account>>,
    #[prop(into)] account: Signal<Option<AccountId>>,
    #[prop(into)] model: Signal<String>,
    #[prop(into)] mode: Signal<PermissionMode>,
    pick_account: Callback<Account>,
    pick_model: Callback<String>,
    pick_mode: Callback<PermissionMode>,
) -> impl IntoView {
    let open = RwSignal::new(false);
    let current = move || {
        let account = account.get();
        accounts.with(|accounts| {
            accounts
                .iter()
                .find(|a| Some(&a.account_id) == account.as_ref())
                .cloned()
        })
    };
    let chip = move || {
        let model = model.get();
        let account = current().map(|a| a.label);
        match (model.is_empty(), account) {
            (false, _) => model,
            (true, Some(label)) => label,
            (true, None) => "Pick an account".to_owned(),
        }
    };
    let account_options = move || {
        let picked = account.get();
        accounts
            .get()
            .into_iter()
            .map(|a| {
                let id = a.account_id.to_string();
                let selected = Some(&a.account_id) == picked.as_ref();
                let label = format!("{} · {}", a.label, provider_name(&a.provider));
                view! { <option value=id selected=selected>{label}</option> }
            })
            .collect_view()
    };
    let on_account = move |ev: leptos::ev::Event| {
        let id = event_target_value(&ev);
        let picked = accounts.with_untracked(|accounts| {
            accounts
                .iter()
                .find(|a| a.account_id.as_str() == id)
                .cloned()
        });
        if let Some(picked) = picked {
            pick_account.run(picked);
        }
    };
    let mode_options = move || {
        let picked = mode.get();
        MODES
            .iter()
            .map(|&m| {
                view! {
                    <label class="mode" title=mode_description(m)>
                        <input
                            type="radio"
                            name="permission-mode"
                            value=crate::session::mode_name(m)
                            prop:checked=m == picked
                            on:change=move |_| pick_mode.run(m)
                        />
                        <span class="mode-name">{mode_label(m)}</span>
                        <span class="mode-description secondary-text">{mode_description(m)}</span>
                    </label>
                }
            })
            .collect_view()
    };
    view! {
        <div class="model-picker">
            <button
                class="chip model-chip"
                data-action="model-menu"
                aria-expanded=move || open.get().to_string()
                on:click=move |_| open.update(|open| *open = !*open)
            >
                <span class="chip-text">{chip}</span>
                <Icon name="chevron-down" class="chip-chevron" />
            </button>
            <Show when=move || open.get()>
                <div class="picker-panel" role="dialog" aria-label="Account, model and permissions">
                    <label for="picker-account">"Account"</label>
                    <select id="picker-account" name="account" on:change=on_account>
                        {move || current().is_none().then(|| view! { <option value="" selected>"Pick an account"</option> })}
                        {account_options}
                    </select>
                    <label for="picker-model">"Model"</label>
                    <input
                        id="picker-model"
                        name="model"
                        placeholder="The account's default"
                        prop:value=move || model.get()
                        on:change=move |ev| pick_model.run(event_target_value(&ev).trim().to_owned())
                    />
                    <fieldset class="modes">
                        <legend>"Permissions"</legend>
                        {mode_options}
                    </fieldset>
                    <button class="secondary" on:click=move |_| open.set(false)>"Done"</button>
                </div>
            </Show>
        </div>
    }
}
