//! The web app in a headless browser, against a real daemon with the fake adapter: a person
//! pastes the daemon's address and fingerprint on the welcome page, signs in with their
//! passkey, and sees the machine and its session in the window; opened again, the app shows
//! them without signing in. Then they start a session, send it a message, answer its approval
//! and its question, and watch its reply stream in. On the machine's page they add a public
//! address; under Providers they add an account through the provider's own login, which runs
//! on the machine, and remove it again from its page. An owner opens a terminal in the session,
//! types in it, resizes it and detaches from it; a member sees none, and is refused one.
//! With the daemon's hub added too, they add a Slack bot, whose tokens the app keeps on the
//! hub, then open a person's switches and add a fact to the bot's memory; they write a skill
//! and edit it; and they rename a project and give it a setup command on its settings page. On
//! the hub, its owner adds a provider login through the hub's proxy, and turns Scheduled jobs
//! on and adds a job. And they tour a session
//! with every part: its pull request, artifact, child and its report, sub-agent, checkpoints,
//! find, inspector, a message they queue and take back, and the secret its agent requests,
//! which they store on the hub. A person adds a project from the machine's folders, starts a
//! session in it with a skill, finds it under the project, and sorts the Board by project.
//! With no machine, a person explores the demo and leaves it.
//! The owner invites a member, who joins from another browser profile with a new passkey, and
//! approves a terminal's login code.
//!
//! The daemon is herder-client-core's `examples/browser_daemon.rs`, which a browser cannot
//! start: run it first and build this test with the `HERDER_BROWSER_*` lines it writes in the
//! environment, as `ci` does. Built without them, the test passes without connecting anywhere.
//! The passkey is the daemon's recorded test passkey, signed here as a platform authenticator on
//! `app.herder.sh` would, since WebAuthn for `herder.sh` works only on a `herder.sh` page.

#![cfg(target_arch = "wasm32")]

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use herder_client_core::{Client, Error, FleetMachine};
use herder_protocol::{
    AssertionResponse, CommandBody, CommandResult, ErrorCode, HostId, PASSKEY_RP_ID,
    PasskeyAssertion, PasskeyChallenge, PasskeyCreation, PasskeyRegistration, RegistrationResponse,
    SessionId, TerminalId,
};
use herder_web::{App, Passkeys};
use leptos::prelude::*;
use ring::digest::{SHA256, digest};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair};
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{Element, HtmlElement, HtmlInputElement, HtmlSelectElement, HtmlTextAreaElement};

wasm_bindgen_test_configure!(run_in_browser);

const TIMEOUT: Duration = Duration::from_secs(30);

/// What `browser_daemon` printed.
struct Daemon {
    tunnel: &'static str,
    fingerprint: &'static str,
    passkey: &'static str,
    member_passkey: &'static str,
    hub_tunnel: &'static str,
    hub_fingerprint: &'static str,
    session: &'static str,
    tour: &'static str,
    folders: &'static str,
}

fn daemon() -> Option<Daemon> {
    Some(Daemon {
        tunnel: option_env!("HERDER_BROWSER_TUNNEL")?,
        fingerprint: option_env!("HERDER_BROWSER_FINGERPRINT")?,
        passkey: option_env!("HERDER_BROWSER_PASSKEY")?,
        member_passkey: option_env!("HERDER_BROWSER_MEMBER_PASSKEY")?,
        hub_tunnel: option_env!("HERDER_BROWSER_HUB_TUNNEL")?,
        hub_fingerprint: option_env!("HERDER_BROWSER_HUB_FINGERPRINT")?,
        session: option_env!("HERDER_BROWSER_SESSION")?,
        tour: option_env!("HERDER_BROWSER_TOUR")?,
        folders: option_env!("HERDER_BROWSER_FOLDERS")?,
    })
}

/// Signs `challenge` with the passkey `exported` (`<credential id>.<PKCS#8 key>.<user
/// handle>`, each base64url), as a platform authenticator on `app.herder.sh` would.
fn assert(exported: &str, challenge: &PasskeyChallenge) -> PasskeyAssertion {
    let parts: Vec<Vec<u8>> = exported
        .split('.')
        .map(|part| URL_SAFE_NO_PAD.decode(part).unwrap())
        .collect();
    let [credential_id, pkcs8, user_handle] = &parts[..] else {
        panic!("not an exported passkey: {exported}");
    };
    let rng = SystemRandom::new();
    let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8, &rng).unwrap();
    let client_data = serde_json::to_vec(&serde_json::json!({
        "type": "webauthn.get",
        "challenge": challenge.challenge,
        "origin": "https://app.herder.sh",
        "crossOrigin": false,
    }))
    .unwrap();
    // The RP id hash; user present and verified, backup eligible and backed up; counter 0.
    let mut auth_data = digest(&SHA256, PASSKEY_RP_ID.as_bytes()).as_ref().to_vec();
    auth_data.push(0x01 | 0x04 | 0x08 | 0x10);
    auth_data.extend([0; 4]);
    let mut signed = auth_data.clone();
    signed.extend(digest(&SHA256, &client_data).as_ref());
    let signature = key.sign(&rng, &signed).unwrap();
    let id = URL_SAFE_NO_PAD.encode(credential_id);
    PasskeyAssertion {
        id: id.clone(),
        raw_id: id,
        response: AssertionResponse {
            client_data_json: URL_SAFE_NO_PAD.encode(client_data),
            authenticator_data: URL_SAFE_NO_PAD.encode(auth_data),
            signature: URL_SAFE_NO_PAD.encode(signature.as_ref()),
            user_handle: Some(URL_SAFE_NO_PAD.encode(user_handle)),
        },
        kind: "public-key".to_owned(),
    }
}

/// The daemon's recorded passkey; it makes none.
fn passkeys(exported: &'static str) -> Passkeys {
    Passkeys::new(
        move |challenge| Box::pin(async move { Ok(assert(exported, &challenge)) }),
        |_, _| Box::pin(async { Err("this test makes no passkey".to_owned()) }),
    )
}

/// The app over the browser profile `profile`, in a fresh element of the page.
fn mount(
    profile: &str,
    passkeys: Passkeys,
) -> (Element, leptos::mount::UnmountHandle<impl Mountable>) {
    let (root, handle, _) = mount_client(profile, passkeys);
    (root, handle)
}

/// [`mount`], with the app's client, which signs with `passkeys` as the app's does.
fn mount_client(
    profile: &str,
    passkeys: Passkeys,
) -> (
    Element,
    leptos::mount::UnmountHandle<impl Mountable>,
    Client,
) {
    let root = test_root();
    let client = Client::open_with_passkey(
        profile.to_owned(),
        "herder-web-test/0".into(),
        Arc::new(passkeys.clone()),
    )
    .unwrap();
    let app = client.clone();
    let handle = leptos::mount::mount_to(root.clone().unchecked_into::<HtmlElement>(), move || {
        view! { <App client=app passkeys=passkeys /> }
    });
    (root, handle, client)
}

/// [`mount_client`], its client holding loopback addresses back as the app's does while the
/// browser would ask the person to allow them.
fn mount_holding_loopback(
    profile: &str,
    passkeys: Passkeys,
) -> (
    Element,
    leptos::mount::UnmountHandle<impl Mountable>,
    Client,
) {
    let root = test_root();
    let client = Client::open_holding_loopback(
        profile.to_owned(),
        "herder-web-test/0".into(),
        Arc::new(passkeys.clone()),
    )
    .unwrap();
    let app = client.clone();
    let handle = leptos::mount::mount_to(root.clone().unchecked_into::<HtmlElement>(), move || {
        view! { <App client=app passkeys=passkeys loopback_held=true /> }
    });
    (root, handle, client)
}

/// A fresh element on the page to mount an app in.
fn test_root() -> Element {
    let document = web_sys::window().unwrap().document().unwrap();
    // A test that failed never unmounted its app. Taken off the page, the app leaves the
    // keys to this one: its shortcut listener answers only while its shell is on the page.
    let left = document.query_selector_all("[data-test-root]").unwrap();
    for at in 0..left.length() {
        if let Some(old) = left.item(at) {
            old.unchecked_into::<Element>().remove();
        }
    }
    let root = document.create_element("div").unwrap();
    root.set_attribute("data-test-root", "").unwrap();
    document.body().unwrap().append_child(&root).unwrap();
    root
}

/// The first element under `root` that `selector` matches, once there is one.
async fn find(root: &Element, selector: &str) -> Element {
    let started = js_sys::Date::now();
    loop {
        if let Some(found) = root.query_selector(selector).unwrap() {
            return found;
        }
        assert!(
            js_sys::Date::now() - started < TIMEOUT.as_millis() as f64,
            "no {selector} after {TIMEOUT:?}; the page: {}",
            root.inner_html()
        );
        gloo_timers::future::sleep(Duration::from_millis(50)).await;
    }
}

/// The first element under `root` that `selector` matches and whose text has `text`, once
/// there is one.
async fn find_text(root: &Element, selector: &str, text: &str) -> Element {
    let started = js_sys::Date::now();
    loop {
        let all = root.query_selector_all(selector).unwrap();
        for at in 0..all.length() {
            let Some(node) = all.item(at) else { continue };
            if node.text_content().unwrap_or_default().contains(text) {
                return node.unchecked_into();
            }
        }
        assert!(
            js_sys::Date::now() - started < TIMEOUT.as_millis() as f64,
            "no {selector} with {text:?} after {TIMEOUT:?}; the page: {}",
            root.inner_html()
        );
        gloo_timers::future::sleep(Duration::from_millis(50)).await;
    }
}

/// Once nothing under `root` matches `selector`.
async fn gone(root: &Element, selector: &str) {
    let started = js_sys::Date::now();
    while root.query_selector(selector).unwrap().is_some() {
        assert!(
            js_sys::Date::now() - started < TIMEOUT.as_millis() as f64,
            "{selector} still there after {TIMEOUT:?}; the page: {}",
            root.inner_html()
        );
        gloo_timers::future::sleep(Duration::from_millis(50)).await;
    }
}

/// Clicks the first element under `root` that `selector` matches, once there is one.
async fn click(root: &Element, selector: &str) {
    find(root, selector)
        .await
        .unchecked_into::<HtmlElement>()
        .click();
}

/// Signs in to the daemon on the welcome page, as a person pasting its address.
async fn sign_in(root: &Element, daemon: &Daemon) {
    paste(root, daemon.tunnel, daemon.fingerprint).await;
}

/// The field a link is pasted in: on the welcome page, under "Have a link?"; on Add machine,
/// at once.
async fn paste_field(root: &Element) -> Element {
    if root.query_selector("textarea#paste").unwrap().is_none()
        && let Some(have_link) = root
            .query_selector("button[data-action=have-link]")
            .unwrap()
    {
        have_link.unchecked_into::<HtmlElement>().click();
    }
    find(root, "textarea#paste").await
}

/// Signs in to the machine at `address` with `fingerprint`, on the welcome page or Add machine.
async fn paste(root: &Element, address: &str, fingerprint: &str) {
    type_into(&paste_field(root).await, address);
    type_into(&find(root, "input#fingerprint").await, fingerprint);
    click(root, "button[data-action=passkey]").await;
}

/// Types `text` into the field, as a person pasting it.
fn type_into(field: &Element, text: &str) {
    if let Some(area) = field.dyn_ref::<HtmlTextAreaElement>() {
        area.set_value(text);
    } else {
        field.unchecked_ref::<HtmlInputElement>().set_value(text);
    }
    let init = web_sys::EventInit::new();
    init.set_bubbles(true);
    let input = web_sys::Event::new_with_event_init_dict("input", &init).unwrap();
    field.dispatch_event(&input).unwrap();
}

#[wasm_bindgen_test]
async fn a_person_signs_in_with_a_passkey_and_sees_their_machine() {
    let Some(daemon) = daemon() else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    // A database of its own, so a run never finds an earlier one's machine.
    let profile = format!("herder-web-test-{}", js_sys::Date::now());

    let (root, handle) = mount(&profile, passkeys(daemon.passkey));
    sign_in(&root, &daemon).await;

    // The window lists the machine in the sidebar, and its session on the Board.
    let row = find(&root, "nav.sidebar .machines button[data-host]").await;
    assert_eq!(row.text_content().unwrap().trim(), "browser-test");
    let session = format!(".board-section [data-session=\"{}\"]", daemon.session);
    find(&root, &session).await;
    find(&root, "nav.sidebar .machines .reach.online").await;
    // And under its machine.
    click(&root, "nav.sidebar .machines button[data-host]").await;
    find(
        &root,
        &format!("section.machine [data-session=\"{}\"]", daemon.session),
    )
    .await;
    drop(handle);
    root.remove();

    // Opened again, the browser's profile has the machine: no sign-in.
    let (root, handle) = mount(&profile, passkeys(daemon.passkey));
    find(&root, &session).await;
    assert!(root.query_selector("textarea#paste").unwrap().is_none());
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn a_person_starts_a_session_answers_it_and_sees_its_reply_stream() {
    let Some(daemon) = daemon() else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let profile = format!("herder-web-session-{}", js_sys::Date::now());
    let (root, handle) = mount(&profile, passkeys(daemon.passkey));
    sign_in(&root, &daemon).await;
    find(&root, "nav.sidebar .machines .reach.online").await;

    // New session: a chat on the machine, on the account whose script this test follows.
    click(&root, "button[data-action=new-session]").await;
    click(&root, "button[data-target=\"chat:browser-host\"]").await;
    click(&root, "button[data-action=model-menu]").await;
    let account = find(&root, "select#picker-account").await;
    account
        .unchecked_ref::<HtmlSelectElement>()
        .set_value("account-2");
    fire(&account, "change");
    type_into(&find(&root, "textarea.prompt").await, "Run the tests.");
    // Send is enabled once the page has the prompt.
    click(&root, "button.send[data-action=send]:enabled").await;

    // The draft becomes the session: the message, then the tool call waiting on its approval.
    find_text(
        &root,
        ".session-view[data-session] .entry.user",
        "Run the tests.",
    )
    .await;
    find_text(&root, ".entry.tool", "cargo test").await;
    find_text(&root, ".request-card.approval", "Run cargo test").await;
    click(&root, ".request-card.approval button[data-action=allow]").await;

    // Allowed, the tool runs; then the agent asks.
    find(&root, ".entry.tool .tool-state.done").await;
    find_text(&root, ".request-card.question", "Which database").await;
    click(&root, ".request-card.question button[data-choice=\"1\"]").await;

    // The reply streams in, then stands in the transcript; the turn ends.
    find_text(&root, ".entry.assistant.streaming", "All tests pass").await;
    let reply = find_text(&root, ".entry.assistant:not(.streaming)", "on Postgres.").await;
    assert!(reply.inner_html().contains("<strong>Postgres</strong>"));
    find(&root, ".entry.turn-end").await;
    assert!(root.query_selector(".request-card").unwrap().is_none());
    find_text(&root, ".entry.notice", "allowed Bash").await;
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn an_owner_adds_a_public_address_on_the_machine_page() {
    let Some(daemon) = daemon() else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let profile = format!("herder-web-machine-{}", js_sys::Date::now());
    let (root, handle) = mount(&profile, passkeys(daemon.passkey));
    sign_in(&root, &daemon).await;
    find(&root, "nav.sidebar .machines .reach.online").await;
    click(&root, "nav.sidebar .machines button[data-host]").await;

    // The page says how this browser reaches the machine: through its tunnel.
    find_text(&root, ".connection-card .kv-row", "Tunnel · WebSocket").await;
    find(&root, ".link-quality .stats").await;

    // The machine has no public address yet; the owner adds one, and the machine keeps it.
    find_text(&root, ".public-addresses", "None yet").await;
    type_into(
        &find(&root, ".public-addresses input[name=public-address]").await,
        "box.example.com:7447",
    );
    click(&root, "button[data-action=add-public-address]:enabled").await;
    let added = find_text(&root, ".public-addresses [data-address]", "box.example.com").await;
    assert!(
        root.query_selector(".public-addresses .error")
            .unwrap()
            .is_none()
    );

    // Removed, it is gone again.
    added
        .query_selector("button")
        .unwrap()
        .unwrap()
        .unchecked_into::<HtmlElement>()
        .click();
    find_text(&root, ".public-addresses", "None yet").await;
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn an_owner_adds_an_account_through_the_providers_own_login() {
    let Some(daemon) = daemon() else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let profile = format!("herder-web-account-{}", js_sys::Date::now());
    let (root, handle) = mount(&profile, passkeys(daemon.passkey));
    sign_in(&root, &daemon).await;
    find(&root, "nav.sidebar .machines .reach.online").await;

    // Hub › Providers lists the machine's accounts by provider.
    click(&root, "button[data-action=hub]").await;
    click(&root, ".hub-tabs button[data-section=providers]").await;
    find_text(
        &root,
        ".provider[data-provider=fake] .session-title",
        "Account 1",
    )
    .await;

    // Add account: Codex, whose login the daemon fakes, on the machine, under a label.
    click(&root, "button[data-action=add-account]").await;
    let provider = find(&root, "select#account-provider").await;
    provider
        .unchecked_ref::<HtmlSelectElement>()
        .set_value("codex");
    fire(&provider, "change");
    find(
        &root,
        ".add-account .check-row[data-host=\"browser-host\"] input:checked",
    )
    .await;
    type_into(&find(&root, "input#account-label").await, "Web login");
    click(&root, "button[data-action=sign-in-account]:enabled").await;

    // The provider's own login runs on the machine: the page shows its link and the code it
    // asks for, and types the code back.
    let link = find_text(
        &root,
        ".login-panel a.login-link",
        "https://example.com/device",
    )
    .await;
    assert_eq!(link.get_attribute("target").as_deref(), Some("_blank"));
    find_text(&root, ".login-panel .login-output", "Code:").await;
    type_into(
        &find(&root, ".login-panel input[name=login-input]").await,
        "ABCD",
    );
    click(&root, "button[data-action=login-send]").await;
    find(&root, ".login-panel [data-state=done]").await;

    // The account joins the machine's list, and its page opens from it.
    let row = find_text(
        &root,
        ".provider[data-provider=codex] li[data-account]",
        "Web login",
    )
    .await;
    row.query_selector("button")
        .unwrap()
        .unwrap()
        .unchecked_into::<HtmlElement>()
        .click();
    find_text(&root, ".account-page .kv-row", "Provider login").await;

    // Removed from its page, it leaves the list; its login stays in Activity until cleared.
    click(&root, "button[data-action=remove-account]").await;
    click(&root, "button[data-action=confirm-remove]").await;
    find(&root, ".providers").await;
    let started = js_sys::Date::now();
    while root
        .query_selector(".provider[data-provider=codex]")
        .unwrap()
        .and_then(|list| list.text_content())
        .unwrap_or_default()
        .contains("Web login")
    {
        assert!(
            js_sys::Date::now() - started < TIMEOUT.as_millis() as f64,
            "the account stayed: {}",
            root.inner_html()
        );
        gloo_timers::future::sleep(Duration::from_millis(50)).await;
    }
    drop(handle);
    root.remove();
}

/// Fires `kind` on `element`, as the browser does once a person changed it.
fn fire(element: &Element, kind: &str) {
    let init = web_sys::EventInit::new();
    init.set_bubbles(true);
    let event = web_sys::Event::new_with_event_init_dict(kind, &init).unwrap();
    element.dispatch_event(&event).unwrap();
}

/// Styles the page as `index.html` does, for a test that lays it out.
fn styled() {
    let document = web_sys::window().unwrap().document().unwrap();
    if document.get_element_by_id("herder-css").is_some() {
        return;
    }
    let style = document.create_element("style").unwrap();
    style.set_id("herder-css");
    let css = [
        include_str!("../style.css"),
        include_str!("../session.css"),
        include_str!("../terminal.css"),
        include_str!("../session-parts.css"),
        include_str!("../lists.css"),
    ];
    style.set_text_content(Some(&css.concat()));
    document.head().unwrap().append_child(&style).unwrap();
}

/// Types `line` into the terminal of `root` and presses Enter.
fn type_line(root: &Element, line: &str) {
    let input = root.query_selector(".terminal-input").unwrap().unwrap();
    type_into(&input, line);
    let init = web_sys::KeyboardEventInit::new();
    init.set_key("Enter");
    init.set_bubbles(true);
    init.set_cancelable(true);
    let enter =
        web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init).unwrap();
    input.dispatch_event(&enter).unwrap();
}

/// The terminal's rows, as text.
fn terminal_rows(root: &Element) -> Vec<String> {
    let rows = root.query_selector_all(".terminal-row").unwrap();
    (0..rows.length())
        .filter_map(|at| rows.item(at)?.text_content())
        .collect()
}

/// The size the shell reports once asked with `stty size`, as `rows cols`, once it differs
/// from `not`.
async fn shell_size(root: &Element, not: Option<&str>) -> String {
    let started = js_sys::Date::now();
    type_line(root, "echo size=$(stty size)");
    loop {
        let size = terminal_rows(root)
            .iter()
            .rev()
            .find_map(|row| Some(row.trim_end().strip_prefix("size=")?.to_owned()))
            .filter(|size| size.starts_with(|c: char| c.is_ascii_digit()));
        if let Some(size) = size.filter(|size| Some(size.as_str()) != not) {
            return size;
        }
        assert!(
            js_sys::Date::now() - started < TIMEOUT.as_millis() as f64,
            "the shell never told its size; the terminal: {:#?}",
            terminal_rows(root)
        );
        gloo_timers::future::sleep(Duration::from_millis(50)).await;
    }
}

#[wasm_bindgen_test]
async fn an_owner_opens_types_in_resizes_and_detaches_a_terminal() {
    let Some(daemon) = daemon() else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let profile = format!("herder-web-terminal-{}", js_sys::Date::now());
    styled();
    let (root, handle) = mount(&profile, passkeys(daemon.passkey));
    sign_in(&root, &daemon).await;
    find(&root, "nav.sidebar .machines .reach.online").await;
    click(
        &root,
        &format!(
            ".board-section [data-session=\"{}\"] button",
            daemon.session
        ),
    )
    .await;

    // Terminal opens a shell in the session's worktree, with a fresh assertion by the passkey.
    click(&root, ".session-header button[data-action=terminal]").await;
    find(&root, ".terminal[data-state=attached]").await;
    let transcript = find(&root, ".session-view .transcript").await;
    assert!(
        transcript
            .unchecked_into::<HtmlElement>()
            .offset_parent()
            .is_none(),
        "the terminal shows in place of the transcript"
    );
    type_line(&root, "echo herder-$((6*7))");
    find_text(&root, ".terminal-row", "herder-42").await;

    // Narrower, the screen fits fewer columns, and the shell is told.
    let before = shell_size(&root, None).await;
    let screen = find(&root, ".terminal-screen").await;
    let fitted = screen.get_attribute("data-size").unwrap();
    screen
        .unchecked_ref::<HtmlElement>()
        .style()
        .set_property("max-width", &format!("{}px", screen.client_width() / 2))
        .unwrap();
    let started = js_sys::Date::now();
    while screen.get_attribute("data-size").unwrap() == fitted {
        assert!(
            js_sys::Date::now() - started < TIMEOUT.as_millis() as f64,
            "never refitted"
        );
        gloo_timers::future::sleep(Duration::from_millis(50)).await;
    }
    let after = shell_size(&root, Some(&before)).await;
    let cols = |size: &str| size.split(' ').nth(1).unwrap().parse::<u16>().unwrap();
    assert!(
        cols(&after) < cols(&before),
        "{after} is not narrower than {before}"
    );
    let (fit_cols, _) = screen
        .get_attribute("data-size")
        .unwrap()
        .split_once('x')
        .map(|(c, r)| (c.parse::<u16>().unwrap(), r.to_owned()))
        .unwrap();
    assert_eq!(cols(&after), fit_cols);

    // Chat detaches: the shell runs on, and Terminal attaches to it again, its output replayed.
    click(&root, ".session-header button[data-action=terminal]").await;
    let started = js_sys::Date::now();
    while root.query_selector(".terminal").unwrap().is_some() {
        assert!(
            js_sys::Date::now() - started < TIMEOUT.as_millis() as f64,
            "never detached"
        );
        gloo_timers::future::sleep(Duration::from_millis(50)).await;
    }
    find(&root, ".session-view:not(.terminal-open) .transcript").await;
    click(&root, ".session-header button[data-action=terminal]").await;
    find(&root, ".terminal[data-state=attached]").await;
    find_text(&root, ".terminal-row", "herder-42").await;

    // Its shell exits, and the pane says so.
    type_line(&root, "exit");
    find(
        &root,
        ".terminal[data-state=exited] button[data-action=new-shell]",
    )
    .await;
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn a_person_tours_a_session_with_every_part() {
    let Some(daemon) = daemon() else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let profile = format!("herder-web-tour-{}", js_sys::Date::now());
    let (root, handle, client) = mount_client(&profile, passkeys(daemon.passkey));
    sign_in(&root, &daemon).await;
    find(&root, "nav.sidebar .machines .reach.online").await;
    // The secret the tour asks for goes to the machine's hub: the browser adds it too.
    click(&root, "button[data-action=add-machine]").await;
    paste(&root, daemon.hub_tunnel, daemon.hub_fingerprint).await;
    find(
        &root,
        "nav.sidebar .machines button[data-host=\"browser-hub\"] .reach.online",
    )
    .await;
    click(&root, "button[data-action=board]").await;
    click(
        &root,
        &format!(".board-section [data-session=\"{}\"] button", daemon.tour),
    )
    .await;
    find(
        &root,
        &format!(".session-view[data-session=\"{}\"]", daemon.tour),
    )
    .await;

    // Its pull request, live, with its checks.
    let pr = find_text(
        &root,
        ".pr-strip [data-pr=\"7\"]",
        "Tour the session screens",
    )
    .await;
    assert!(pr.text_content().unwrap().contains("open"));
    find(&root, ".pr-strip [data-pr=\"7\"] .check.ok").await;

    // The sub-agent the CLI ran: a card, and its page with its own transcript.
    click(&root, ".sub-agent-card").await;
    find_text(&root, ".agent-page", "Three crates: web, core and daemon.").await;
    find_text(&root, ".agent-page .badge", "Completed").await;
    click(&root, ".agent-page button[aria-label=Close]").await;
    // Its items are the page's, not the transcript's.
    assert!(
        !root
            .query_selector(".transcript")
            .unwrap()
            .unwrap()
            .text_content()
            .unwrap()
            .contains("Three crates")
    );

    // The artifact it published: a page without a public link is one quiet line, and in
    // the viewer its machine's file.
    find_text(&root, ".artifact .artifact-caption-text.bare", "HTML").await;
    click(&root, ".artifact button[data-action=open]").await;
    find_text(
        &root,
        ".artifact-viewer .artifact-text",
        "<h1>The tour</h1>",
    )
    .await;
    find(
        &root,
        ".artifact-viewer a[data-action=download][href^=\"blob:\"]",
    )
    .await;
    click(&root, ".artifact-viewer button[aria-label=Close]").await;

    // The child it started, done, and what it reported, in the inspector.
    find_text(&root, ".children-card", "Started 1 agent").await;
    find_text(&root, ".children-card .children-summary", "1 done").await;
    click(&root, ".agents-reported").await;
    find_text(
        &root,
        ".inspector .agent-report",
        "The docs are up to date.",
    )
    .await;
    click(&root, ".inspector [data-tab=details]").await;
    find_text(&root, ".inspector .tiles", "Turns").await;
    click(&root, ".inspector [data-tab=activity]").await;
    find_text(&root, ".inspector .moments", "Show me around.").await;

    // A checkpoint per message of theirs.
    let ticks = root.query_selector_all(".checkpoints .checkpoint").unwrap();
    assert_eq!(ticks.length(), 2);
    // Each shows the message and the agent's reply to it.
    find_text(
        &root,
        ".checkpoints [data-checkpoint=\"0\"] .checkpoint-reply",
        "Here is the tour.",
    )
    .await;
    click(&root, ".checkpoints [data-checkpoint=\"0\"]").await;
    find(&root, ".checkpoints [data-checkpoint=\"0\"].current").await;

    // Find, from the newest match.
    click(&root, "button[data-action=find]").await;
    type_into(&find(&root, ".find-bar input").await, "tour");
    find_text(&root, ".find-position", " of ").await;
    find(&root, ".entry.find-current").await;
    click(&root, "button[data-action=find]").await;

    // A message sent while the turn runs waits in the queue, and is taken back.
    type_into(
        &find(&root, "textarea.prompt").await,
        "And this one, after.",
    );
    click(&root, "button.send[data-action=send]:enabled").await;
    find_text(&root, ".queue-tray .queued", "And this one, after.").await;
    find_text(&root, ".queue-tray", "Runs after this turn").await;
    click(&root, ".queue-tray button[data-action=remove-queued]").await;
    gone(&root, ".queue-tray").await;

    // The secret it requested: the person stores its value on the machine's hub, in the set
    // the agent asked for, which storing creates; the card goes, and the hub keeps it.
    let card = find_text(&root, ".request-card.secret-request", "GITHUB_TOKEN").await;
    assert!(card.text_content().unwrap().contains("→ work"));
    type_into(&find(&root, "input#secret-value").await, "github_pat_test");
    click(&root, ".secret-request button[data-action=store]:enabled").await;
    gone(&root, ".request-card.secret-request").await;
    let listed = client
        .send(HostId::new("browser-hub"), CommandBody::ListSecrets)
        .await
        .unwrap();
    let CommandResult::Secrets { secrets, .. } = listed else {
        panic!("expected the hub's secrets, got {listed:?}");
    };
    assert!(
        secrets
            .iter()
            .any(|secret| secret.set == "work" && secret.name == "GITHUB_TOKEN"),
        "the hub has no work/GITHUB_TOKEN: {secrets:?}"
    );
    assert!(!root.inner_html().contains("github_pat_test"));
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn a_member_sees_no_terminal_and_is_refused_one() {
    let Some(daemon) = daemon() else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let profile = format!("herder-web-member-{}", js_sys::Date::now());
    let (root, handle, client) = mount_client(&profile, passkeys(daemon.member_passkey));
    sign_in(&root, &daemon).await;
    find(&root, "nav.sidebar .machines .reach.online").await;
    let session = find(
        &root,
        &format!(
            ".board-section [data-session=\"{}\"] button",
            daemon.session
        ),
    )
    .await;
    session.unchecked_into::<HtmlElement>().click();

    // The session opens for them to drive, with no terminal anywhere.
    find(&root, ".session-view .session-header h1").await;
    find(&root, ".session-view textarea.prompt").await;
    for selector in ["[data-action=terminal]", ".terminal", ".terminal-toggle"] {
        assert!(
            root.query_selector(selector).unwrap().is_none(),
            "a member sees {selector}: {}",
            root.inner_html()
        );
    }

    // Forced, the machine refuses them a shell, and attaching to one.
    let host = HostId::new("browser-host");
    let forbidden = |result: Result<herder_client_core::TerminalStream, Error>| match result {
        Err(Error::Rejected { info }) => assert_eq!(info.code, ErrorCode::Forbidden, "{info:?}"),
        Err(other) => panic!("expected forbidden, got {other:?}"),
        Ok(_) => panic!("a member got a terminal"),
    };
    forbidden(
        client
            .open_terminal(host.clone(), SessionId::new(daemon.session), 80, 24)
            .await,
    );
    forbidden(
        client
            .attach_terminal(host, TerminalId::new("any-terminal"))
            .await,
    );
    drop(handle);
    root.remove();
}

/// Picks `value` in the select `selector`, as a person does.
async fn select(root: &Element, selector: &str, value: &str) {
    let field = find(root, selector).await;
    field.unchecked_ref::<HtmlSelectElement>().set_value(value);
    fire(&field, "change");
}

#[wasm_bindgen_test]
async fn a_person_adds_a_slack_bot_whose_tokens_go_to_the_hub() {
    let Some(daemon) = daemon() else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let now = js_sys::Date::now() as u64;
    let profile = format!("herder-web-bot-{now}");
    let (root, handle) = mount(&profile, passkeys(daemon.passkey));
    sign_in(&root, &daemon).await;
    find(&root, "nav.sidebar .machines .reach.online").await;
    // The hub keeps the bot's tokens: the browser adds it too.
    click(&root, "button[data-action=add-machine]").await;
    paste(&root, daemon.hub_tunnel, daemon.hub_fingerprint).await;
    find(
        &root,
        "nav.sidebar .machines button[data-host=\"browser-hub\"] .reach.online",
    )
    .await;

    // Integrations: Slack has no bot yet, so its row sets one up.
    click(&root, "button[data-action=integrations]").await;
    find_text(&root, "button[data-integration=slack]", "Not set up").await;
    click(&root, "button[data-integration=slack]").await;
    let sheet = find(&root, "[data-sheet=add-bot]").await;
    select(&sheet, "select#bot-machine", "browser-host").await;
    let name = format!("Trash can {now}");
    type_into(&find(&sheet, "input#bot-name").await, &name);
    // A wrong token is refused before anything is sent.
    type_into(&find(&sheet, "input#bot-token").await, "nope");
    type_into(&find(&sheet, "input#bot-app-token").await, "xapp-1-test");
    click(&sheet, "button[data-action=save-bot]").await;
    find_text(&sheet, ".status.error", "starts with xoxb-").await;
    type_into(&find(&sheet, "input#bot-token").await, "xoxb-1-test");
    type_into(&find(&sheet, "input#bot-app-token").await, "xapp-1-test");
    click(&sheet, "button[data-action=save-bot]:enabled").await;

    // Saved, the sheet closes and Slack lists the bot; its page says where it runs.
    find_text(&root, "button[data-integration=slack]", "workspace").await;
    assert!(
        root.query_selector("[data-sheet=add-bot]")
            .unwrap()
            .is_none()
    );
    click(&root, "button[data-integration=slack]").await;
    let bot_id = format!("trash-can-{now}");
    click(&root, &format!("button[data-bot=\"{bot_id}\"]")).await;
    find_text(&root, ".bot-page", "Slack bot on browser-test").await;
    // The bot names its tokens by the hub's secret set, never by their values.
    find_text(
        &root,
        ".bot-page .facts",
        &format!("bot-{bot_id}/BOT_TOKEN"),
    )
    .await;
    assert!(!root.inner_html().contains("xoxb-1-test"));

    // A person added is the bot's first, so its owner.
    type_into(
        &find(&root, ".add-person input[name=member]").await,
        "u012ab3cd",
    );
    type_into(&find(&root, ".add-person input[name=person]").await, "Sam");
    click(&root, ".add-person button[data-action=add-person]").await;
    let sam = find(&root, "[data-person=U012AB3CD] select").await;
    assert_eq!(sam.unchecked_ref::<HtmlSelectElement>().value(), "Owner");
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn a_person_writes_a_skill_and_edits_it() {
    let Some(daemon) = daemon() else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let now = js_sys::Date::now() as u64;
    let profile = format!("herder-web-skill-{now}");
    let (root, handle) = mount(&profile, passkeys(daemon.passkey));
    sign_in(&root, &daemon).await;
    find(&root, "nav.sidebar .machines .reach.online").await;

    // The library: a new skill.
    click(&root, "button[data-action=skills]").await;
    click(&root, "button[data-action=new-skill]").await;
    let sheet = find(&root, "[data-sheet=skill-editor]").await;
    let name = format!("review-{now}");
    type_into(&find(&sheet, "input#skill-name").await, &name);
    type_into(
        &find(&sheet, "input#skill-description").await,
        "Review a pull request",
    );
    type_into(
        &find(&sheet, "textarea#skill-instructions").await,
        "Read the diff, then comment.",
    );
    click(&sheet, "button[data-action=save-skill]:enabled").await;
    // Another sheet opened before the machine answers stays open once it has.
    click(&root, "button[data-action=import-skill]").await;
    let row = format!("[data-skill=\"{name}\"]");
    find_text(
        &root,
        &format!("{row} .skill-description"),
        "Review a pull request",
    )
    .await;
    gloo_timers::future::sleep(Duration::from_secs(1)).await;
    let import = root
        .query_selector("[data-sheet=skill-import]")
        .unwrap()
        .expect("the finished save closed the import sheet");
    click(&import, "button[data-action=cancel]").await;

    // Edited, it is replaced once the person confirms what goes.
    click(&root, &format!("{row} button[data-action=edit-skill]")).await;
    let sheet = find(&root, "[data-sheet=skill-editor]").await;
    find_text(&sheet, ".callout.warning", "replaces the skill").await;
    type_into(
        &find(&sheet, "input#skill-description").await,
        "Review a pull request carefully",
    );
    click(&sheet, "button[data-action=save-skill]:enabled").await;
    let confirm = find(&root, "[data-sheet=confirm]").await;
    find_text(&confirm, ".consequences", "Its other files are deleted.").await;
    click(&confirm, "button[data-action=confirm]").await;
    find_text(
        &root,
        &format!("{row} .skill-description"),
        "Review a pull request carefully",
    )
    .await;
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn a_shortcut_opens_the_cheat_sheet_and_a_page() {
    let Some(daemon) = daemon() else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let profile = format!("herder-web-keys-{}", js_sys::Date::now());
    let (root, handle) = mount(&profile, passkeys(daemon.passkey));
    sign_in(&root, &daemon).await;
    find(&root, "nav.sidebar .machines .reach.online").await;
    press("?");
    find_text(
        &root,
        "[data-sheet=cheat-sheet] [data-shortcut=skills]",
        "4",
    )
    .await;
    click(&root, "[data-sheet=cheat-sheet] button[data-action=cancel]").await;
    press("4");
    find(&root, ".skills [data-tab=library]").await;
    drop(handle);
    root.remove();
}

/// Presses `key` with the focus on the page, not in a field.
fn press(key: &str) {
    let init = web_sys::KeyboardEventInit::new();
    init.set_key(key);
    init.set_bubbles(true);
    init.set_cancelable(true);
    let event =
        web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init).unwrap();
    web_sys::window()
        .unwrap()
        .document()
        .unwrap()
        .body()
        .unwrap()
        .dispatch_event(&event)
        .unwrap();
}

#[wasm_bindgen_test]
async fn an_owner_adds_a_login_to_the_hub_through_its_proxy() {
    let Some(daemon) = daemon() else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let profile = format!("herder-web-hub-login-{}", js_sys::Date::now());
    let (root, handle) = mount(&profile, passkeys(daemon.passkey));
    paste(&root, daemon.hub_tunnel, daemon.hub_fingerprint).await;
    find(&root, "nav.sidebar .machines .reach.online").await;

    // The Hub lists the hub; its page has the owner's Logins tab.
    click(&root, "button[data-action=hub]").await;
    find_text(&root, ".hub-entry", "browser-hub").await;
    click(&root, ".hub-entry button[data-action=open-hub]").await;
    find(&root, ".hub-page").await;
    click(&root, "button[data-tab=logins]").await;

    // Adding a login: the proxy starts the provider's sign-in, the browser shows its URL, and
    // the address the provider sent the browser to finishes it.
    click(&root, "button[data-action=add-login]").await;
    click(&root, "button[data-action=start-login]:enabled").await;
    let link = find(&root, "a[data-action=open-sign-in]").await;
    let url = link.get_attribute("href").unwrap_or_default();
    assert!(url.starts_with("https://claude.example/oauth"), "{url}");
    type_into(
        &find(&root, "input#login-redirect").await,
        "http://localhost:54545/callback?code=good&state=state1",
    );
    click(&root, "button[data-action=finish-login]:enabled").await;

    // The sheet closes once the hub holds it, by the account it signed in as.
    gone(&root, ".add-login").await;
    find_text(&root, ".hub-logins [data-login]", "ada@example.com").await;
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn an_owner_turns_on_scheduled_jobs_and_adds_a_job() {
    let Some(daemon) = daemon() else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let profile = format!("herder-web-hub-jobs-{}", js_sys::Date::now());
    let (root, handle) = mount(&profile, passkeys(daemon.passkey));
    paste(&root, daemon.hub_tunnel, daemon.hub_fingerprint).await;
    find(&root, "nav.sidebar .machines .reach.online").await;

    // One hub: Scheduled jobs opens its jobs. Off, the owner turns it on; a rerun against the
    // same hub finds it on already.
    click(&root, "button[data-action=jobs]").await;
    let either = "button[data-action=turn-on-jobs], button[data-action=new-job]";
    if find(&root, either)
        .await
        .get_attribute("data-action")
        .as_deref()
        == Some("turn-on-jobs")
    {
        click(&root, "button[data-action=turn-on-jobs]").await;
    }
    click(&root, "button[data-action=new-job]").await;

    // A job: every day at 03:00, the editor's default, on a project typed in.
    let name = format!("Nightly check {}", js_sys::Date::now());
    type_into(&find(&root, "input#job-name").await, &name);
    type_into(
        &find(&root, "textarea#job-prompt").await,
        "Run the nightly job.",
    );
    type_into(
        &find(&root, "input#job-project").await,
        "github.com/herder-sh/demo",
    );
    find_text(&root, ".job-editor .caption", "Every day at 03:00").await;
    click(&root, "button[data-action=save-job]:enabled").await;

    // The list has it, with its schedule in words; its page says its schedule and project.
    let row = find_text(&root, ".jobs-list [data-job]", &name).await;
    assert!(
        row.text_content()
            .unwrap_or_default()
            .contains("Every day at 03:00"),
        "{}",
        row.inner_html()
    );
    gone(&root, ".job-editor").await;
    row.query_selector("button")
        .unwrap()
        .unwrap()
        .unchecked_into::<HtmlElement>()
        .click();
    find_text(&root, ".job-page .kv-row", "demo").await;
    find_text(&root, ".job-page .kv-row", "Every day at 03:00").await;
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn a_person_starts_a_session_in_a_browsed_folder_with_a_skill_and_sorts_the_lists() {
    let Some(daemon) = daemon() else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let profile = format!("herder-web-lists-{}", js_sys::Date::now());
    let (root, handle) = mount(&profile, passkeys(daemon.passkey));
    sign_in(&root, &daemon).await;
    find(&root, "nav.sidebar .machines .reach.online").await;

    // New session › Add project: the machine's folders, browsed from a typed path, the
    // repository first and marked.
    click(&root, "button[data-action=new-session]").await;
    click(&root, "button[data-action=new-project]").await;
    find(&root, ".folder-browser .folder-path").await;
    type_into(
        &find(&root, "input#project-path").await,
        &format!("{}/", daemon.folders),
    );
    find(&root, ".folder-row[data-folder=notes]").await;
    let first = find(&root, ".folder-list .folder-row").await;
    assert_eq!(first.get_attribute("data-folder").as_deref(), Some("web"));
    find_text(&root, ".folder-row.repo[data-folder=web]", "repository").await;
    click(&root, ".folder-row[data-folder=web] .folder-pick").await;
    find(&root, ".folder-row.picked[data-folder=web]").await;
    let picked = find(&root, "input#project-path").await;
    assert_eq!(
        picked.unchecked_ref::<HtmlInputElement>().value(),
        format!("{}/web", daemon.folders)
    );
    click(&root, "button[data-action=add-project]:enabled").await;

    // The draft is in the new project, on the account whose script this test follows.
    find_text(&root, ".draft-heading", "web on browser-test").await;
    click(&root, "button[data-action=model-menu]").await;
    select(&root, "select#picker-account", "account-5").await;

    // `$` offers the machine's skills; the one picked goes in as a mention.
    let prompt = find(&root, "textarea.prompt").await;
    type_into(&prompt, "$rev");
    find_text(
        &root,
        ".skill-picker [data-skill=review]",
        "Review the change for bugs",
    )
    .await;
    click(&root, ".skill-picker [data-skill=review]").await;
    let prompt = prompt.unchecked_into::<HtmlTextAreaElement>();
    let started = js_sys::Date::now();
    while prompt.value() != "$review " || root.query_selector(".skill-picker").unwrap().is_some() {
        assert!(
            js_sys::Date::now() - started < TIMEOUT.as_millis() as f64,
            "the mention was not completed: {:?}",
            prompt.value()
        );
        gloo_timers::future::sleep(Duration::from_millis(50)).await;
    }
    type_into(&prompt, "$review Check the web app.");
    click(&root, "button.send[data-action=send]:enabled").await;

    // The session starts in the project, and the agent got the mention.
    find_text(
        &root,
        ".session-view[data-session] .entry.user",
        "$review Check the web app.",
    )
    .await;
    find_text(&root, ".entry.assistant", "Reviewed: no bugs found.").await;
    let session = find(&root, ".session-view[data-session]")
        .await
        .get_attribute("data-session")
        .unwrap();

    // The project's sessions list it.
    let project = find_text(&root, "nav.sidebar .projects button[data-project]", "web").await;
    project.unchecked_into::<HtmlElement>().click();
    find(
        &root,
        &format!(".board-section [data-session=\"{session}\"]"),
    )
    .await;

    // The Board, sorted by project, heads it with the project's name.
    click(&root, "button[data-action=board]").await;
    find_text(&root, ".pane-header h1", "Sessions").await;
    select(&root, "select[data-action=sort]", "Project").await;
    let heading = find_text(&root, ".board-section .section-heading", "web").await;
    let section = heading.parent_element().unwrap();
    assert!(
        section
            .query_selector(&format!("[data-session=\"{session}\"]"))
            .unwrap()
            .is_some(),
        "the session is not under its project: {}",
        root.inner_html()
    );
    // By creation again, the sections are days.
    select(&root, "select[data-action=sort]", "Created").await;
    find_text(&root, ".board-section .section-heading", "Today").await;
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn a_person_explores_the_demo_and_leaves_it() {
    // A fresh browser, signed in to nothing: no daemon needed.
    let profile = format!("herder-web-demo-{}", js_sys::Date::now());
    let (root, handle) = mount(&profile, passkeys("unused"));
    click(&root, "button[data-action=explore-demo]").await;

    // The demo's window, under its band, with its projects and chats.
    find_text(&root, ".demo-banner", "Sample machines and sessions").await;
    find_text(&root, "nav.sidebar .projects button[data-project]", "web").await;
    click(&root, "button[data-action=chats]").await;
    find_text(&root, ".pane-header h1", "Chats").await;
    find(&root, ".board-section [data-session]").await;

    // Leaving it shows the welcome page again.
    click(&root, "button[data-action=leave-demo]").await;
    find(&root, "button[data-action=sign-in]").await;
    assert!(root.query_selector(".demo-banner").unwrap().is_none());
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn an_app_taken_off_the_page_leaves_the_keys_to_the_one_on_it() {
    // Two demo windows, no daemon needed. The first is taken off the page without being
    // unmounted, as a test that failed leaves its app.
    let profile = format!("herder-web-left-{}", js_sys::Date::now());
    let (left, left_handle) = mount(&profile, passkeys("unused"));
    click(&left, "button[data-action=explore-demo]").await;
    find(&left, ".demo-banner").await;
    left.remove();

    let profile = format!("herder-web-kept-{}", js_sys::Date::now());
    let (root, handle) = mount(&profile, passkeys("unused"));
    click(&root, "button[data-action=explore-demo]").await;
    find(&root, ".demo-banner").await;
    press("?");
    find(&root, "[data-sheet=cheat-sheet]").await;
    drop((left_handle, handle));
    root.remove();
}

/// The demo's machines, the first of them holding the person's agent and its recorded chat,
/// with a note and a message of the person's in its queue; `of` someone else, their agent.
fn with_agent_chat(of: Option<&str>) -> (Client, String) {
    let (demo, id) = agent_demo(of);
    (Client::open_demo(serde_json::from_value(demo).unwrap()), id)
}

/// What [`with_agent_chat`] opens, for a test to change first.
fn agent_demo(of: Option<&str>) -> (serde_json::Value, String) {
    let demo = include_str!("../../../apple/HerderKit/Sources/HerderKit/Resources/demo.json");
    let mut demo: serde_json::Value = serde_json::from_str(demo).unwrap();
    let chat = include_str!("../../herder-client-core/fixtures/agent_chat.json");
    let chat: serde_json::Value = serde_json::from_str(chat).unwrap();
    let id = chat[0]["session_id"].as_str().unwrap().to_owned();
    let machine = &mut demo["machines"][0];
    let person = machine["machine"]["person_id"].clone();
    let queued = |id: &str, text: &str, message: serde_json::Value| {
        serde_json::json!({
            "prompt_id": id, "text": text, "images": 0, "files": 0, "by": person,
            "agent_message": message,
        })
    };
    let note = serde_json::json!({
        "sender_session_id": "helper", "message_id": "n1", "hop_count": 1,
        "permission_ceiling": "ask",
    });
    let head = serde_json::json!({
        "session_id": id,
        "head_seq": chat.as_array().unwrap().len(),
        "status": "idle",
        "title": "Juniper",
        "chat": true,
        "personal_agent": of.map_or_else(|| person.clone(), Into::into),
        "account_id": "claude-work",
        "children_need_you": 0,
        "queue": [
            queued("q1", "[herder] Your helper asks", note),
            queued("q2", "And the changelog?", serde_json::Value::Null),
        ],
    });
    let sessions = machine["machine"]["sessions"].as_array_mut().unwrap();
    sessions.insert(0, head);
    machine["logs"].as_array_mut().unwrap().insert(0, chat);
    // The hub the agent lives on, which names it.
    let machines = demo["machines"].as_array_mut().unwrap();
    let hub = machines.iter_mut().find(|machine| {
        let hosts = machine["machine"]["hosts"].as_array();
        hosts.is_some_and(|hosts| !hosts.is_empty())
    });
    hub.unwrap()["answers"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "command": { "type": "get_personal_agent" },
            "result": {
                "type": "personal_agent",
                "agent": {
                    "enabled": true, "name": "Juniper", "named": true,
                    "default_name": "Juniper", "prompt": "",
                },
            },
        }));
    (demo, id)
}

#[wasm_bindgen_test]
async fn the_agents_chat_leaves_out_its_activity_until_asked() {
    let (client, _) = with_agent_chat(None);
    let (root, handle) = mount_demo(client);
    // From its line, then in full.
    click(&root, ".agent-line-open").await;
    click(&root, "button[data-action=agent-full]").await;
    find_text(&root, ".transcript", "it can go out as planned").await;
    let text = |selector: &str| {
        let found = root.query_selector(selector).unwrap();
        found
            .and_then(|el| el.text_content())
            .unwrap_or_else(|| panic!("no {selector}"))
    };
    // Its header is the agent's: its name and mark, and no one machine.
    assert_eq!(text(".agent-header h1"), "Juniper");
    assert_eq!(text(".agent-header .agent-mark"), "J");
    assert!(text(".agent-header .status-line").contains("All machines"));
    let left_out = [
        "(quiet)",
        "asked for approval",
        "Fix the settings padding (helper) finished",
        "Checking the merge",
        "mcp__herder__ledger",
    ];
    let chat = text(".transcript");
    for wanted in ["The padding fix is merged", "Does the release still go out"] {
        assert!(chat.contains(wanted), "{wanted} in {chat}");
    }
    for hidden in left_out {
        assert!(!chat.contains(hidden), "{hidden} in {chat}");
    }
    // Each note that led to something is a line that opens on it.
    let notes = root.query_selector_all(".entry.note").unwrap();
    assert_eq!(notes.length(), 2);
    assert_eq!(text(".entry.note summary"), "PR 1342 helper finished");
    assert!(text(".entry.note p").starts_with("[herder] Your helper"));
    let tray = text(".queue-tray");
    assert!(
        tray.contains("And the changelog?") && !tray.contains("[herder]"),
        "{tray}"
    );
    // The person's two messages, not the notes.
    let ticks = root.query_selector_all(".checkpoint").unwrap();
    assert_eq!(ticks.length(), 2);

    click(&root, "button[data-action=more]").await;
    click(&root, "button[data-action=agent-activity]").await;
    find_text(&root, ".transcript", "(quiet)").await;
    let chat = text(".transcript");
    for wanted in left_out {
        assert!(chat.contains(wanted), "{wanted} in {chat}");
    }
    assert!(text(".queue-tray").contains("[herder] Your helper asks"));

    click(&root, "button[data-action=more]").await;
    click(&root, "button[data-action=agent-activity]").await;
    find(&root, ".entry.note").await;
    assert!(!text(".transcript").contains("(quiet)"));
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn someone_elses_agent_is_not_headed_as_ones_own() {
    let (client, id) = with_agent_chat(Some("someone-else"));
    let (root, handle) = mount_demo(client);
    click(&root, "button[data-action=chats]").await;
    click(&root, &format!("[data-session=\"{id}\"] button")).await;
    find_text(&root, ".transcript", "it can go out as planned").await;
    find_text(&root, ".session-header h1", "Juniper").await;
    for own in [".agent-header", ".session-header .agent-mark"] {
        assert!(root.query_selector(own).unwrap().is_none(), "{own}");
    }
    drop(handle);
    root.remove();
}

/// The app over `client`, in a fresh element of the page.
fn mount_demo(client: Client) -> (Element, leptos::mount::UnmountHandle<impl Mountable>) {
    mount_demo_with(client, None)
}

/// [`mount_demo`] in a browser that keeps `draft` for the agent.
fn mount_demo_with(
    client: Client,
    draft: Option<&str>,
) -> (Element, leptos::mount::UnmountHandle<impl Mountable>) {
    mount_demo_signing(client, draft, Arc::default())
}

/// Passkeys for a demo, which verifies nothing: each prompt is counted in `prompts` and
/// signs a placeholder.
fn demo_passkeys(prompts: Arc<AtomicU32>) -> Passkeys {
    Passkeys::new(
        move |challenge| {
            prompts.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                Ok(PasskeyAssertion {
                    id: "demo".to_owned(),
                    raw_id: "demo".to_owned(),
                    response: AssertionResponse {
                        client_data_json: challenge.challenge,
                        authenticator_data: String::new(),
                        signature: String::new(),
                        user_handle: None,
                    },
                    kind: "public-key".to_owned(),
                })
            })
        },
        |_, _| Box::pin(async { Err("this test makes no passkey".to_owned()) }),
    )
}

/// [`mount_demo_with`], counting the passkey prompts in `prompts`.
fn mount_demo_signing(
    client: Client,
    draft: Option<&str>,
    prompts: Arc<AtomicU32>,
) -> (Element, leptos::mount::UnmountHandle<impl Mountable>) {
    let document = web_sys::window().unwrap().document().unwrap();
    // What another test's agent left in this browser.
    let storage = web_sys::window().unwrap().local_storage().unwrap().unwrap();
    for kept in ["herder.agentSeen", "herder.agentDraft"] {
        storage.remove_item(kept).unwrap();
    }
    if let Some(draft) = draft {
        storage.set_item("herder.agentDraft", draft).unwrap();
    }
    // A test that failed left its app, which would take the keys too.
    let left = document.query_selector_all("[data-test-root]").unwrap();
    for at in 0..left.length() {
        if let Some(old) = left.item(at) {
            old.unchecked_into::<Element>().remove();
        }
    }
    let root = document.create_element("div").unwrap();
    root.set_attribute("data-test-root", "").unwrap();
    document.body().unwrap().append_child(&root).unwrap();
    let handle = leptos::mount::mount_to(root.clone().unchecked_into::<HtmlElement>(), move || {
        view! { <App client=client passkeys=demo_passkeys(prompts) /> }
    });
    (root, handle)
}

/// The app over [`agent_demo`] as `change` leaves it, given the agent's session.
fn agent_app(
    change: impl FnOnce(&mut serde_json::Value, &str),
) -> (
    Element,
    leptos::mount::UnmountHandle<impl Mountable>,
    String,
) {
    let (mut demo, id) = agent_demo(None);
    change(&mut demo, &id);
    let (root, handle) = mount_demo(Client::open_demo(serde_json::from_value(demo).unwrap()));
    (root, handle, id)
}

/// Has the demo's hub answer `command` with `result`.
fn hub_answers(
    demo: &mut serde_json::Value,
    command: serde_json::Value,
    result: serde_json::Value,
) {
    let answers = demo["machines"][3]["answers"].as_array_mut().unwrap();
    answers.retain(|answer| answer["command"] != command);
    answers.push(serde_json::json!({ "command": command, "result": result }));
}

/// Has the agent's machine take `text` as a message to the agent, and nothing else.
fn takes_message(demo: &mut serde_json::Value, id: &str, text: &str) {
    let answers = demo["machines"][0]["answers"].as_array_mut().unwrap();
    answers.push(serde_json::json!({
        "command": { "type": "send_prompt", "session_id": id, "text": text },
        "result": { "type": "applied" },
    }));
}

/// Has the agent ask, with `choices`, and wait.
fn asks(demo: &mut serde_json::Value, id: &str, choices: &[&str]) {
    let machine = &mut demo["machines"][0];
    let log = machine["logs"][0].as_array_mut().unwrap();
    let mut seq = log.len();
    for body in [
        serde_json::json!({ "type": "turn_started", "turn_id": "ask" }),
        serde_json::json!({
            "type": "question_asked", "question_id": "q", "turn_id": "ask",
            "text": "Ship it today?", "choices": choices, "routed_to": "user",
        }),
    ] {
        seq += 1;
        log.push(serde_json::json!({
            "session_id": id, "seq": seq, "at": "2026-12-22T09:20:00Z", "body": body,
        }));
    }
    let head = &mut machine["machine"]["sessions"][0];
    head["status"] = "needs_you".into();
    head["head_seq"] = seq.into();
}

/// Presses `key` with the focus in `field`.
fn press_in(field: &Element, key: &str) {
    let init = web_sys::KeyboardEventInit::new();
    init.set_key(key);
    init.set_bubbles(true);
    init.set_cancelable(true);
    let event =
        web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init).unwrap();
    field.dispatch_event(&event).unwrap();
}

#[wasm_bindgen_test]
async fn the_agents_line_is_on_every_page_and_opens_its_chat_over_it() {
    let (root, handle, _) = agent_app(|demo, _| {
        let entry = |id: &str, status: &str| {
            serde_json::json!({
                "entry_id": id, "goal": id, "status": status,
                "sessions": [{ "session_id": id, "host_id": "devbox" }],
                "created_at": "2026-12-01T09:00:00Z", "updated_at": "2026-12-01T09:00:00Z",
            })
        };
        hub_answers(
            demo,
            serde_json::json!({ "type": "list_ledger" }),
            serde_json::json!({
                "type": "ledger",
                "entries": [entry("a", "active"), entry("b", "blocked"), entry("c", "done")],
            }),
        );
    });
    for page in ["board", "chats", "hub", "skills"] {
        click(&root, &format!("button[data-action={page}]")).await;
        find_text(&root, ".agent-line-text.tertiary", "Following 2 sessions").await;
        find_text(&root, ".agent-line-name", "Juniper").await;
    }
    // It replaces the pinned rows.
    for pinned in [
        ".agent-row",
        ".personal-agent",
        ".agent-badge",
        ".agent-chat",
    ] {
        assert!(root.query_selector(pinned).unwrap().is_none(), "{pinned}");
    }

    click(&root, ".agent-line-open").await;
    find_text(&root, ".agent-chat .transcript", "it can go out as planned").await;
    // The page behind stays.
    find(&root, ".skills").await;
    click(&root, ".agent-line-open").await;
    gone(&root, ".agent-chat").await;
    // Its key opens and closes it, but types in a field; Escape closes it from there too.
    press("j");
    let composer = find(&root, ".agent-chat textarea").await;
    press_in(&composer, "j");
    find(&root, ".agent-chat").await;
    press("j");
    gone(&root, ".agent-chat").await;
    press("j");
    let composer = find(&root, ".agent-chat textarea").await;
    composer.unchecked_ref::<HtmlElement>().focus().unwrap();
    press_in(&composer, "Escape");
    gone(&root, ".agent-chat").await;
    // The line has the keyboard then.
    let page = web_sys::window().unwrap().document().unwrap();
    let focused = page.active_element().unwrap();
    assert!(focused.class_list().contains("agent-line-open"));

    // Under something open over the window its key does nothing, and Escape there closes no
    // more than that.
    press("?");
    let sheet = find(&root, "[data-sheet=cheat-sheet]").await;
    press("j");
    gloo_timers::future::sleep(Duration::from_millis(100)).await;
    assert!(root.query_selector(".agent-chat").unwrap().is_none());
    press_in(&sheet, "Escape");
    gone(&root, "[data-sheet=cheat-sheet]").await;
    press("j");
    find(&root, ".agent-chat").await;
    press("?");
    press_in(&find(&root, "[data-sheet=cheat-sheet]").await, "Escape");
    gone(&root, "[data-sheet=cheat-sheet]").await;
    find(&root, ".agent-chat").await;
    press("j");
    gone(&root, ".agent-chat").await;

    // Its session open in full, the line and the key do nothing.
    click(&root, ".agent-line-open").await;
    click(&root, "button[data-action=agent-full]").await;
    find(&root, ".session-view .agent-header").await;
    gone(&root, ".agent-chat").await;
    click(&root, ".agent-line-open").await;
    press("j");
    gloo_timers::future::sleep(Duration::from_millis(200)).await;
    assert!(root.query_selector(".agent-chat").unwrap().is_none());
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn the_agents_line_is_at_the_windows_foot_and_its_chat_rises_from_it() {
    styled();
    let (root, handle, _) = agent_app(|_, _| {});
    let line = find(&root, ".agent-line").await;
    let place = |of: &Element| of.get_bounding_client_rect();
    let shell = find(&root, ".shell").await;
    assert!((place(&line).bottom() - place(&shell).bottom()).abs() < 1.0);
    assert!((place(&line).width() - place(&shell).width()).abs() < 1.0);
    click(&root, ".agent-line-open").await;
    let chat = place(&find(&root, ".agent-chat").await);
    assert!((chat.width() - 356.0).abs() < 1.0, "{}", chat.width());
    assert!(chat.bottom() <= place(&line).top());
    // At the window's right, just above the line.
    assert!((place(&shell).right() - chat.right() - 8.0).abs() < 1.0);
    assert!(place(&line).top() - chat.bottom() < 12.0);
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn the_demos_band_leaves_the_window_its_room() {
    styled();
    let profile = format!("herder-web-band-{}", js_sys::Date::now());
    let client = Client::open_with_passkey(
        profile,
        "herder-web-test/0".into(),
        Arc::new(passkeys("unused")),
    )
    .unwrap();
    // On the page itself, as the app is.
    let page = web_sys::window().unwrap().document().unwrap();
    let body = page.body().unwrap();
    let handle = leptos::mount::mount_to(body.clone(), move || {
        view! { <App client=client passkeys=passkeys("unused") /> }
    });
    click(&body, "button[data-action=explore-demo]").await;
    let band = find(&body, ".demo-banner").await;
    let height = band.get_bounding_client_rect().height();
    assert!(height < 120.0, "the band is {height} high");
    drop(handle);
}

#[wasm_bindgen_test]
async fn a_simple_question_is_answered_in_the_agents_line() {
    let (root, handle, _) = agent_app(|demo, id| {
        asks(demo, id, &["Yes", "Wait"]);
        let answers = demo["machines"][0]["answers"].as_array_mut().unwrap();
        answers.push(serde_json::json!({
            "command": {
                "type": "answer_question", "session_id": id, "question_id": "q",
                "answer": { "type": "choice", "index": 1 },
            },
            "result": { "type": "applied" },
        }));
    });
    find_text(&root, ".agent-line-text.attention", "Ship it today?").await;
    find(&root, ".agent-line .agent-badge.needs-you").await;
    // The demo refuses what it does not know: the first choice, and says why.
    find_text(&root, "button[data-action=agent-choice]", "Yes").await;
    click(&root, "button[data-action=agent-choice]").await;
    find(&root, ".agent-refused").await;
    // Opening the chat, where the question is, takes that away.
    click(&root, ".agent-line-open").await;
    gone(&root, ".agent-refused").await;
    click(&root, ".agent-line-open").await;
    // The second goes to the session that asked.
    find_text(&root, "button[data-action=agent-choice]", "Wait")
        .await
        .unchecked_into::<HtmlElement>()
        .click();
    gone(&root, ".agent-refused").await;
    gloo_timers::future::sleep(Duration::from_millis(200)).await;
    assert!(root.query_selector(".agent-refused").unwrap().is_none());
    assert!(root.query_selector(".agent-chat").unwrap().is_none());

    // While it waits no page goes with the answer, and the box says what any session's does.
    click(&root, "button[data-action=hub]").await;
    click(&root, ".agent-line-open").await;
    let composer = find(&root, ".agent-chat textarea").await;
    find(&root, ".agent-chat textarea[placeholder^=\"Answer\"]").await;
    drop(composer);
    assert!(root.query_selector(".agent-about").unwrap().is_none());
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn a_question_with_many_choices_is_answered_in_the_chat() {
    let (root, handle, _) = agent_app(|demo, id| asks(demo, id, &["Yes", "Wait", "Never"]));
    let answer = find_text(&root, "button[data-action=agent-answer]", "Answer").await;
    assert!(
        root.query_selector("[data-action=agent-choice]")
            .unwrap()
            .is_none()
    );
    answer.unchecked_into::<HtmlElement>().click();
    find_text(&root, ".agent-chat", "Never").await;
    drop(handle);
    root.remove();
}

/// Runs `script` with `of`, for what browsers let only a script make.
fn script(of: &Element, script: &str) {
    js_sys::Function::new_with_args("of", script)
        .call1(&wasm_bindgen::JsValue::NULL, of)
        .unwrap();
}

/// A script's `data`, with a one-pixel PNG in it.
const PNG: &str = r#"
    const png = atob("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==");
    const data = new DataTransfer();
    data.items.add(new File([Uint8Array.from(png, c => c.charCodeAt(0))], "shot.png", { type: "image/png" }));
"#;
const PASTE: &str = r#"
    const paste = new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true });
    of.dataset.taken = !of.dispatchEvent(paste);
"#;
const DROP: &str = r#"
    for (const kind of ["dragover", "drop"])
        of.dispatchEvent(new DragEvent(kind, { dataTransfer: data, bubbles: true, cancelable: true }));
"#;

/// Waits until `root` holds `count` of `selector`.
async fn count_of(root: &Element, selector: &str, count: u32) {
    for _ in 0..100 {
        if root.query_selector_all(selector).unwrap().length() == count {
            return;
        }
        gloo_timers::future::sleep(Duration::from_millis(20)).await;
    }
    let now = root.query_selector_all(selector).unwrap().length();
    panic!("{now} of {selector}, not {count}");
}

#[wasm_bindgen_test]
async fn the_agents_chat_takes_images_pasted_and_dropped() {
    let (root, handle, _) = agent_app(|demo, id| {
        let answers = demo["machines"][0]["answers"].as_array_mut().unwrap();
        answers.push(serde_json::json!({
            "command": {
                "type": "send_prompt", "session_id": id, "text": "Look",
                "images": [{ "media_type": "image/png", "data": "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==" }],
            },
            "result": { "type": "applied" },
        }));
    });
    click(&root, ".agent-line-open").await;
    let field = find(&root, ".agent-chat textarea").await;
    let thumbnail = ".agent-chat .attachment img[src^=\"blob:\"]";
    script(&field, &format!("{PNG}{PASTE}"));
    count_of(&root, thumbnail, 1).await;
    // Anywhere on the chat, also its header, and pasted with the keyboard in no field.
    let header = find(&root, ".agent-chat .agent-header").await;
    script(&header, &format!("{PNG}{DROP}"));
    count_of(&root, thumbnail, 2).await;
    let page = web_sys::window().unwrap().document().unwrap();
    script(&page.body().unwrap(), &format!("{PNG}{PASTE}"));
    count_of(&root, thumbnail, 3).await;

    // Text stays the field's, also with the picture of itself a document sends along.
    let text = r#"data.setData("text/plain", "words"); data.setData("text/html", "<b>words</b>");"#;
    script(&field, &format!("{PNG}{text}{PASTE}"));
    assert_eq!(field.get_attribute("data-taken").as_deref(), Some("false"));
    let only = format!("const data = new DataTransfer();{text}{PASTE}");
    script(&field, &only);
    assert_eq!(field.get_attribute("data-taken").as_deref(), Some("false"));

    for left in [2, 1] {
        click(&root, ".agent-chat .attachment .chip-remove").await;
        count_of(&root, thumbnail, left).await;
    }
    type_into(&field, "Look");
    click(&root, ".agent-chat button.send:not(:disabled)").await;
    gloo_timers::future::sleep(Duration::from_millis(300)).await;
    // The demo takes these words with this image only; refused, they would be back.
    assert_eq!(field.unchecked_into::<HtmlTextAreaElement>().value(), "");
    count_of(&root, thumbnail, 0).await;
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn the_agents_chat_stays_where_its_header_was_dragged() {
    styled();
    let (root, handle, _) = agent_app(|_, _| {});
    click(&root, ".agent-line-open").await;
    let chat = find(&root, ".agent-chat").await;
    let before = chat.get_bounding_client_rect();
    // The pointer is no real one, so it cannot be captured.
    let drag = |by: i32| {
        format!(
            r#"of.setPointerCapture = () => {{}};
            const at = of.getBoundingClientRect();
            const send = (kind, x) => of.dispatchEvent(new PointerEvent(kind, {{
                bubbles: true, button: 0, buttons: kind === "pointerup" ? 0 : 1, clientX: x, clientY: at.y + 5 }}));
            send("pointerdown", at.x + 60); send("pointermove", at.x + 60 + {by});
            send("pointerup", at.x + 60 + {by}); send("pointermove", at.x);"#
        )
    };
    script(&find(&root, ".agent-chat .agent-header").await, &drag(-100));
    gloo_timers::future::sleep(Duration::from_millis(50)).await;
    let moved = chat.get_bounding_client_rect();
    assert!((before.x() - moved.x() - 100.0).abs() < 1.0);
    // Opened again it is there.
    click(&root, "button[data-action=agent-close]").await;
    gone(&root, ".agent-chat").await;
    click(&root, ".agent-line-open").await;
    let again = find(&root, ".agent-chat").await.get_bounding_client_rect();
    assert!((again.x() - moved.x()).abs() < 1.0);
    // Let go of while closed, it does not follow the pointer once open again.
    script(
        &find(&root, ".agent-chat .agent-header").await,
        r#"of.setPointerCapture = () => {};
        of.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0, buttons: 1 }));"#,
    );
    click(&root, "button[data-action=agent-close]").await;
    gone(&root, ".agent-chat").await;
    click(&root, ".agent-line-open").await;
    script(
        &find(&root, ".agent-chat .agent-header").await,
        r#"of.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, clientX: -50 }));"#,
    );
    gloo_timers::future::sleep(Duration::from_millis(50)).await;
    let still = find(&root, ".agent-chat").await.get_bounding_client_rect();
    assert!((still.x() - moved.x()).abs() < 1.0);
    // Never out of the window.
    script(
        &find(&root, ".agent-chat .agent-header").await,
        &drag(-9000),
    );
    gloo_timers::future::sleep(Duration::from_millis(50)).await;
    let shell = find(&root, ".shell").await.get_bounding_client_rect();
    let far = find(&root, ".agent-chat").await.get_bounding_client_rect();
    assert!((far.x() - shell.x() - 8.0).abs() < 1.0);
    drop(handle);
    root.remove();
}

/// Has the agent answer the person's last message, "Thanks. Does the release still go out
/// today?", with two replies that quote it.
fn replies(demo: &mut serde_json::Value, id: &str) {
    let machine = &mut demo["machines"][0];
    let log = machine["logs"][0].as_array_mut().unwrap();
    let mut seq = log.len();
    let reply = |item: &str, text: &str, quote: &str| {
        serde_json::json!({
            "type": "item_added",
            "item": {
                "id": item, "turn_id": "t6",
                "body": { "type": "assistant_message", "text": text },
                "reply_to": { "item_id": "i17", "quote": quote },
            },
        })
    };
    for body in [
        serde_json::json!({ "type": "turn_started", "turn_id": "t6" }),
        reply(
            "r1",
            "It goes out at 18:00.\nThe checklist passed.",
            "release still go out",
        ),
        reply("r2", "Staging is green too.", "go out today"),
        serde_json::json!({
            "type": "item_added",
            "item": { "id": "r3", "turn_id": "t6",
                "body": { "type": "assistant_message", "text": "(quiet)" } },
        }),
        serde_json::json!({ "type": "turn_completed", "turn_id": "t6" }),
    ] {
        seq += 1;
        log.push(serde_json::json!({
            "session_id": id, "seq": seq, "at": "2026-12-22T09:20:00Z", "body": body,
        }));
    }
    machine["machine"]["sessions"][0]["head_seq"] = seq.into();
}

#[wasm_bindgen_test]
async fn the_agents_replies_quote_what_they_answer_and_are_answered() {
    let (root, handle, _) = agent_app(|demo, id| {
        replies(demo, id);
        let answers = demo["machines"][0]["answers"].as_array_mut().unwrap();
        for (text, to) in [("Thanks", "r1"), ("Hold it", "i17")] {
            answers.push(serde_json::json!({
                "command": {
                    "type": "send_prompt", "session_id": id, "text": text,
                    "reply_to": { "item_id": to },
                },
                "result": { "type": "applied" },
            }));
        }
    });
    click(&root, ".agent-line-open").await;
    let said = find_text(&root, ".agent-chat .entry.said", "It goes out at 18:00.").await;
    // The reply quotes the person's words it answers; the quiet line after it is left out.
    let quote = said.query_selector(".reply-quote").unwrap().unwrap();
    assert_eq!(quote.text_content().unwrap(), "Yourelease still go out");
    let chat = find(&root, ".agent-chat .transcript").await;
    assert!(!chat.text_content().unwrap().contains("(quiet)"));
    // Its quote goes to the message, which shows it for a moment.
    quote.unchecked_into::<HtmlElement>().click();
    find_text(&root, ".agent-chat .entry.user.flash", "Does the release").await;
    // Under that message, how many replies it got.
    find_text(
        &root,
        ".agent-chat button[data-action=replies]",
        "2 replies",
    )
    .await;

    // R on a message replies to it; the composer says to what, and Escape takes it back
    // without closing the chat.
    press_in(&said, "r");
    let bar = find(&root, ".agent-chat .reply-bar").await;
    assert_eq!(
        bar.query_selector(".reply-bar-line")
            .unwrap()
            .unwrap()
            .text_content()
            .unwrap(),
        "It goes out at 18:00."
    );
    find_text(&root, ".agent-chat .reply-bar-who", "Replying to Juniper").await;
    press_in(&find(&root, ".agent-chat textarea").await, "Escape");
    gone(&root, ".agent-chat .reply-bar").await;
    find(&root, ".agent-chat").await;
    // Reply sends the message it answers, and the bar goes with it.
    said.query_selector("button[data-action=reply]")
        .unwrap()
        .unwrap()
        .unchecked_into::<HtmlElement>()
        .click();
    find(&root, ".agent-chat .reply-bar").await;
    let textarea = find(&root, ".agent-chat textarea").await;
    type_into(&textarea, "Thanks");
    click(&root, ".agent-chat button.send:not(:disabled)").await;
    gone(&root, ".agent-chat .reply-bar").await;
    gloo_timers::future::sleep(Duration::from_millis(300)).await;
    let left = find(&root, ".agent-chat textarea").await;
    assert_eq!(left.unchecked_into::<HtmlTextAreaElement>().value(), "");

    // The replies view: the message and only its replies, and what is written there answers it.
    click(&root, ".agent-chat button[data-action=replies]").await;
    find_text(&root, ".agent-chat .replies-head", "Replies").await;
    find(
        &root,
        ".agent-chat textarea[placeholder=\"Reply to your message\"]",
    )
    .await;
    let shown = find(&root, ".agent-chat .transcript")
        .await
        .text_content()
        .unwrap();
    for wanted in [
        "Does the release",
        "2 replies",
        "It goes out at 18:00.",
        "Staging is green",
    ] {
        assert!(shown.contains(wanted), "{wanted} in {shown}");
    }
    assert!(!shown.contains("padding fix"), "{shown}");
    type_into(&find(&root, ".agent-chat textarea").await, "Hold it");
    click(&root, ".agent-chat button.send:not(:disabled)").await;
    gloo_timers::future::sleep(Duration::from_millis(300)).await;
    let left = find(&root, ".agent-chat textarea").await;
    assert_eq!(left.unchecked_into::<HtmlTextAreaElement>().value(), "");
    assert!(
        root.query_selector(".agent-chat .composer-error")
            .unwrap()
            .is_none()
    );
    find_text(
        &root,
        ".agent-chat button[data-action=replies-back]",
        "Juniper",
    )
    .await;
    click(&root, ".agent-chat button[data-action=replies-back]").await;
    gone(&root, ".agent-chat .replies-head").await;
    find_text(&root, ".agent-chat .transcript", "padding fix").await;
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn a_message_from_the_agents_chat_names_a_page_only_when_it_was_added() {
    let (root, handle, _) = agent_app(|demo, id| {
        takes_message(demo, id, "What waits?\n\n(On screen in herder: Hub)");
        takes_message(demo, id, "/compact");
        takes_message(demo, id, "Thanks");
    });
    // The Board and the chats offer nothing.
    click(&root, "button[data-action=chats]").await;
    click(&root, ".agent-line-open").await;
    find(
        &root,
        ".agent-chat textarea[placeholder=\"Message Juniper\"]",
    )
    .await;
    find(&root, ".agent-chat button[title=\"Attach images\"]").await;

    // The demo takes these words only, so a message it did not take comes back.
    let send = async |text: &str| {
        type_into(&find(&root, ".agent-chat textarea").await, text);
        click(&root, ".agent-chat button.send:not(:disabled)").await;
        gloo_timers::future::sleep(Duration::from_millis(300)).await;
        let left = find(&root, ".agent-chat textarea").await;
        left.unchecked_into::<HtmlTextAreaElement>().value()
    };
    let add = async || {
        click(&root, ".agent-chat button[data-action=attach]").await;
        click(&root, ".agent-chat button[data-action=attach-page]").await;
        find(&root, ".agent-about").await;
    };
    // Another page names nothing by itself; its attach menu offers it.
    click(&root, "button[data-action=hub]").await;
    find(&root, ".agent-chat button[title=Attach]").await;
    assert!(root.query_selector(".agent-about").unwrap().is_none());
    assert_eq!(send("Thanks").await, "");
    click(&root, ".agent-chat button[data-action=attach]").await;
    find_text(
        &root,
        ".agent-chat button[data-action=attach-page]",
        "This page: Hub",
    )
    .await;
    // Escape closes the menu alone.
    press_in(
        &find(&root, "button[data-action=attach-page]").await,
        "Escape",
    );
    gone(&root, ".attach-menu").await;
    find(&root, ".agent-chat").await;
    add().await;
    find_text(&root, ".agent-about", "About: Hub").await;
    // A command carries none and leaves it; one that did not go has it back; one message takes it.
    assert_eq!(send("/compact").await, "");
    find(&root, ".agent-about").await;
    assert_eq!(send("Nobody takes this").await, "Nobody takes this");
    find(&root, ".agent-about").await;
    assert_eq!(send("What waits?").await, "");
    gone(&root, ".agent-about").await;
    assert_eq!(send("Thanks").await, "");

    // Taken off, or with the chat closed, it is gone.
    add().await;
    click(&root, "button[data-action=agent-about-off]").await;
    gone(&root, ".agent-about").await;
    add().await;
    click(&root, "button[data-action=agent-close]").await;
    gone(&root, ".agent-chat").await;
    click(&root, ".agent-line-open").await;
    find(&root, ".agent-chat textarea").await;
    assert!(root.query_selector(".agent-about").unwrap().is_none());

    // What is not sent is there again, also in full.
    type_into(&find(&root, ".agent-chat textarea").await, "And then");
    click(&root, "button[data-action=agent-close]").await;
    gone(&root, ".agent-chat").await;
    click(&root, ".agent-line-open").await;
    click(&root, "button[data-action=agent-full]").await;
    let full = find(&root, "main .session-view textarea.prompt").await;
    assert_eq!(
        full.unchecked_into::<HtmlTextAreaElement>().value(),
        "And then"
    );
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn the_unsent_words_are_kept_for_the_person_who_wrote_them() {
    let storage = web_sys::window().unwrap().local_storage().unwrap();
    let storage = storage.unwrap();
    let mut me = String::new();
    // What the browser keeps shows to its writer only, also after the page loads again.
    for (of_me, shown) in [(true, "Look at this"), (false, "")] {
        let (demo, _) = agent_demo(None);
        let person = demo["machines"][0]["machine"]["person_id"].as_str();
        person.unwrap().clone_into(&mut me);
        let of = if of_me { me.as_str() } else { "someone" };
        let kept = format!("{of}\nLook at this");
        let client = Client::open_demo(serde_json::from_value(demo).unwrap());
        // An app taken down cleans up a moment later, the one before this too.
        gloo_timers::future::sleep(Duration::from_millis(200)).await;
        let (root, handle) = mount_demo_with(client, Some(&kept));
        click(&root, ".agent-line-open").await;
        let field = find(&root, ".agent-chat textarea").await;
        gloo_timers::future::sleep(Duration::from_millis(100)).await;
        assert_eq!(field.unchecked_ref::<HtmlTextAreaElement>().value(), shown);
        type_into(&field, "New");
        gloo_timers::future::sleep(Duration::from_millis(50)).await;
        let now = storage.get_item("herder.agentDraft").unwrap();
        assert_eq!(now, Some(format!("{me}\nNew")));
        // Signed out, the window goes and they with it.
        drop(handle);
        gloo_timers::future::sleep(Duration::from_millis(200)).await;
        assert_eq!(storage.get_item("herder.agentDraft").unwrap(), None);
        root.remove();
    }
}

/// Leaves the demo with no agent, and its hub saying `agent`.
fn without_agent(demo: &mut serde_json::Value, agent: serde_json::Value) {
    let machine = &mut demo["machines"][0];
    let sessions = machine["machine"]["sessions"].as_array_mut().unwrap();
    sessions.remove(0);
    machine["logs"].as_array_mut().unwrap().remove(0);
    hub_answers(
        demo,
        serde_json::json!({ "type": "get_personal_agent" }),
        serde_json::json!({ "type": "personal_agent", "agent": agent }),
    );
}

#[wasm_bindgen_test]
async fn while_no_agent_runs_its_chat_says_why_and_keeps_the_words() {
    let (root, handle, _) = agent_app(|demo, _| {
        without_agent(
            demo,
            serde_json::json!({
                "enabled": true, "name": "Juniper", "default_name": "Juniper",
                "waiting": "no machine marked 24/7 is online",
            }),
        );
    });
    let why = "Waiting: no machine marked 24/7 is online";
    find_text(&root, ".agent-line .agent-line-text.attention", why).await;
    click(&root, ".agent-line-open").await;
    find_text(&root, ".agent-chat .no-agent", why).await;
    find_text(
        &root,
        ".no-agent",
        "What you write is kept until Juniper runs.",
    )
    .await;
    find(&root, ".agent-chat button.send:disabled").await;
    // An image dropped here is kept too, and the browser does not open it.
    script(
        &find(&root, ".agent-chat .agent-header").await,
        &format!("{PNG}{DROP}"),
    );
    count_of(&root, ".agent-chat .attachment img", 1).await;
    type_into(
        &find(&root, ".agent-chat textarea").await,
        "Look at the flaky test",
    );
    press("Escape");
    gone(&root, ".agent-chat").await;
    click(&root, ".agent-line-open").await;
    let kept = find(&root, ".agent-chat textarea").await;
    assert_eq!(
        kept.unchecked_into::<HtmlTextAreaElement>().value(),
        "Look at the flaky test"
    );
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn the_integration_off_hides_the_line_unless_an_agent_is_listed() {
    let off = || serde_json::json!({ "name": "Juniper", "default_name": "Juniper" });
    let (root, handle, _) = agent_app(|demo, _| without_agent(demo, off()));
    find(&root, "nav.sidebar .machines .reach.online").await;
    gloo_timers::future::sleep(Duration::from_millis(300)).await;
    assert!(root.query_selector(".agent-line").unwrap().is_none());
    press("j");
    gloo_timers::future::sleep(Duration::from_millis(100)).await;
    assert!(root.query_selector(".agent-chat").unwrap().is_none());
    drop(handle);
    root.remove();

    let (root, handle, _) = agent_app(|demo, _| {
        hub_answers(
            demo,
            serde_json::json!({ "type": "get_personal_agent" }),
            serde_json::json!({ "type": "personal_agent", "agent": off() }),
        );
    });
    find_text(&root, ".agent-line-text", "Ready").await;
    drop(handle);
    root.remove();
}

/// A CBOR head of `major` type with argument `len`.
fn cbor(major: u8, len: usize) -> Vec<u8> {
    match u8::try_from(len) {
        Ok(len) if len < 24 => vec![major << 5 | len],
        Ok(len) => vec![major << 5 | 24, len],
        Err(_) => {
            let mut head = vec![major << 5 | 25];
            head.extend(u16::try_from(len).unwrap().to_be_bytes());
            head
        }
    }
}

fn cbor_bytes(value: &[u8]) -> Vec<u8> {
    let mut encoded = cbor(2, value.len());
    encoded.extend(value);
    encoded
}

fn cbor_text(value: &str) -> Vec<u8> {
    let mut encoded = cbor(3, value.len());
    encoded.extend(value.as_bytes());
    encoded
}

/// Creates a passkey from `creation`, as a platform authenticator on `app.herder.sh` would: its
/// registration, and the passkey exported as [`assert`] signs with it.
fn create(creation: &PasskeyCreation) -> (PasskeyRegistration, String) {
    let rng = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).unwrap();
    let key =
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref(), &rng).unwrap();
    let mut credential_id = [0u8; 16];
    rng.fill(&mut credential_id).unwrap();
    let client_data = serde_json::to_vec(&serde_json::json!({
        "type": "webauthn.create",
        "challenge": creation.challenge,
        "origin": "https://app.herder.sh",
        "crossOrigin": false,
    }))
    .unwrap();
    // The RP id hash; user present and verified, backed up, attested; counter 0; no AAGUID.
    let mut auth_data = digest(&SHA256, PASSKEY_RP_ID.as_bytes()).as_ref().to_vec();
    auth_data.push(0x01 | 0x04 | 0x08 | 0x10 | 0x40);
    auth_data.extend([0; 4]);
    auth_data.extend([0; 16]);
    auth_data.extend(16u16.to_be_bytes());
    auth_data.extend(credential_id);
    // The public key as a COSE_Key: EC2, ES256, P-256, x, y.
    let point = key.public_key().as_ref();
    auth_data.extend(cbor(5, 5));
    auth_data.extend([0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21]);
    auth_data.extend(cbor_bytes(&point[1..33]));
    auth_data.push(0x22);
    auth_data.extend(cbor_bytes(&point[33..65]));
    let mut attestation = cbor(5, 3);
    attestation.extend(cbor_text("fmt"));
    attestation.extend(cbor_text("none"));
    attestation.extend(cbor_text("attStmt"));
    attestation.extend(cbor(5, 0));
    attestation.extend(cbor_text("authData"));
    attestation.extend(cbor_bytes(&auth_data));
    let id = URL_SAFE_NO_PAD.encode(credential_id);
    let exported = format!(
        "{id}.{}.{}",
        URL_SAFE_NO_PAD.encode(pkcs8.as_ref()),
        creation.user_handle
    );
    let registration = PasskeyRegistration {
        id: id.clone(),
        raw_id: id,
        response: RegistrationResponse {
            client_data_json: URL_SAFE_NO_PAD.encode(client_data),
            attestation_object: URL_SAFE_NO_PAD.encode(attestation),
        },
        kind: "public-key".to_owned(),
    };
    (registration, exported)
}

/// The passkeys of someone new to herder: none until they create one, then that one.
fn new_passkeys() -> Passkeys {
    let made: Arc<Mutex<Option<String>>> = Arc::default();
    let signs = Arc::clone(&made);
    Passkeys::new(
        move |challenge| {
            let made = signs.lock().unwrap().clone();
            Box::pin(async move {
                let made = made.ok_or("No passkey was chosen.")?;
                Ok(assert(&made, &challenge))
            })
        },
        move |creation, _| {
            let (registration, exported) = create(&creation);
            *made.lock().unwrap() = Some(exported);
            Box::pin(async move { Ok(registration) })
        },
    )
}

/// The value of the text field `selector` under `root`, once it has one.
async fn value_of(root: &Element, selector: &str) -> String {
    let started = js_sys::Date::now();
    loop {
        let field = find(root, selector).await;
        let value = field.unchecked_ref::<HtmlTextAreaElement>().value();
        if !value.is_empty() {
            return value;
        }
        assert!(
            js_sys::Date::now() - started < TIMEOUT.as_millis() as f64,
            "{selector} stayed empty; the page: {}",
            root.inner_html()
        );
        gloo_timers::future::sleep(Duration::from_millis(50)).await;
    }
}

#[wasm_bindgen_test]
async fn an_owner_invites_a_member_who_joins_from_another_browser() {
    let Some(daemon) = daemon() else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let stamp = js_sys::Date::now();
    let owner_profile = format!("herder-web-owner-{stamp}");
    let (owner, owner_handle) = mount(&owner_profile, passkeys(daemon.passkey));
    sign_in(&owner, &daemon).await;
    find(&owner, "nav.sidebar .machines .reach.online").await;

    // People lists the owner; Invite makes a link for the machine they own.
    click(&owner, "button[data-action=people]").await;
    find_text(&owner, ".people li[data-person]", "You").await;
    click(&owner, "button[data-action=invite]").await;
    find(
        &owner,
        "[data-sheet=invite] input[data-machine=\"browser-host\"]:checked",
    )
    .await;
    click(&owner, "button[data-action=create-invite]:enabled").await;
    let link = value_of(&owner, "textarea[data-link=invite]").await;
    assert!(link.starts_with("herder://invite?"), "{link}");
    assert!(link.contains("role=member"), "{link}");
    click(&owner, "[data-sheet=invite] button[data-action=cancel]").await;

    // A browser whose machines know the person offers the passkey they have, not a new one.
    click(&owner, "button[data-action=add-machine]").await;
    type_into(&paste_field(&owner).await, &link);
    find_text(&owner, "button[data-action=join]", "Join with your passkey").await;
    assert!(owner.query_selector("input#join-name").unwrap().is_none());

    // In another browser profile, someone new pastes it and joins with a new passkey.
    let name = format!("Lina {stamp}");
    let member_profile = format!("herder-web-member-{stamp}");
    let (member, member_handle) = mount(&member_profile, new_passkeys());
    type_into(&paste_field(&member).await, &link);
    type_into(&find(&member, "input#join-name").await, &name);
    click(&member, "button[data-action=join]").await;
    let row = find(&member, "nav.sidebar .machines button[data-host]").await;
    assert_eq!(row.text_content().unwrap().trim(), "browser-test");

    // The owner sees them among the people, as a member.
    click(&owner, "button[data-action=board]").await;
    click(&owner, "button[data-action=people]").await;
    let joined = find_text(&owner, ".people li[data-person]", &name).await;
    let role = joined
        .query_selector("select.value-menu")
        .unwrap()
        .expect("a role menu");
    assert_eq!(role.unchecked_ref::<HtmlSelectElement>().value(), "member");
    drop((owner_handle, member_handle));
    owner.remove();
    member.remove();
}

#[wasm_bindgen_test]
async fn a_terminal_signs_in_once_the_web_app_approves_its_code() {
    let Some(daemon) = daemon() else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let stamp = js_sys::Date::now();
    let profile = format!("herder-web-approver-{stamp}");
    let (root, handle) = mount(&profile, passkeys(daemon.passkey));
    sign_in(&root, &daemon).await;
    find(&root, "nav.sidebar .machines .reach.online").await;

    // A terminal asks to sign in, as `herder login` does, and shows its code.
    let code: Arc<Mutex<Option<String>>> = Arc::default();
    let signed_in: Arc<Mutex<Option<Result<String, String>>>> = Arc::default();
    let terminal = Client::open(
        format!("herder-web-terminal-{stamp}"),
        "herder-tui/0".into(),
    )
    .unwrap();
    let (shown, done) = (Arc::clone(&code), Arc::clone(&signed_in));
    let target = FleetMachine::at(
        vec![daemon.tunnel.to_owned()],
        daemon.fingerprint.to_owned(),
    );
    wasm_bindgen_futures::spawn_local(async move {
        let machine = terminal
            .log_in(target, move |code, _| {
                *shown.lock().unwrap() = Some(code.to_owned())
            })
            .await;
        *done.lock().unwrap() = Some(machine.map(|m| m.name).map_err(|e| e.to_string()));
    });
    let started = js_sys::Date::now();
    let code = loop {
        if let Some(code) = code.lock().unwrap().clone() {
            break code;
        }
        assert!(
            js_sys::Date::now() - started < TIMEOUT.as_millis() as f64,
            "no login code"
        );
        gloo_timers::future::sleep(Duration::from_millis(50)).await;
    };

    // The person types it under You › Approve a sign-in, checks it and approves.
    click(&root, "button[data-action=you]").await;
    click(&root, "button[data-action=approve]").await;
    // A code nothing waits with offers no approval.
    let paste = find(&root, "textarea#approve-paste").await;
    type_into(&paste, "ZZZ-ZZZ");
    click(&root, "button[data-action=continue]").await;
    find_text(
        &root,
        ".approve-page .error",
        "Nothing waits to sign in with that code",
    )
    .await;
    assert!(
        root.query_selector("button[data-action=approve-request]")
            .unwrap()
            .is_none()
    );
    type_into(&paste, &code);
    click(&root, "button[data-action=continue]").await;
    find_text(&root, ".approval h2", "Sign in a terminal on browser-test").await;
    find(&root, &format!(".code-halves[data-code=\"{code}\"]")).await;
    // The daemon tells which device waits, how it comes and since when. The test opens the
    // tunnel listener itself, so no tunnel names an address.
    find_text(
        &root,
        ".approval dd[data-fact=\"Calls itself\"]",
        "herder-tui/0",
    )
    .await;
    find_text(
        &root,
        ".approval dd[data-fact=Address]",
        "Not known: it comes through a tunnel",
    )
    .await;
    find_text(&root, ".approval dd[data-fact=Started]", "(just now)").await;
    find_text(
        &root,
        ".approval .footnote",
        "Approve only a login you started just now.",
    )
    .await;
    click(&root, "button[data-action=approve-request]").await;
    find_text(
        &root,
        ":not(.hidden) > .approval.done h2",
        "The terminal on browser-test is signed in",
    )
    .await;

    // The terminal is signed in.
    let started = js_sys::Date::now();
    loop {
        if let Some(result) = signed_in.lock().unwrap().clone() {
            assert_eq!(result, Ok("browser-test".to_owned()));
            break;
        }
        assert!(
            js_sys::Date::now() - started < TIMEOUT.as_millis() as f64,
            "not signed in"
        );
        gloo_timers::future::sleep(Duration::from_millis(50)).await;
    }
    drop(handle);
    root.remove();
}

/// Adds the daemon's hub, then a Telegram bot named after `now` on the daemon, and opens its
/// page: the bot's id. Telegram, so that Slack has no bot until the test that adds one.
async fn add_telegram_bot(root: &Element, daemon: &Daemon, now: u64) -> String {
    click(root, "button[data-action=add-machine]").await;
    paste(root, daemon.hub_tunnel, daemon.hub_fingerprint).await;
    find(
        root,
        "nav.sidebar .machines button[data-host=\"browser-hub\"] .reach.online",
    )
    .await;
    click(root, "button[data-action=integrations]").await;
    click(root, "button[data-integration=telegram]").await;
    // Telegram opens its bots once it has one, else the sheet that adds one.
    let started = js_sys::Date::now();
    loop {
        if root
            .query_selector("[data-sheet=add-bot]")
            .unwrap()
            .is_some()
        {
            break;
        }
        if let Some(add) = root.query_selector("button[data-action=add-bot]").unwrap() {
            add.unchecked_into::<HtmlElement>().click();
            break;
        }
        assert!(js_sys::Date::now() - started < TIMEOUT.as_millis() as f64);
        gloo_timers::future::sleep(Duration::from_millis(50)).await;
    }
    let sheet = find(root, "[data-sheet=add-bot]").await;
    select(&sheet, "select#bot-machine", "browser-host").await;
    select(&sheet, "select#bot-chat", "telegram").await;
    type_into(
        &find(&sheet, "input#bot-name").await,
        &format!("Memo {now}"),
    );
    type_into(&find(&sheet, "input#bot-token").await, "123:telegram-test");
    click(&sheet, "button[data-action=save-bot]:enabled").await;
    let bot_id = format!("memo-{now}");
    // Saved, the sheet closes; from the catalog, Telegram's row opens its bots.
    let started = js_sys::Date::now();
    while root
        .query_selector("[data-sheet=add-bot]")
        .unwrap()
        .is_some()
    {
        assert!(
            js_sys::Date::now() - started < TIMEOUT.as_millis() as f64,
            "the bot was not added: {}",
            root.inner_html()
        );
        gloo_timers::future::sleep(Duration::from_millis(50)).await;
    }
    if let Some(row) = root
        .query_selector("button[data-integration=telegram]")
        .unwrap()
    {
        // The sheet closes only once the bot is listed, so the row opens its bots at once
        // and no longer offers to set Telegram up.
        assert!(
            row.query_selector("[data-action=set-up]")
                .unwrap()
                .is_none(),
            "Telegram still offers to set up once its bot was saved"
        );
        row.unchecked_into::<HtmlElement>().click();
    }
    click(root, &format!("button[data-bot=\"{bot_id}\"]")).await;
    find_text(root, ".bot-page", "Telegram bot on browser-test").await;
    bot_id
}

#[wasm_bindgen_test]
async fn an_owner_sets_a_persons_switches_and_adds_a_fact_to_a_bots_memory() {
    let Some(daemon) = daemon() else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let now = js_sys::Date::now() as u64;
    let profile = format!("herder-web-memory-{now}");
    let (root, handle) = mount(&profile, passkeys(daemon.passkey));
    sign_in(&root, &daemon).await;
    find(&root, "nav.sidebar .machines .reach.online").await;
    add_telegram_bot(&root, &daemon, now).await;

    // A person, then their sheet: turning on Get notified makes their role a custom one.
    type_into(
        &find(&root, ".add-person input[name=member]").await,
        "u0kim",
    );
    type_into(&find(&root, ".add-person input[name=person]").await, "Kim");
    click(&root, ".add-person button[data-action=add-person]").await;
    click(&root, "[data-person=U0KIM] button[data-action=open-person]").await;
    let sheet = find(&root, "[data-sheet=bot-person]").await;
    click(&sheet, "[data-switch=notify] input").await;
    find_text(&root, "[data-sheet=bot-person] [data-role]", "Role: Custom").await;
    click(&root, "[data-sheet=bot-person] button[data-action=done]").await;

    // The bot remembers nothing yet; a fact added stays, and the page counts it.
    find_text(&root, "button[data-action=open-memory]", "Nothing yet").await;
    click(&root, "button[data-action=open-memory]").await;
    let sheet = find(&root, "[data-sheet=bot-knowledge]").await;
    type_into(
        &find(&sheet, "input[name=fact]").await,
        "Ada leads the payments team",
    );
    click(&sheet, "button[data-action=add-fact]").await;
    let fact = find_text(&sheet, "[data-fact]", "Ada leads the payments team").await;
    assert!(
        fact.text_content()
            .unwrap_or_default()
            .contains("Added by an owner")
    );
    click(&sheet, "button[data-action=done]").await;
    find_text(&root, "button[data-action=open-memory]", "1 fact").await;
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn an_owner_renames_a_project_and_sets_its_setup_command() {
    let Some(daemon) = daemon() else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let now = js_sys::Date::now() as u64;
    let profile = format!("herder-web-project-{now}");
    let (root, handle) = mount(&profile, passkeys(daemon.passkey));
    sign_in(&root, &daemon).await;
    find(&root, "nav.sidebar .machines .reach.online").await;

    // The machine's page lists its project, which opens its settings.
    click(
        &root,
        "nav.sidebar .machines button[data-host=\"browser-host\"]",
    )
    .await;
    click(&root, ".projects-card button[data-project]").await;
    let page = find(&root, ".project-settings").await;
    find_text(&page, ".project-head", "On 1 machine").await;

    // Renamed, the machine lists it by its new name.
    let name = format!("App {now}");
    type_into(&find(&page, "input[name=project-name]").await, &name);
    click(&page, "button[data-action=save-name]").await;
    find_text(&root, ".project-head h2", &name).await;

    // A setup command saved is what the machine has next.
    type_into(
        &find(&root, ".project-settings input[name=setup-command]").await,
        "make setup",
    );
    click(&root, ".project-settings button[data-action=save-setup]").await;
    let started = js_sys::Date::now();
    loop {
        let field = find(&root, ".project-settings input[name=setup-command]").await;
        // The form is drawn afresh from what the machine lists once it took the change.
        if field.unchecked_ref::<HtmlInputElement>().value() == "make setup"
            && field.get_attribute("data-saved").as_deref() == Some("make setup")
        {
            break;
        }
        assert!(
            js_sys::Date::now() - started < TIMEOUT.as_millis() as f64,
            "the setup command was not saved: {}",
            root.inner_html()
        );
        gloo_timers::future::sleep(Duration::from_millis(50)).await;
    }
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn the_hub_area_holds_devices_machines_and_providers_and_old_places_open_in_it() {
    let Some(daemon) = daemon() else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let profile = format!("herder-web-hub-area-{}", js_sys::Date::now());
    let (root, handle) = mount(&profile, passkeys(daemon.passkey));
    sign_in(&root, &daemon).await;
    find(&root, "nav.sidebar .machines .reach.online").await;
    // One Hub entry: no separate Providers or All machines.
    assert!(
        root.query_selector("nav.sidebar button[data-action=providers]")
            .unwrap()
            .is_none()
    );
    let sidebar = root
        .query_selector("nav.sidebar")
        .unwrap()
        .expect("the sidebar")
        .text_content()
        .unwrap_or_default();
    assert!(!sidebar.contains("All machines"), "{sidebar}");
    let selected = |section: &'static str| {
        format!(".hub-tabs button[data-section={section}][aria-current=page]")
    };
    click(&root, "nav.sidebar button[data-action=hub]").await;
    find(&root, &selected("overview")).await;

    // Each tab shows its section.
    click(&root, ".hub-tabs button[data-section=devices]").await;
    find(&root, &selected("devices")).await;
    find(&root, "button[data-action=add-device]").await;
    assert!(
        root.query_selector("button[data-action=add-passkey]")
            .unwrap()
            .is_none()
    );
    click(&root, ".hub-tabs button[data-section=machines]").await;
    find(&root, &selected("machines")).await;
    // One Add over every section; on Machines it opens on a computer to run agents.
    click(&root, "button[data-action=hub-add]").await;
    let sheet = find(&root, "[data-sheet=add-device]").await;
    find(&sheet, "[data-adding=computer]").await;
    find_text(
        &sheet,
        "[data-help=install-command]",
        "curl -fsSL https://herder.sh/install | sh",
    )
    .await;
    click(&sheet, "button[data-action=back]").await;
    find(&sheet, "[data-adding=choices] button[data-device=browser]").await;
    click(&root, ".sheet-backdrop").await;
    gone(&root, "[data-sheet=add-device]").await;
    click(&root, ".hub-tabs button[data-section=providers]").await;
    find(&root, &selected("providers")).await;
    find_text(
        &root,
        ".provider[data-provider=fake] .session-title",
        "Account 1",
    )
    .await;

    // The old places open inside it, under their tab: an account's page, the Machines
    // shortcut, a machine's page, and Add machine.
    click(&root, ".provider[data-provider=fake] button.task-row").await;
    find(&root, ".account-page").await;
    find(&root, &selected("providers")).await;
    click(&root, "button[data-action=board]").await;
    gone(&root, ".hub-tabs").await;
    press("2");
    find(&root, &selected("machines")).await;
    find(&root, "nav.sidebar button[data-action=hub].selected").await;
    click(&root, "nav.sidebar .machines button[data-host]").await;
    find(&root, ".machine-page").await;
    find(&root, &selected("machines")).await;
    assert!(
        root.query_selector("nav.sidebar button[data-action=hub].selected")
            .unwrap()
            .is_none(),
        "only the machine's own row is marked"
    );
    click(&root, "nav.sidebar button[data-action=add-machine]").await;
    paste_field(&root).await;
    find(&root, &selected("machines")).await;
    // And You keeps its own devices too.
    click(&root, "nav.sidebar button[data-action=you]").await;
    find(&root, "button[data-action=add-passkey]").await;
    gone(&root, ".hub-tabs").await;
    drop(handle);
    root.remove();
}

/// The page as `index.html` starts it: it reads the browser's permission for loopback before
/// it opens the client, then shows the welcome page (or the window, for a profile with
/// machines).
#[wasm_bindgen_test]
async fn the_page_starts() {
    let body = web_sys::window()
        .unwrap()
        .document()
        .unwrap()
        .body()
        .unwrap();
    let before = body.child_element_count();
    herder_web::start();
    let started = js_sys::Date::now();
    while body
        .query_selector("button[data-action=sign-in], nav.sidebar")
        .unwrap()
        .is_none()
    {
        assert!(
            js_sys::Date::now() - started < TIMEOUT.as_millis() as f64,
            "the page never started"
        );
        gloo_timers::future::TimeoutFuture::new(50).await;
    }
    // What it mounted goes, so it answers no other test's keys.
    while body.child_element_count() > before {
        body.last_element_child().unwrap().remove();
    }
}

#[wasm_bindgen_test]
async fn a_broken_link_says_what_is_wrong_and_where_to_get_a_good_one() {
    // No machine needed: the page reads the link before it reaches anything.
    let profile = format!("herder-web-bad-link-{}", js_sys::Date::now());
    let (root, handle) = mount(&profile, passkeys(""));
    let paste = paste_field(&root).await;
    find_text(&root, "[data-help=where-to-get]", "A web browser").await;
    type_into(&paste, "herder://fleet?person=Robin");
    let said = find_text(&root, "p.error", "This link is incomplete").await;
    assert!(
        said.text_content()
            .unwrap()
            .contains("Hub › Add › A web browser › No herder on that computer?"),
        "{}",
        said.text_content().unwrap()
    );
    assert!(
        root.query_selector("button[data-action=passkey]")
            .unwrap()
            .is_none()
    );
    type_into(&paste, "my laptop");
    find_text(&root, "p.error", "That isn't a herder link").await;
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn a_link_to_machines_a_browser_cant_reach_offers_herder_on_this_computer() {
    // No machine needed: the page reads the link's addresses before it reaches anything.
    let profile = format!("herder-web-out-of-reach-{}", js_sys::Date::now());
    let (root, handle) = mount(&profile, passkeys(""));
    let fp = "aa".repeat(32);
    let link = |hub: &str| {
        format!(
            "herder://fleet?person=Robin&passkey=cHJvYmU&host={hub}&fp={fp}&name=vault&id=hub-1\
             &wgkey=k&wgpeer=p&wgip=10.99.0.2&wghub=10.99.0.1%3A7447&wgend=vault.invalid%3A51820\
             &host=hub%3A%2F%2F&fp={fp}&name=devbox&id=mac-1"
        )
    };
    let paste = paste_field(&root).await;
    // The hub only on the LAN, and a machine reached only through it.
    type_into(&paste, &link("10.0.0.2%3A7447"));
    // Signing in tries herder on this computer first, so nothing is said yet.
    find(&root, "button[data-action=passkey]").await;
    assert!(
        root.query_selector("[data-help=out-of-reach]")
            .unwrap()
            .is_none()
    );
    // Claiming doesn't: it says so at once, and offers nothing to press.
    type_into(
        &paste,
        &format!("herder://own?host=10.0.0.2%3A7447&fp={fp}&code=ABC-DEF&name=devbox"),
    );
    let said = find_text(
        &root,
        "[data-help=out-of-reach]",
        "devbox has no address a browser can reach. Give it a wss:// address",
    )
    .await;
    let help = said
        .query_selector("a")
        .unwrap()
        .expect("a link to set one up");
    assert!(
        help.get_attribute("href")
            .unwrap()
            .ends_with("docs/public-access.md")
    );
    assert!(
        root.query_selector("button[data-action=claim-now]")
            .unwrap()
            .is_none()
    );
    // With a wss:// address, the hub is one to sign in to.
    type_into(&paste, &link("wss%3A%2F%2Fvault.invalid"));
    find(&root, "button[data-action=passkey]").await;
    gone(&root, "[data-help=out-of-reach]").await;
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn a_hub_a_browser_cant_reach_is_signed_in_to_through_herder_on_this_computer() {
    let (Some(daemon), Some(hub)) = (daemon(), option_env!("HERDER_BROWSER_HUB_ADDRESS")) else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let profile = format!("herder-web-bridge-{}", js_sys::Date::now());
    // Loaded while the browser would ask: nothing reaches for loopback until a click.
    let (root, handle, client) = mount_holding_loopback(&profile, passkeys(daemon.passkey));
    let credential = daemon.passkey.split('.').next().unwrap();
    // The hub only at a host:port, as a LAN-only hub's link has it.
    let link = format!(
        "herder://fleet?person=alice&passkey={credential}&host={}&fp={}&name=browser-hub",
        String::from(js_sys::encode_uri_component(hub)),
        daemon.hub_fingerprint
    );
    type_into(&paste_field(&root).await, &link);
    click(&root, "button[data-action=passkey]").await;
    // The daemon on this computer carries the page to its hub.
    find(
        &root,
        "nav.sidebar .machines button[data-host=\"browser-hub\"] .reach.online",
    )
    .await;
    let reached = client
        .machines()
        .into_iter()
        .find(|machine| machine.fingerprint == daemon.hub_fingerprint)
        .expect("the hub, signed in to");
    let bridge = herder_web::bridge::url(daemon.hub_fingerprint).unwrap();
    assert_eq!(reached.address.as_deref(), Some(bridge.as_str()));
    assert!(
        reached.addresses.contains(&bridge),
        "{:?}",
        reached.addresses
    );
    drop(handle);
    root.remove();
}

async fn wait_for_daemon(fingerprint: &str, mut fingerprints: impl FnMut() -> Vec<String>) {
    let started = js_sys::Date::now();
    loop {
        let seen = fingerprints();
        if seen.iter().any(|fp| fp == fingerprint) {
            return;
        }
        assert!(
            js_sys::Date::now() - started < TIMEOUT.as_millis() as f64,
            "daemon {fingerprint} missing after {TIMEOUT:?}; signed in to {seen:?}"
        );
        gloo_timers::future::sleep(Duration::from_millis(50)).await;
    }
}

#[wasm_bindgen_test]
async fn the_daemon_can_sign_in_after_the_hub() {
    let mut snapshots = [
        vec!["hub".to_owned()],
        vec!["hub".to_owned(), "daemon".to_owned()],
    ]
    .into_iter();
    wait_for_daemon("daemon", || snapshots.next().unwrap()).await;
    assert_eq!(snapshots.len(), 0);
}

#[wasm_bindgen_test]
async fn a_link_whose_hub_gives_no_pass_signs_in_through_herder_on_this_computer() {
    let (Some(daemon), Some(hub)) = (daemon(), option_env!("HERDER_BROWSER_HUB_ADDRESS")) else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let profile = format!("herder-web-bridge-nopass-{}", js_sys::Date::now());
    let (root, handle, client) = mount_holding_loopback(&profile, passkeys(daemon.passkey));
    let credential = daemon.passkey.split('.').next().unwrap();
    // As the apps share a hub that gives no sign-in pass: the hub without its id, and the
    // daemon behind it by the hub's full id, which the browser knows no way to.
    let link = format!(
        "herder://fleet?person=alice&passkey={credential}&host={}&fp={}&name=browser-hub\
         &host=10.0.0.3%3A7447&host=hub%3A%2F%2Fbrowser-hub&fp={}&name=browser-test",
        String::from(js_sys::encode_uri_component(hub)),
        daemon.hub_fingerprint,
        daemon.fingerprint
    );
    type_into(&paste_field(&root).await, &link);
    click(&root, "button[data-action=passkey]").await;
    find(
        &root,
        "nav.sidebar .machines button[data-host=\"browser-hub\"] .reach.online",
    )
    .await;
    let machines = client.machines();
    let hub = machines
        .iter()
        .find(|machine| machine.fingerprint == daemon.hub_fingerprint)
        .expect("the hub, signed in to through the bridge");
    let bridge = herder_web::bridge::url(daemon.hub_fingerprint).unwrap();
    assert_eq!(hub.address.as_deref(), Some(bridge.as_str()));
    // The hub is visible before client-core finishes signing in to the hosts behind it.
    wait_for_daemon(daemon.fingerprint, || {
        client
            .machines()
            .into_iter()
            .map(|machine| machine.fingerprint)
            .collect()
    })
    .await;
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn a_code_asked_through_herder_on_this_computer_offers_its_app_to_approve_it() {
    let (Some(daemon), Some(hub)) = (daemon(), option_env!("HERDER_BROWSER_HUB_ADDRESS")) else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let profile = format!("herder-web-bridge-code-{}", js_sys::Date::now());
    let (root, handle, _client) = mount_holding_loopback(&profile, passkeys(daemon.passkey));
    let credential = daemon.passkey.split('.').next().unwrap();
    let link = format!(
        "herder://fleet?person=alice&passkey={credential}&host={}&fp={}&name=browser-hub",
        String::from(js_sys::encode_uri_component(hub)),
        daemon.hub_fingerprint
    );
    type_into(&paste_field(&root).await, &link);
    click(&root, "button[data-action=code]").await;
    let code = find(&root, ".login-code .code")
        .await
        .text_content()
        .unwrap();
    let app = find(&root, ".login-code a[data-action=approve-in-app]").await;
    let uri: herder_client_core::LoginUri = app.get_attribute("href").unwrap().parse().unwrap();
    // The hub by its own address and fingerprint, never the bridge's, with the code shown.
    assert_eq!(uri.hosts, [hub.to_owned()]);
    assert_eq!(uri.fingerprint, daemon.hub_fingerprint);
    assert_eq!(uri.code, code);
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn a_hub_herder_on_this_computer_cant_reach_either_is_said_to_be_out_of_reach() {
    let Some(daemon) = daemon() else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let profile = format!("herder-web-bridge-out-{}", js_sys::Date::now());
    let (root, handle) = mount(&profile, passkeys(daemon.passkey));
    let credential = daemon.passkey.split('.').next().unwrap();
    // A hub the daemon on this computer doesn't link to: its bridge carries nothing there.
    let link = format!(
        "herder://fleet?person=alice&passkey={credential}&host=10.0.0.2%3A7447&fp={}&name=vault",
        "ab".repeat(32)
    );
    type_into(&paste_field(&root).await, &link);
    click(&root, "button[data-action=passkey]").await;
    find_text(
        &root,
        "[data-help=out-of-reach]",
        "vault has no address a browser can reach. Give it a wss:// address (remote access), \
         or sign in from the herder app.",
    )
    .await;
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn a_hub_that_refuses_browsers_or_is_off_says_both_and_what_to_do() {
    let (Some(daemon), Some(refusing)) = (daemon(), option_env!("HERDER_BROWSER_REFUSING")) else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let profile = format!("herder-web-refused-{}", js_sys::Date::now());
    let (root, handle) = mount(&profile, passkeys(daemon.passkey));
    // A listener that answers the upgrade with 403, as a hub before v0.32.0 does: the browser
    // hears only that the WebSocket failed, so it names both causes, calmly.
    paste(&root, refusing, daemon.fingerprint).await;
    let said = find_text(&root, "[data-help=unreached]", "v0.32.0").await;
    assert_eq!(said.class_name(), "secondary-text");
    let said = said.text_content().unwrap();
    assert!(said.contains("Can't reach your hub or machine"), "{said}");
    assert!(!said.contains("WebSocket"), "{said}");
    // Nothing listening at all says the same.
    paste(&root, "ws://127.0.0.1:9", daemon.fingerprint).await;
    find_text(
        &root,
        "[data-help=unreached]",
        "Check that it's on and online",
    )
    .await;
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn adding_a_device_asks_what_and_shows_one_step_for_each() {
    let Some(daemon) = daemon() else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let profile = format!("herder-web-add-device-{}", js_sys::Date::now());
    let (root, handle, client) = mount_client(&profile, passkeys(daemon.passkey));
    sign_in(&root, &daemon).await;
    find(&root, "nav.sidebar .machines .reach.online").await;
    // A link leaves out loopback addresses, which no other device reaches: give the machine a
    // public one too, as a tunnel would.
    let machine = client.machines().remove(0);
    let mut addresses = machine.addresses.clone();
    addresses.push("wss://devbox.example.com".to_owned());
    client.set_addresses(machine.host_id, addresses).unwrap();
    click(&root, "button[data-action=you]").await;
    click(&root, "button[data-action=add-device]").await;
    let sheet = find(&root, "[data-sheet=add-device]").await;

    // What are you adding? Three choices, no link.
    find_text(&sheet, "h2", "Add to herder").await;
    find_text(&sheet, "[data-device=phone]", "Your iPhone or iPad").await;
    find_text(&sheet, "[data-device=computer]", "A computer to run agents").await;
    assert!(
        sheet
            .query_selector("textarea[data-link=fleet]")
            .unwrap()
            .is_none()
    );

    // A browser: the code it shows, looked up on the hub; a code nobody waits with says so.
    click(&sheet, "button[data-device=browser]").await;
    find_text(
        &sheet,
        "[data-help=instruction]",
        &format!("open {} and click Sign in", herder_web::WEB_APP),
    )
    .await;
    find_text(&sheet, "[data-help=reach]", "install herder first").await;
    type_into(&find(&sheet, "input#add-browser-code").await, "ZZZ-ZZZ");
    click(&sheet, "button[data-action=look-up-code]").await;
    find_text(
        &sheet,
        "[data-help=no-such-code]",
        "No browser is waiting with this code",
    )
    .await;
    // No herder on that computer: why, and what to do.
    click(&sheet, "button[data-action=no-herder-there]").await;
    find_text(&sheet, "[data-help=no-herder-there]", "home network only").await;
    click(&sheet, "button[data-action=back]").await;
    find(&sheet, "input#add-browser-code").await;
    click(&sheet, "button[data-action=back]").await;

    // A phone scans the link's code.
    click(&sheet, "button[data-device=phone]").await;
    find_text(&sheet, "[data-help=instruction]", "Scan").await;
    find(&sheet, ".share .qr").await;
    find(&sheet, ".share button[data-action=copy-fleet]").await;
    click(&sheet, "button[data-action=back]").await;

    // A computer runs the install command, and its link is pasted here.
    click(&sheet, "button[data-device=computer]").await;
    find_text(&sheet, "[data-help=install-command]", "herder.sh/install").await;
    type_into(&find(&sheet, "textarea[data-link=own]").await, "not a link");
    click(&sheet, "button[data-action=read-own-link]").await;
    find_text(&sheet, "p.error", "herder://own").await;
    drop(handle);
    root.remove();
}

/// Signs in on the welcome page with a code through herder on this computer, as a person with
/// no link: Sign in shows the code, its QR code and the herder app's approval; then, once
/// `approve` approved it, says so until herder opens.
#[wasm_bindgen_test]
async fn a_browser_signs_in_with_a_code_through_herder_on_this_computer_with_no_link() {
    let Some(daemon) = daemon() else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let profile = format!("herder-web-code-here-{}", js_sys::Date::now());
    let (root, handle, client) = mount_holding_loopback(&profile, passkeys(daemon.passkey));
    find_text(&root, ".welcome-card h1", "Sign in to herder").await;
    assert!(
        root.query_selector("textarea#paste").unwrap().is_none(),
        "no link to paste"
    );
    click(&root, "button[data-action=sign-in]").await;
    // herder on this computer named its hub: the code is the hub's, through the bridge.
    find_text(&root, ".welcome-card h1", "Approve this browser").await;
    let code = find(&root, ".login-code .code")
        .await
        .text_content()
        .unwrap();
    find(&root, ".login-code .qr").await;
    let app = find(&root, "a[data-action=approve-in-app]").await;
    let uri: herder_client_core::LoginUri = app.get_attribute("href").unwrap().parse().unwrap();
    assert_eq!(uri.fingerprint, daemon.hub_fingerprint);
    assert_eq!(uri.code, code);
    find_text(&root, "[data-help=waiting]", "left").await;

    // Another device of the person approves it: Hub › Add › A web browser, the code, Approve.
    let owner_profile = format!("herder-web-code-owner-{}", js_sys::Date::now());
    let (owner, owner_handle) = mount(&owner_profile, passkeys(daemon.passkey));
    paste(&owner, daemon.hub_tunnel, daemon.hub_fingerprint).await;
    find(&owner, "nav.sidebar .machines .reach.online").await;
    click(&owner, "nav.sidebar button[data-action=hub]").await;
    click(&owner, "button[data-action=hub-add]").await;
    let sheet = find(&owner, "[data-sheet=add-device]").await;
    click(&sheet, "button[data-device=browser]").await;
    type_into(&find(&sheet, "input#add-browser-code").await, &code);
    click(&sheet, "button[data-action=look-up-code]").await;
    find_text(&sheet, ".approval h2", "Sign in a browser to").await;
    click(&sheet, "button[data-action=approve-request]").await;
    find_text(&sheet, ".approval.done h2", "The browser is signed in").await;
    drop(owner_handle);
    owner.remove();

    // Signed in, it says so until the person opens herder.
    find_text(&root, ".welcome-card h1", "Signed in").await;
    find_text(
        &root,
        "[data-help=signed-in]",
        "This browser is signed in to",
    )
    .await;
    let hub = client
        .machines()
        .into_iter()
        .find(|machine| machine.fingerprint == daemon.hub_fingerprint)
        .expect("the hub, signed in to");
    // Reached through the bridge, which the browser keeps as the hub's address.
    let bridge = herder_web::bridge::url(daemon.hub_fingerprint).unwrap();
    assert!(hub.addresses.contains(&bridge), "{:?}", hub.addresses);
    click(&root, "button[data-action=open-herder]").await;
    find(&root, "nav.sidebar").await;
    drop(handle);
    root.remove();
}

/// A sign-in link, `https://app.herder.sh/#join=<the herder://fleet link>`, opens straight
/// into signing in with it: nothing to paste, and the link leaves the address bar.
#[wasm_bindgen_test]
async fn a_sign_in_link_opens_into_signing_in_with_no_paste() {
    let Some(daemon) = daemon() else {
        wasm_bindgen_test::console_log!("no daemon given: run examples/browser_daemon first");
        return;
    };
    let credential = daemon.passkey.split('.').next().unwrap();
    let fleet = format!(
        "herder://fleet?person=alice&passkey={credential}&host={}&fp={}&name=browser-hub",
        String::from(js_sys::encode_uri_component(daemon.hub_tunnel)),
        daemon.hub_fingerprint
    );
    let link = herder_web::paste::sign_in_link(&fleet);
    let location = web_sys::window().unwrap().location();
    location.set_hash(link.split_once('#').unwrap().1).unwrap();
    let profile = format!("herder-web-join-{}", js_sys::Date::now());
    let (root, handle) = mount(&profile, passkeys(daemon.passkey));
    find_text(&root, ".welcome-card h1", "Sign in to browser-hub").await;
    find_text(&root, "[data-help=join]", "From your sign-in link").await;
    assert_eq!(
        location.hash().unwrap(),
        "",
        "the link is out of the address bar"
    );
    assert!(root.query_selector("textarea#paste").unwrap().is_none());
    click(&root, "button[data-action=join-passkey]").await;
    find(
        &root,
        "nav.sidebar .machines button[data-host=\"browser-hub\"]",
    )
    .await;
    drop(handle);
    root.remove();
}

/// The demo's machine `host` in `demo`.
fn demo_machine<'a>(demo: &'a mut serde_json::Value, host: &str) -> &'a mut serde_json::Value {
    let machines = demo["machines"].as_array_mut().unwrap();
    machines
        .iter_mut()
        .find(|machine| machine["machine"]["host_id"] == host)
        .unwrap()
}

#[wasm_bindgen_test]
async fn an_owner_sees_a_newer_herder_and_updates_while_a_member_sees_only_the_version() {
    let demo = include_str!("../../../apple/HerderKit/Sources/HerderKit/Resources/demo.json");
    let mut demo: serde_json::Value = serde_json::from_str(demo).unwrap();
    // Every machine runs an older herder than this app's release; devbox, which runs turns,
    // takes the update, and studio refuses it.
    for host in ["devbox", "studio", "laptop"] {
        demo_machine(&mut demo, host)["machine"]["herder_version"] = "0.1.0".into();
    }
    demo_machine(&mut demo, "devbox")["answers"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "command": { "type": "update_daemon", "when": "idle" },
            "result": { "type": "applied" },
        }));
    // Each machine gives a challenge, which an update is confirmed with first.
    let challenge = serde_json::to_value(CommandResult::PasskeyChallenge {
        challenge: PasskeyChallenge {
            rp_id: PASSKEY_RP_ID.to_owned(),
            challenge: "Y2hhbGxlbmdl".to_owned(),
            expires_at: herder_protocol::Timestamp::now(),
            allow_credentials: Vec::new(),
        },
        registration: None,
    })
    .unwrap();
    for host in ["devbox", "studio"] {
        demo_machine(&mut demo, host)["answers"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "command": { "type": "passkey_challenge" },
                "result": challenge,
            }));
    }
    let prompts = Arc::new(AtomicU32::new(0));
    let (root, handle) = mount_demo_signing(
        Client::open_demo(serde_json::from_value(demo).unwrap()),
        None,
        prompts.clone(),
    );
    let out = format!("herder {} is out", herder_web::hub::RELEASE);

    // The owner sees the version, that a newer one is out, and Update, which asks first while
    // turns run; then the update is underway.
    click(&root, "nav.sidebar .machines button[data-host=devbox]").await;
    find_text(&root, ".herder-update .kv-value", "0.1.0").await;
    find_text(&root, ".herder-update [data-update-available]", &out).await;
    click(&root, ".herder-update button[data-action=update]:enabled").await;
    find_text(
        &root,
        ".herder-update .confirm",
        "Now ends the 6 running turns",
    )
    .await;
    click(&root, ".herder-update .confirm button.primary").await;
    find_text(
        &root,
        ".herder-update [data-update-stage]",
        "Starting the update",
    )
    .await;
    find_text(
        &root,
        ".herder-update button[data-action=update]:disabled",
        "Updating…",
    )
    .await;
    assert!(
        root.query_selector(".herder-update [data-update-available]")
            .unwrap()
            .is_none()
    );
    assert_eq!(
        prompts.load(Ordering::SeqCst),
        1,
        "an update asks for a passkey"
    );

    // A machine that refuses it says why, and Update is offered again.
    click(&root, "nav.sidebar .machines button[data-host=studio]").await;
    find(&root, ".machine-page[data-host=studio]").await;
    click(&root, ".herder-update button[data-action=update]:enabled").await;
    find_text(
        &root,
        ".herder-update [data-update-stage][role=alert]",
        "Update failed",
    )
    .await;
    find(&root, ".herder-update button[data-action=update]:enabled").await;
    assert_eq!(
        prompts.load(Ordering::SeqCst),
        1,
        "within 15 minutes of a passkey, another update doesn't ask"
    );

    // Back on devbox, its update is still underway.
    click(&root, "nav.sidebar .machines button[data-host=devbox]").await;
    find(&root, ".machine-page[data-host=devbox]").await;
    find_text(
        &root,
        ".herder-update [data-update-stage]",
        "Starting the update",
    )
    .await;

    // A member sees the version alone: no newer one, no Update.
    click(&root, "nav.sidebar .machines button[data-host=laptop]").await;
    find(&root, ".machine-page[data-host=laptop]").await;
    find_text(&root, ".herder-update .kv-value", "0.1.0").await;
    for none in [
        ".herder-update button[data-action=update]",
        ".herder-update [data-update-available]",
        ".herder-update [data-update-stage]",
    ] {
        assert!(root.query_selector(none).unwrap().is_none(), "{none}");
    }
    drop(handle);
    root.remove();
}

/// The demo with the Tasks board's fixture on its hub (`tasks_board.json`), its done tasks
/// finished now, and `more` answers beside it; in a browser that keeps no board choices.
fn tasks_app(
    more: Vec<(serde_json::Value, serde_json::Value)>,
) -> (Element, leptos::mount::UnmountHandle<impl Mountable>) {
    mount_demo(Client::open_demo(
        serde_json::from_value(tasks_demo(more)).unwrap(),
    ))
}

/// The demo [`tasks_app`] mounts.
fn tasks_demo(more: Vec<(serde_json::Value, serde_json::Value)>) -> serde_json::Value {
    let (mut demo, _) = agent_demo(None);
    let now = js_sys::Date::new_0().to_iso_string().as_string().unwrap();
    let fixture = include_str!("tasks_board.json").replace("NOW", &now);
    let answers: Vec<serde_json::Value> = serde_json::from_str(&fixture).unwrap();
    for answer in answers {
        hub_answers(
            &mut demo,
            answer["command"].clone(),
            answer["result"].clone(),
        );
    }
    for (command, result) in more {
        hub_answers(&mut demo, command, result);
    }
    let storage = web_sys::window().unwrap().local_storage().unwrap().unwrap();
    for kept in [
        "herder.tasksProject",
        "herder.tasksLanes.all",
        "herder.tasksLanes.github.com/acme/web",
        "herder.tasksUnlinkedBasecamp",
    ] {
        storage.remove_item(kept).unwrap();
    }
    demo
}

/// The `data-card` of every card under `selector`, in order.
fn cards_in(root: &Element, selector: &str) -> Vec<String> {
    let all = root
        .query_selector_all(&format!("{selector} [data-card]"))
        .unwrap();
    (0..all.length())
        .filter_map(|at| all.item(at))
        .map(|node| {
            node.unchecked_into::<Element>()
                .get_attribute("data-card")
                .unwrap()
        })
        .collect()
}

/// The text of the first match of `selector`.
fn text_of(root: &Element, selector: &str) -> String {
    root.query_selector(selector)
        .unwrap()
        .and_then(|el| el.text_content())
        .unwrap_or_else(|| panic!("no {selector}"))
}

#[wasm_bindgen_test]
async fn the_tasks_board_has_its_columns_lanes_and_area_filter() {
    let (root, handle) = tasks_app(Vec::new());
    click(&root, "button[data-action=tasks]").await;
    find_text(&root, ".pane-header h1", "Tasks").await;
    find(&root, ".column[data-col=done] [data-card]").await;
    // What needs the person is the sidebar's red count too.
    assert_eq!(
        text_of(&root, "[data-action=\"tasks\"] .badge.needs-you"),
        "3"
    );

    // Needs you, then the four stages, the latest change first, then by title; a tracker
    // item a task completes is that task's.
    assert_eq!(
        cards_in(&root, ".column[data-col=needs]"),
        ["entry:t02", "entry:t03", "entry:t01"]
    );
    let todo = cards_in(&root, ".column[data-col=todo]");
    assert_eq!(todo.len(), 6, "{todo:?}");
    assert!(todo.contains(&"jira:WEB-88".to_owned()));
    assert!(!todo.contains(&"basecamp:9004".to_owned()));
    assert_eq!(cards_in(&root, ".column[data-col=working]").len(), 3);
    assert_eq!(
        cards_in(&root, ".column[data-col=checking]"),
        ["entry:t10", "entry:t09"]
    );
    // Done shows today's four; the one done before today waits behind its link.
    assert_eq!(cards_in(&root, ".column[data-col=done]").len(), 4);
    assert_eq!(
        text_of(&root, "button[data-action=all-done]"),
        "Show 1 more · All done"
    );
    click(&root, "button[data-action=all-done]").await;
    find(&root, ".column[data-col=done] .task-card:nth-of-type(5)").await;
    find_text(&root, "button[data-action=all-done]", "Only today").await;
    click(&root, "button[data-action=all-done]").await;
    gone(&root, ".column[data-col=done] .task-card:nth-of-type(5)").await;
    // The toolbar counts what each column shows: a task that needs you is not working too.
    find_text(&root, ".tasks-counts", "3 working").await;

    // Each Needs-you card says why, with its one button; only failed checks are red.
    for (card, ask, button) in [
        (
            "entry:t01",
            "Checks passed 6 of 6 · ready to merge",
            "Merge",
        ),
        (
            "entry:t02",
            "Checks failed twice · Padding is 12 pt",
            "Review",
        ),
        (
            "entry:t03",
            "Asks: Direct offer first, or the timing quiz?",
            "Answer",
        ),
    ] {
        let at = format!("[data-card='{card}']");
        assert_eq!(text_of(&root, &format!("{at} .card-ask")), ask);
        assert_eq!(text_of(&root, &format!("{at} [data-action=ask]")), button);
    }
    assert_eq!(
        root.query_selector_all(".card-ask.failed")
            .unwrap()
            .length(),
        1
    );
    // A tracker item not started waits with Start; a task names its project and area, or
    // its session's project.
    assert_eq!(
        text_of(&root, "[data-card='basecamp:9001'] .card-intake"),
        "BNew from Basecamp"
    );
    assert!(
        root.query_selector("[data-card='basecamp:9001'] [data-action=start]")
            .unwrap()
            .is_some()
    );
    assert_eq!(
        text_of(&root, "[data-card='entry:t06'] .card-place"),
        "api · Bugs"
    );
    assert_eq!(
        text_of(&root, "[data-card='entry:t10'] .card-place"),
        "infra"
    );

    // All projects: a lane per project, which drops the project from its cards.
    click(&root, "button[data-action=lanes]").await;
    find(&root, ".board.lanes").await;
    let lanes: Vec<String> = {
        let all = root.query_selector_all("[data-lane]").unwrap();
        (0..all.length())
            .filter_map(|at| all.item(at))
            .map(|n| {
                n.unchecked_into::<Element>()
                    .get_attribute("data-lane")
                    .unwrap()
            })
            .collect()
    };
    assert_eq!(lanes, ["api", "infra", "web"]);
    assert_eq!(
        text_of(&root, "[data-lane=api] [data-card='entry:t06'] .card-place"),
        "Bugs"
    );

    // One project: its areas as chips, and a lane per area by default, in its order.
    select(&root, "select[data-action=project]", "github.com/acme/web").await;
    find(&root, ".area-bar").await;
    find(&root, "[data-lane=Support]").await;
    let lanes: Vec<String> = {
        let all = root.query_selector_all("[data-lane]").unwrap();
        (0..all.length())
            .filter_map(|at| all.item(at))
            .map(|n| {
                n.unchecked_into::<Element>()
                    .get_attribute("data-lane")
                    .unwrap()
            })
            .collect()
    };
    assert_eq!(lanes, ["Support", "Design", "Bugs", "Features", "Growth"]);
    assert!(
        root.query_selector("[data-lane=Bugs] .card-place")
            .unwrap()
            .is_none()
    );
    assert_eq!(text_of(&root, "[data-area=web-bugs] .chip-count"), "3");

    // An area filters the board to its own cards.
    click(&root, "button[data-area=web-bugs]").await;
    find(&root, "button[data-area=web-bugs][aria-pressed=true]").await;
    gone(&root, "[data-lane=Support]").await;
    let mut bugs = cards_in(&root, ".board");
    bugs.sort();
    assert_eq!(bugs, ["basecamp:9003", "entry:t07", "entry:t09"]);
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn start_on_a_new_tracker_item_starts_it() {
    let mut started =
        serde_json::from_str::<Vec<serde_json::Value>>(include_str!("tasks_board.json"))
            .unwrap()
            .into_iter()
            .find(|answer| answer["result"]["type"] == "tasks")
            .unwrap()["result"]["tasks"][0]
            .clone();
    started["state"] = "queued".into();
    let (root, handle) = tasks_app(vec![(
        serde_json::json!({ "type": "start_task", "tracker": "basecamp", "task_id": "9001" }),
        serde_json::json!({ "type": "task", "task": started }),
    )]);
    click(&root, "button[data-action=tasks]").await;
    click(
        &root,
        "[data-card='basecamp:9001'] button[data-action=start]",
    )
    .await;
    // Its run is queued: it works now, and has no Start.
    let card = find(
        &root,
        ".column[data-col=working] [data-card='basecamp:9001']",
    )
    .await;
    assert!(card.text_content().unwrap().contains("Queued to start"));
    assert!(
        card.query_selector("[data-action=start]")
            .unwrap()
            .is_none()
    );
    assert!(root.query_selector(".tasks-line.error").unwrap().is_none());
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn to_dos_from_unlinked_basecamp_projects_show_only_when_asked() {
    let (root, handle) = tasks_app(Vec::new());
    click(&root, "button[data-action=tasks]").await;
    find(&root, ".column[data-col=done] [data-card]").await;
    // Off at first: Office feeds no herder project, so its to-dos are not on the board, nor
    // in its counts.
    assert_eq!(
        text_of(&root, "[data-action=\"tasks\"] .badge.needs-you"),
        "3"
    );
    assert_eq!(cards_in(&root, ".column[data-col=todo]").len(), 6);
    assert!(
        root.query_selector("[data-card='basecamp:9101']")
            .unwrap()
            .is_none()
    );
    click(&root, "button[data-action=board-view]").await;
    let toggle = "button[data-action=unlinked-basecamp]";
    find_text(&root, toggle, "Show to-dos from unlinked Basecamp projects").await;
    assert_eq!(
        find(&root, toggle)
            .await
            .get_attribute("aria-checked")
            .as_deref(),
        Some("false")
    );
    click(&root, toggle).await;
    find(&root, ".column[data-col=todo] [data-card='basecamp:9101']").await;
    find(&root, ".column[data-col=needs] [data-card='basecamp:9102']").await;
    assert_eq!(cards_in(&root, ".column[data-col=todo]").len(), 7);
    find_text(&root, "[data-action=\"tasks\"] .badge.needs-you", "4").await;
    let storage = web_sys::window().unwrap().local_storage().unwrap().unwrap();
    assert_eq!(
        storage
            .get_item("herder.tasksUnlinkedBasecamp")
            .unwrap()
            .as_deref(),
        Some("on")
    );
    // Off again hides them, closes the page of one, and forgets the choice.
    click(&root, "[data-card='basecamp:9101']").await;
    find(&root, ".tasks.panel-open").await;
    click(&root, "button[data-action=board-view]").await;
    click(&root, toggle).await;
    gone(&root, "[data-card='basecamp:9101']").await;
    gone(&root, ".tasks.panel-open").await;
    find_text(&root, "[data-action=\"tasks\"] .badge.needs-you", "3").await;
    assert_eq!(
        storage.get_item("herder.tasksUnlinkedBasecamp").unwrap(),
        None
    );
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn send_back_returns_a_checking_task_to_working() {
    let fixture: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("tasks_board.json")).unwrap();
    let entries = fixture
        .iter()
        .find(|answer| answer["result"]["type"] == "ledger")
        .unwrap()["result"]["entries"]
        .as_array()
        .unwrap()
        .clone();
    let mut sent_back = entries
        .into_iter()
        .find(|entry| entry["entry_id"] == "t09")
        .unwrap();
    sent_back.as_object_mut().unwrap().remove("checking");
    let why = "Spaces still go missing in Safari";
    let (root, handle) = tasks_app(vec![(
        serde_json::json!({ "type": "reply_to_task", "entry_id": "t09", "text": why, "send_back": true }),
        serde_json::json!({ "type": "ledger_entry", "entry": sent_back }),
    )]);
    click(&root, "button[data-action=tasks]").await;
    click(&root, "[data-card='entry:t09']").await;
    // Its page: the stage it is at, its spec with what the checker saw, and what it links.
    find(&root, ".task-panel[data-panel='entry:t09']").await;
    assert_eq!(text_of(&root, ".task-panel .step.now"), "Checking");
    find_text(&root, ".task-panel .section-count", "3 of 4 passed").await;
    find_text(
        &root,
        ".task-panel .criterion",
        "Test streaming_keeps_spaces passed",
    )
    .await;
    find_text(
        &root,
        ".task-panel .linked-row",
        "Completes when checks pass",
    )
    .await;
    find_text(&root, ".task-panel .linked-row", "Checker session").await;

    click(&root, ".task-panel button[data-action=send-back]").await;
    type_into(&find(&root, "[data-reply=send-back] textarea").await, why);
    click(&root, "button[data-action=send-back-confirm]").await;
    find(&root, ".column[data-col=working] [data-card='entry:t09']").await;
    // Its page follows it, without Send back; Escape closes it.
    gone(&root, ".task-panel button[data-action=send-back]").await;
    let panel = find(&root, ".task-panel[data-panel='entry:t09']").await;
    press_in(&panel, "Escape");
    gone(&root, ".task-panel").await;
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn the_area_picker_moves_a_task_and_keeps_the_rest_of_it() {
    let fixture: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("tasks_board.json")).unwrap();
    let entries = fixture
        .iter()
        .find(|answer| answer["result"]["type"] == "ledger")
        .unwrap()["result"]["entries"]
        .as_array()
        .unwrap()
        .clone();
    let mut moved = entries
        .into_iter()
        .find(|entry| entry["entry_id"] == "t07")
        .unwrap();
    moved["area"] = "web-features".into();
    // The put is the task as the hub listed it, but for its area.
    let mut spec = moved.clone();
    for kept_by_the_hub in ["entry_id", "created_at", "updated_at"] {
        spec.as_object_mut().unwrap().remove(kept_by_the_hub);
    }
    let (root, handle) = tasks_app(vec![(
        serde_json::json!({ "type": "put_ledger_entry", "entry_id": "t07", "entry": spec }),
        serde_json::json!({ "type": "ledger_entry", "entry": moved }),
    )]);
    click(&root, "button[data-action=tasks]").await;
    select(&root, "select[data-action=project]", "github.com/acme/web").await;
    find(&root, "[data-lane=Bugs] [data-card='entry:t07']").await;
    click(&root, "[data-card='entry:t07']").await;
    find(&root, ".task-panel[data-panel='entry:t07']").await;
    find_text(&root, ".task-panel .timeline-row", "Task made").await;
    select(&root, "select[data-action=task-area]", "web-features").await;
    find(&root, "[data-lane=Features] [data-card='entry:t07']").await;
    gone(&root, "[data-lane=Bugs] [data-card='entry:t07']").await;
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn an_owner_adds_an_area_to_a_project() {
    let fixture: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("tasks_board.json")).unwrap();
    let mut areas = fixture
        .iter()
        .find(|answer| answer["command"]["project_id"] == "github.com/acme/web")
        .unwrap()["result"]
        .clone();
    areas["areas"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({ "area_id": "web-docs", "name": "Docs" }));
    let (root, handle) = tasks_app(vec![(
        serde_json::json!({
            "type": "change_project_area", "project_id": "github.com/acme/web",
            "change": { "change": "add", "name": "Docs" },
        }),
        areas,
    )]);
    click(&root, "button[data-action=tasks]").await;
    find(&root, ".column[data-col=done] [data-card]").await;
    select(&root, "select[data-action=project]", "github.com/acme/web").await;
    click(&root, "button[data-action=manage-areas]").await;
    find_text(
        &root,
        "[data-sheet=areas]",
        "Areas are the parts of a project, like Support or Bugs.",
    )
    .await;
    click(&root, "button[data-action=add-area-row]").await;
    type_into(&find(&root, ".area-add input").await, "Docs");
    click(&root, "button[data-action=add-area-confirm]").await;
    find(&root, "[data-sheet=areas] [data-area=web-docs]").await;
    // Its page: the places whose items go into it.
    click(
        &root,
        "[data-area=web-design] button[data-action=open-area]",
    )
    .await;
    find_text(
        &root,
        "[data-sheet=areas]",
        "New items from these go into Design:",
    )
    .await;
    find_text(&root, "[data-sheet=areas] .area-row", "Jira label").await;
    find(&root, "button[data-action=archive-area]").await;
    click(&root, "button[data-action=areas-done]").await;
    gone(&root, "[data-sheet=areas]").await;
    find(&root, "[data-area=web-docs]").await;
    drop(handle);
    root.remove();
}

/// The hub's pending asks in the demo (`docs/specs/asks.md`): an approval of a session no task
/// names, a question with choices of task t07's session, a question to reply to, and a question
/// of an idle session on a machine no hub covers.
fn pending_asks() -> serde_json::Value {
    serde_json::json!([
        {
            "host_id": "devbox", "session_id": "01MAEHNC0WZ67DEC5SQ2KBPJT7",
            "project_id": "github.com/acme/infra", "title": "Roll back the staging deploy",
            "request": {
                "type": "approval", "approval_id": "ap1",
                "summary": "Run `kubectl rollout undo deployment/api -n staging`",
            },
            "asked_at": "2026-12-28T09:00:00Z",
        },
        {
            "host_id": "devbox", "session_id": "01MAEHNBMT713AHNBNWGTY6P0T",
            "project_id": "github.com/acme/web", "title": "Map pins vanish after zooming out",
            "entry_id": "t07",
            "request": {
                "type": "question", "question_id": "qp1",
                "text": "Keep the clustered pins, or show every pin?\nClustering hides the small shops.",
                "choices": ["Keep clusters", "Show every pin"],
            },
            "asked_at": "2026-12-28T09:05:00Z",
        },
        {
            "host_id": "devbox", "session_id": "01MAEHNA1MQSK2W04FJ2BWBJ77",
            "project_id": "github.com/acme/api", "title": "Rate-limit the public API per key",
            "request": {
                "type": "question", "question_id": "qp2",
                "text": "How many requests a minute should a free key get?", "choices": [],
            },
            "asked_at": "2026-12-28T09:10:00Z",
        },
        {
            "host_id": "studio", "session_id": "01MAEHNAPRM4J5CAD6PR5PJ3ZE",
            "project_id": "github.com/acme/infra", "title": "Pin the Terraform providers",
            "request": {
                "type": "question", "question_id": "qp3",
                "text": "Pin to the **exact** versions, or allow patch releases?",
                "choices": ["Exact", "Patch releases"],
            },
            "asked_at": "2026-12-28T09:12:00Z",
        },
    ])
}

/// The Tasks board's demo with [`pending_asks`] on its hub, which takes Allow on the approval.
fn asks_app() -> (Element, leptos::mount::UnmountHandle<impl Mountable>) {
    let mut demo = tasks_demo(vec![(
        serde_json::json!({
            "type": "answer_ask", "host_id": "devbox", "session_id": "01MAEHNC0WZ67DEC5SQ2KBPJT7",
            "answer": { "type": "approval", "approval_id": "ap1", "decision": "allow" },
        }),
        serde_json::json!({ "type": "applied" }),
    )]);
    demo["machines"][3]["machine"]["pending_asks"] = pending_asks();
    mount_demo(Client::open_demo(serde_json::from_value(demo).unwrap()))
}

#[wasm_bindgen_test]
async fn pending_asks_are_answered_on_the_tasks_board() {
    let (root, handle) = asks_app();
    click(&root, "button[data-action=tasks]").await;
    find(&root, ".column[data-col=done] [data-card]").await;
    let approval = "ask:devbox/01MAEHNC0WZ67DEC5SQ2KBPJT7/approval:ap1";
    let reply = "ask:devbox/01MAEHNA1MQSK2W04FJ2BWBJ77/question:qp2";
    let pin = "ask:studio/01MAEHNAPRM4J5CAD6PR5PJ3ZE/question:qp3";
    // A card per ask above the ledger's own, oldest first: the task's own card for t07, which
    // left Working for it.
    assert_eq!(
        cards_in(&root, ".column[data-col=needs]"),
        [
            approval,
            "entry:t07",
            reply,
            pin,
            "entry:t02",
            "entry:t03",
            "entry:t01"
        ]
    );
    assert_eq!(
        text_of(&root, "[data-action=\"tasks\"] .badge.needs-you"),
        "7"
    );
    let at = |card: &str| format!("[data-card='{card}']");
    assert_eq!(
        text_of(&root, &format!("{} .card-ask", at(approval))),
        "Run kubectl rollout undo deployment/api -n staging"
    );
    // Its line says the ask's Markdown without the marks.
    assert_eq!(
        text_of(&root, &format!("{} .card-ask", at(pin))),
        "Pin to the exact versions, or allow patch releases?"
    );
    assert_eq!(
        text_of(&root, &format!("{} .card-title", at(approval))),
        "Roll back the staging deploy"
    );
    assert_eq!(
        text_of(&root, &format!("{} .card-place", at(approval))),
        "infra"
    );
    // The task's card says the ask's first line, with its choices, and not its own button.
    assert_eq!(
        text_of(&root, "[data-card='entry:t07'] .card-ask"),
        "Keep the clustered pins, or show every pin?"
    );
    assert_eq!(
        root.query_selector_all("[data-card='entry:t07'] button[data-action=ask-choice]")
            .unwrap()
            .length(),
        2
    );
    assert!(
        root.query_selector("[data-card='entry:t07'] [data-action=ask]")
            .unwrap()
            .is_none()
    );
    // A question without choices takes a reply.
    find(&root, &format!("{} .ask-reply input", at(reply))).await;

    // Enter on a card's button is the button's: it does not open the card.
    press_in(
        &find(
            &root,
            "[data-card='entry:t07'] button[data-action=ask-choice]",
        )
        .await,
        "Enter",
    );
    gloo_timers::future::sleep(Duration::from_millis(300)).await;
    assert!(root.query_selector(".task-panel").unwrap().is_none());

    // Allow goes to the hub; the buttons stay off until the ask leaves the list.
    click(
        &root,
        &format!("{} button[data-action=ask-allow]", at(approval)),
    )
    .await;
    find(
        &root,
        &format!("{} button[data-action=ask-allow]:disabled", at(approval)),
    )
    .await;
    find(
        &root,
        &format!("{} button[data-action=ask-deny]:disabled", at(approval)),
    )
    .await;
    // An answer the hub refuses says so briefly, and the card can be answered again.
    click(
        &root,
        "[data-card='entry:t07'] button[data-action=ask-choice]",
    )
    .await;
    find_text(
        &root,
        "[data-card='entry:t07'] .ask-error",
        "Couldn’t answer",
    )
    .await;
    find(
        &root,
        "[data-card='entry:t07'] button[data-action=ask-choice]:enabled",
    )
    .await;
    // The board stays: answering did not open the task.
    assert!(root.query_selector(".task-panel").unwrap().is_none());
    drop(handle);
    root.remove();
}

#[wasm_bindgen_test]
async fn a_project_and_the_hub_show_their_asks_at_the_top() {
    let (root, handle) = asks_app();
    // The project's sessions' asks head its list, and their sessions leave every group below,
    // idle ones included.
    click(&root, "button[data-project='github.com/acme/infra']").await;
    let row = find(&root, ".asks-section [data-ask-row]").await;
    assert!(
        row.text_content()
            .unwrap()
            .contains("Roll back the staging deploy")
    );
    assert!(
        row.query_selector("button[data-action=ask-allow]")
            .unwrap()
            .is_some()
    );
    assert_eq!(
        root.query_selector_all(".asks-section [data-ask-row]")
            .unwrap()
            .length(),
        2
    );
    // Once the list below shows, neither asking session is in it.
    find(&root, ".task-list [data-session]").await;
    for asking in ["01MAEHNC0WZ67DEC5SQ2KBPJT7", "01MAEHNAPRM4J5CAD6PR5PJ3ZE"] {
        assert!(
            root.query_selector(&format!(".task-list [data-session='{asking}']"))
                .unwrap()
                .is_none(),
            "{asking} shows again below its ask"
        );
    }
    // A row's line is plain text.
    assert!(
        root.query_selector_all(".asks-section [data-ask-row]")
            .unwrap()
            .get(1)
            .and_then(|row| row.text_content())
            .is_some_and(|text| text.contains("Pin to the exact versions") && !text.contains("**"))
    );
    // The agent's line, with no request of its own, names the oldest ask, with its answers.
    find_text(
        &root,
        ".agent-line-text.attention",
        "Roll back the staging deploy: Run kubectl rollout undo",
    )
    .await;
    find(&root, ".agent-line-answers button[data-action=ask-allow]").await;
    // The Hub's Needs you lists every ask, and its status counts them: never "set up" above them.
    click(&root, "button[data-action=hub]").await;
    find(&root, ".needs-you .asks [data-ask-row]").await;
    assert_eq!(
        root.query_selector_all(".needs-you .asks [data-ask-row]")
            .unwrap()
            .length(),
        4
    );
    let status = text_of(&root, ".hub-status");
    assert!(status.ends_with("need you"), "{status}");
    drop(handle);
    root.remove();
}

/// The keyframes of the animations running on `el`, as JSON.
fn animations_on(el: &Element) -> Vec<String> {
    let get = js_sys::Reflect::get(el, &"getAnimations".into())
        .unwrap()
        .unchecked_into::<js_sys::Function>();
    let running = js_sys::Array::from(&get.call0(el).unwrap());
    running
        .iter()
        .map(|animation| {
            let effect = js_sys::Reflect::get(&animation, &"effect".into()).unwrap();
            let frames = js_sys::Reflect::get(&effect, &"getKeyframes".into())
                .unwrap()
                .unchecked_into::<js_sys::Function>()
                .call0(&effect)
                .unwrap();
            js_sys::JSON::stringify(&frames).unwrap().into()
        })
        .collect()
}

/// Sends t09 back from Checking to Working on the board, and gives the animations then on its
/// card in Working and on a card in Needs you, which stays where it was.
async fn send_t09_back() -> (Vec<String>, Vec<String>) {
    let fixture: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("tasks_board.json")).unwrap();
    let mut sent_back = fixture
        .iter()
        .find(|answer| answer["result"]["type"] == "ledger")
        .unwrap()["result"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["entry_id"] == "t09")
        .unwrap()
        .clone();
    sent_back.as_object_mut().unwrap().remove("checking");
    let why = "Spaces still go missing in Safari";
    let (root, handle) = tasks_app(vec![(
        serde_json::json!({ "type": "reply_to_task", "entry_id": "t09", "text": why, "send_back": true }),
        serde_json::json!({ "type": "ledger_entry", "entry": sent_back }),
    )]);
    click(&root, "button[data-action=tasks]").await;
    find(&root, ".column[data-col=checking] [data-card='entry:t09']").await;
    click(&root, "[data-card='entry:t09']").await;
    click(&root, ".task-panel button[data-action=send-back]").await;
    type_into(&find(&root, "[data-reply=send-back] textarea").await, why);
    click(&root, "button[data-action=send-back-confirm]").await;
    let moved = find(&root, ".column[data-col=working] [data-card='entry:t09']").await;
    let still = find(&root, ".column[data-col=needs] [data-card]").await;
    let seen = (animations_on(&moved), animations_on(&still));
    drop(handle);
    root.remove();
    seen
}

#[wasm_bindgen_test]
async fn a_card_glides_to_its_new_column_and_the_rest_stay_still() {
    let (moved, still) = send_t09_back().await;
    assert_eq!(moved.len(), 1, "{moved:?}");
    assert!(moved[0].contains("translate("), "{moved:?}");
    assert!(still.is_empty(), "{still:?}");
}

#[wasm_bindgen_test]
async fn reduced_motion_moves_a_card_without_animating_it() {
    let window = web_sys::window().unwrap();
    let real = js_sys::Reflect::get(&window, &"matchMedia".into()).unwrap();
    let reduced = js_sys::Function::new_with_args(
        "real",
        "return function (query) { \
           return query.includes('prefers-reduced-motion') \
             ? { matches: true, media: query } : real.call(window, query); }",
    )
    .call1(&wasm_bindgen::JsValue::NULL, &real)
    .unwrap();
    js_sys::Reflect::set(&window, &"matchMedia".into(), &reduced).unwrap();
    let (moved, _) = send_t09_back().await;
    js_sys::Reflect::set(&window, &"matchMedia".into(), &real).unwrap();
    assert!(moved.is_empty(), "{moved:?}");
}

#[wasm_bindgen_test]
async fn changing_how_the_board_shows_moves_no_card() {
    let (root, handle) = tasks_app(Vec::new());
    click(&root, "button[data-action=tasks]").await;
    find(&root, ".column[data-col=done] [data-card]").await;
    // Lanes put every card in a lane, without a card gliding there.
    click(&root, "button[data-action=lanes]").await;
    let laned = find(&root, "[data-lane] [data-card]").await;
    assert!(animations_on(&laned).is_empty());
    let cards = root.query_selector_all("[data-card]").unwrap();
    for at in 0..cards.length() {
        let card: Element = cards.item(at).unwrap().unchecked_into();
        assert!(
            animations_on(&card).is_empty(),
            "{:?}",
            card.get_attribute("data-card")
        );
    }
    drop(handle);
    root.remove();
}
