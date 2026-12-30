//! Reaching a hub that has no `wss://` address through herder on this computer: the daemon's
//! bridge on `ws://127.0.0.1:7450`, which carries the browser's stream to the hub it links to
//! (docs/specs/web-local-bridge.md).
//!
//! The browser asks the person before a page reaches a service on their computer (the
//! `loopback-network` permission, in Chrome and Firefox), so the web app tries the bridge only
//! from a click, and opens the client with loopback addresses held back until the permission
//! is granted. Safari blocks the bridge as mixed content, which the web app learns from the
//! `WebSocket` constructor throwing.

use herder_client_core::{FleetMachine, LoginUri};
use herder_protocol::{BRIDGE_PORT, BridgeHello, bridge_path};

use crate::sign_in_words::UNREACHABLE;

/// What the page says when the person closed the browser's question without answering it.
pub const UNANSWERED: &str = "Allow this page to reach apps on this device when your browser \
     asks, then try again.";

/// What the page says when the browser blocks it from reaching herder on this computer.
pub const DENIED: &str = "Your browser blocks this page from reaching herder on this \
     computer. Allow access to apps on this device in this site's settings, then try again.";

/// What Safari, which never lets the page reach herder on this computer, says.
pub const SAFARI: &str = "Open this page in Chrome or Firefox, or use the herder app.";

/// What another browser that refused to open the connection at all says.
pub const REFUSED: &str = "Your browser refused to connect to herder on this computer. Check \
     that no setting or extension blocks this page from reaching apps on this device, then try \
     again.";

/// What the page says when what answers on herder's port never closes the page's first
/// connection: not herder, or a herder that hangs.
pub const NO_ANSWER: &str = "herder on this computer didn't answer. Another program may be \
     using its port, 7450: restart herder there, then try again.";

/// How long the page waits for its first connection to herder on this computer to close:
/// long enough for the person to answer the browser's question when it asks, and short
/// otherwise, when herder closes it at once.
pub fn probe_timeout(asks: bool) -> std::time::Duration {
    std::time::Duration::from_secs(if asks { 120 } else { 10 })
}

/// What the page says when the browser refused to open the connection, by its `user_agent`:
/// Safari and other WebKit browsers block it as mixed content, others for reasons of their own.
pub fn refused(user_agent: &str) -> &'static str {
    let webkit = user_agent.contains("AppleWebKit")
        && !["Chrome", "Chromium", "Firefox"]
            .iter()
            .any(|other| user_agent.contains(other));
    if webkit { SAFARI } else { REFUSED }
}

/// What the sign-in form shows while the browser asks the person.
pub const ASKING: &str = "Allow this page to reach herder on this computer…";

/// The bridge's address for the machine with `fingerprint`: the hub this computer's daemon
/// links to, or the daemon itself. `None` for what is no fingerprint (64 hex digits), so a
/// pasted link can't shape the path.
pub fn url(fingerprint: &str) -> Option<String> {
    let fingerprint = crate::paste::fingerprint(fingerprint).ok()?;
    Some(format!(
        "ws://127.0.0.1:{BRIDGE_PORT}{}",
        bridge_path(&fingerprint)
    ))
}

/// The bridge's address with no machine, which it answers without dialling anything, saying
/// which machine and hub it reaches, then closes: what the page opens first, inside the click,
/// so the browser asks the person, or Safari throws.
pub fn probe_url() -> String {
    format!("ws://127.0.0.1:{BRIDGE_PORT}/bridge/")
}

/// Whether `address` is a bridge's.
pub fn is_bridge(address: &str) -> bool {
    address.starts_with(&format!("ws://127.0.0.1:{BRIDGE_PORT}/bridge/"))
}

/// `targets`, with the bridge's address first for each one a browser can't open and doesn't
/// reach through a hub: in practice the hub of a pasted link.
pub fn through(targets: Vec<FleetMachine>) -> Vec<FleetMachine> {
    targets
        .into_iter()
        .map(|mut machine| {
            let reached = machine
                .hosts
                .iter()
                .any(|host| crate::paste::browser_opens(host) || host.starts_with("hub://"));
            if let Some(url) = url(&machine.fingerprint).filter(|_| !reached) {
                machine.hosts.insert(0, url);
            }
            machine
        })
        .collect()
}

/// The `herder://login` link that opens the herder app on this computer at the approval of
/// `code`, the login of `target`; `None` unless `target` signs in through the bridge first. The
/// app checks with its own daemon that the login came through this computer's bridge before it
/// says so, so the link vouches for nothing itself. It names the machine by its own addresses,
/// never the bridge's.
pub fn app_link(target: &FleetMachine, code: &str) -> Option<String> {
    if !target.hosts.first().is_some_and(|host| is_bridge(host)) {
        return None;
    }
    let hosts: Vec<String> = target
        .hosts
        .iter()
        .filter(|host| !is_bridge(host))
        .cloned()
        .collect();
    (!hosts.is_empty()).then(|| {
        LoginUri {
            hosts,
            fingerprint: target.fingerprint.to_ascii_lowercase(),
            code: code.to_owned(),
        }
        .to_string()
    })
}

/// Whether a sign-in through the bridge that failed with `err` reached nothing: herder on this
/// computer didn't carry it either, so the page says the link is out of reach, as P40.30 does.
pub fn reached_nothing(err: &str) -> bool {
    err == UNREACHABLE
}

/// What the page's probe of herder on this computer found: whether its bridge answered, and
/// what it said of the machine it runs on and that machine's hub (P46.1). A bridge from before
/// P46.1 says nothing; a page on this computer itself probes only to hear that.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Probed {
    pub found: Found,
    pub hello: Option<BridgeHello>,
    /// Whether herder on this computer answered the probe, also on a page on this computer.
    pub answered: bool,
}

/// The machine a page signs in to through herder on this computer, as its probe named it: the
/// hub that computer is linked to, or the computer itself when it is linked to none. Reached at
/// the bridge only; `None` for a fingerprint that is no fingerprint.
pub fn target(hello: &BridgeHello) -> Option<FleetMachine> {
    let (fingerprint, name, host_id) = match &hello.hub {
        Some(hub) => (&hub.fingerprint, hub.name.clone(), hub.host_id.clone()),
        None => (
            &hello.machine.fingerprint,
            Some(hello.machine.name.clone()),
            Some(hello.machine.host_id.clone()),
        ),
    };
    let mut machine = FleetMachine::at(vec![url(fingerprint)?], fingerprint.to_ascii_lowercase());
    machine.name = name;
    machine.host_id = host_id;
    Some(machine)
}

/// The `herder://login` link of `code`, a login to `target` ([`target`]) through the bridge:
/// what the page shows as a QR code for a phone, and what opens the herder app on this
/// computer at its approval. The page knows no address of the hub, only its host id, so the
/// link names it `hub://<host id>`: an app finds the machine by its fingerprint among its own.
/// `None` without a host id.
pub fn login_link(target: &FleetMachine, code: &str) -> Option<String> {
    let host_id = target.host_id.as_ref()?;
    Some(
        LoginUri {
            hosts: vec![format!("hub://{host_id}")],
            fingerprint: target.fingerprint.to_ascii_lowercase(),
            code: code.to_owned(),
        }
        .to_string(),
    )
}

/// What the page's probe of herder on this computer found: whether its bridge answered. A
/// bridge opens the probe and closes it; one that predates that refuses it, and to the page a
/// refusal is the same as nothing listening.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// herder on this computer answered.
    Herder,
    /// Nothing answered: no herder runs here, or one older than the probe that opens.
    Nothing,
    /// The page is on this computer itself, where nothing is probed.
    Unprobed,
}

/// The address a browser can't reach of the first of `targets` [`through`] would take through
/// the bridge: in practice the hub of a pasted link, on its home network only.
pub fn home_address(targets: &[FleetMachine]) -> Option<String> {
    through(targets.to_vec())
        .into_iter()
        .find(|machine| machine.hosts.first().is_some_and(|host| is_bridge(host)))
        .and_then(|machine| machine.hosts.into_iter().nth(1))
}

/// What the page says when a sign-in through the bridge reached nothing at `address`, the
/// hub's, as `found` says of herder on this computer; `None` to keep P40.30's words, for a page
/// that probed nothing. A browser opens no plain address but its own computer's, so with no
/// herder here, being on the home network doesn't help it: herder here does.
pub fn reached_nothing_words(found: Found, address: &str) -> Option<String> {
    match found {
        Found::Nothing => Some(format!(
            "This browser can't reach {address}: your hub is on your home network only. Start \
             or update herder on this computer, then try again."
        )),
        Found::Herder => Some(format!(
            "herder on this computer can't reach your hub at {address} {EITHER}"
        )),
        Found::Unprobed => None,
    }
}

/// `targets`, with the bridge's address first for each one a browser can't open, by its own
/// fingerprint: for machines reached only through a hub the link doesn't name, whose
/// fingerprint the page can't give the bridge. The bridge takes the page to the machine itself
/// when it is this computer's, and refuses any other, as a hub it doesn't link to.
pub fn to_itself(targets: Vec<FleetMachine>) -> Vec<FleetMachine> {
    targets
        .into_iter()
        .map(|mut machine| {
            let opened = machine
                .hosts
                .iter()
                .any(|host| crate::paste::browser_opens(host));
            if let Some(url) = url(&machine.fingerprint).filter(|_| !opened) {
                machine.hosts.insert(0, url);
            }
            machine
        })
        .collect()
}

/// What the page says when a sign-in to `machine`, which the browser reaches only through a
/// hub the link doesn't name ([`crate::paste::Pasted::behind_unknown_hub`]), reached nothing,
/// as `found` says of herder on this computer; `None` to keep the words for reaching nothing,
/// for a page that probed nothing.
pub fn behind_hub_words(found: Found, machine: &str) -> Option<String> {
    match found {
        Found::Nothing => Some(format!(
            "This browser reaches {machine} only through your hub, which is on your home \
             network only. Start or update herder on this computer, then try again."
        )),
        Found::Herder => Some(format!(
            "herder on this computer can't reach your hub {EITHER}"
        )),
        Found::Unprobed => None,
    }
}

/// How the page goes on when herder on this computer answered and still reached no hub.
const EITHER: &str = "either. Join your home network, or check that the hub is on and that \
     this computer is linked to it, then try again.";

/// How signing in reaches what was pasted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reach {
    /// The browser reaches it itself, as far as it can tell.
    Itself,
    /// Only through herder on this computer, if at all: with P40.30's words for when that
    /// reaches nothing either.
    OutOfReach(String),
    /// Only through a hub the link doesn't name, so through herder on this computer only if
    /// the machine is its own: with what names the machine.
    BehindHub(String),
}

/// What the page says of a sign-in that failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// What went wrong, as an error.
    Failed(String),
    /// Which of the hub and herder on this computer didn't answer, said calmly.
    Unreached(String),
    /// P40.30's words for a link out of a browser's reach.
    OutOfReach(String),
}

/// What the page says once signing in, which reached the machines as `reach` says, failed
/// with `err`: with `nothing`, which of the hub and herder on this computer didn't answer,
/// when it reached nothing; else, for a link out of reach, P40.30's words. A hub that answered
/// and refused keeps its own words.
pub fn failure(reach: Reach, nothing: Option<String>, err: String) -> Failure {
    match (reach, nothing) {
        (Reach::Itself, _) => Failure::Failed(err),
        (_, Some(nothing)) if reached_nothing(&err) => Failure::Unreached(nothing),
        (Reach::OutOfReach(why), None) if reached_nothing(&err) => Failure::OutOfReach(why),
        _ => Failure::Failed(err),
    }
}

/// Where the browser's `loopback-network` permission stands for this page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    /// The person allowed it.
    Granted,
    /// The browser will ask.
    Prompt,
    /// The person or a policy refused it.
    Denied,
    /// The browser doesn't know the permission (Chrome before 145, Firefox before 153,
    /// Safari): it doesn't gate a WebSocket to loopback.
    Unknown,
}

impl Permission {
    /// The permission as `navigator.permissions.query` names its state, or `None` when the
    /// query failed.
    pub fn read(state: Option<&str>) -> Self {
        match state {
            Some("granted") => Self::Granted,
            Some("prompt") => Self::Prompt,
            Some("denied") => Self::Denied,
            _ => Self::Unknown,
        }
    }

    /// Whether the client may dial loopback addresses as the page loads, with no click: the
    /// browser asks nothing for them. Not while it would ask, or refuses.
    pub fn allows_on_load(self) -> bool {
        matches!(self, Self::Granted | Self::Unknown)
    }

    /// Whether the browser may ask the person before the page's first connection settles:
    /// when it says it will, and when it doesn't know the name, as Chrome 142–144, which
    /// gated loopback under an older one.
    pub fn may_ask(self) -> bool {
        matches!(self, Self::Prompt | Self::Unknown)
    }
}

/// Whether a page at `hostname` is on this computer itself (`trunk serve`), where reaching
/// loopback asks nothing.
pub fn local_page(hostname: &str) -> bool {
    hostname == "localhost"
        || hostname
            .trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

#[cfg(target_arch = "wasm32")]
pub use browser::{allowed_on_load, prepare};

#[cfg(target_arch = "wasm32")]
mod browser {
    use std::cell::RefCell;
    use std::rc::Rc;

    use js_sys::{Function, Object, Promise, Reflect};
    use wasm_bindgen::prelude::*;
    use wasm_bindgen_futures::JsFuture;

    use futures_util::future::{Either, select};

    use herder_protocol::BridgeHello;

    use super::{
        DENIED, Found, NO_ANSWER, Permission, Probed, UNANSWERED, local_page, probe_timeout,
        probe_url, refused,
    };

    /// The page's `loopback-network` permission, read so that an unknown name counts as
    /// [`Permission::Unknown`] rather than failing. Never the legacy `local-network-access`
    /// name, which crashes older Chrome renderers.
    async fn permission() -> Permission {
        let state = async {
            let navigator = web_sys::window()?.navigator();
            let permissions = Reflect::get(&navigator, &"permissions".into()).ok()?;
            let query: Function = Reflect::get(&permissions, &"query".into())
                .ok()?
                .dyn_into()
                .ok()?;
            let descriptor = Object::new();
            Reflect::set(&descriptor, &"name".into(), &"loopback-network".into()).ok()?;
            let promise: Promise = query
                .call1(&permissions, &descriptor)
                .ok()?
                .dyn_into()
                .ok()?;
            let status = JsFuture::from(promise).await.ok()?;
            Reflect::get(&status, &"state".into()).ok()?.as_string()
        }
        .await;
        Permission::read(state.as_deref())
    }

    /// Whether the page itself is on this computer.
    fn on_this_computer() -> bool {
        web_sys::window()
            .and_then(|window| window.location().hostname().ok())
            .is_some_and(|hostname| local_page(&hostname))
    }

    /// Whether the client may dial loopback addresses as the page loads: never while the
    /// browser would ask the person (docs/specs/web-local-bridge.md).
    pub async fn allowed_on_load() -> bool {
        on_this_computer() || permission().await.allows_on_load()
    }

    /// Readies the page to reach herder on this computer, from a click: reads the permission,
    /// then opens the bridge with no machine so the browser asks the person (`asking` runs
    /// first), and waits until it closes, noting whether it opened first (herder answered) and
    /// what it said. Fails, saying what to do, when the browser refuses or is Safari. A page on
    /// this computer itself asks nothing, and only hears what the bridge says, if one answers.
    pub async fn prepare(asking: impl FnOnce()) -> Result<Probed, String> {
        if on_this_computer() {
            let (answered, hello) = match web_sys::WebSocket::new(&probe_url()) {
                Ok(probe) => probe_settles(&probe, false).await.unwrap_or((false, None)),
                Err(_) => (false, None),
            };
            return Ok(Probed {
                found: Found::Unprobed,
                hello,
                answered,
            });
        }
        let before = permission().await;
        if before == Permission::Denied {
            return Err(DENIED.to_owned());
        }
        // Safari throws a SecurityError here: loopback from an https page is mixed content.
        let probe = web_sys::WebSocket::new(&probe_url()).map_err(|_| {
            let agent = web_sys::window().and_then(|window| window.navigator().user_agent().ok());
            refused(&agent.unwrap_or_default()).to_owned()
        })?;
        if before == Permission::Prompt {
            asking();
        }
        let Some((opened, hello)) = probe_settles(&probe, before.may_ask()).await else {
            return Err(NO_ANSWER.to_owned());
        };
        // Allowed only once the browser asks nothing more: a question closed unanswered would
        // come back with the client's next dial, outside any click.
        match permission().await {
            Permission::Denied => Err(DENIED.to_owned()),
            Permission::Prompt => Err(UNANSWERED.to_owned()),
            Permission::Granted | Permission::Unknown => Ok(Probed {
                found: if opened {
                    Found::Herder
                } else {
                    Found::Nothing
                },
                hello,
                answered: opened,
            }),
        }
    }

    /// Waits until `probe` closes, as the bridge closes it once it said hello: whether it
    /// opened first, and what it said. `None` when it doesn't close in time, after closing it
    /// itself: whatever holds the port may never close it, and the person can try again.
    async fn probe_settles(
        probe: &web_sys::WebSocket,
        asks: bool,
    ) -> Option<(bool, Option<BridgeHello>)> {
        let (closed, wait) = futures_channel::oneshot::channel::<()>();
        let closed = Rc::new(RefCell::new(Some(closed)));
        let on_close = Closure::<dyn FnMut()>::new(move || {
            if let Some(closed) = closed.borrow_mut().take() {
                let _ = closed.send(());
            }
        });
        probe.set_onclose(Some(on_close.as_ref().unchecked_ref()));
        let opened = Rc::new(std::cell::Cell::new(false));
        let on_open = {
            let opened = Rc::clone(&opened);
            Closure::<dyn FnMut()>::new(move || opened.set(true))
        };
        probe.set_onopen(Some(on_open.as_ref().unchecked_ref()));
        let said = Rc::new(RefCell::new(None::<String>));
        let on_message = {
            let said = Rc::clone(&said);
            Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |event: web_sys::MessageEvent| {
                if let Some(text) = event.data().as_string() {
                    said.borrow_mut().get_or_insert(text);
                }
            })
        };
        probe.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        let timeout = gloo_timers::future::sleep(probe_timeout(asks));
        let closed = matches!(select(wait, std::pin::pin!(timeout)).await, Either::Left(_));
        probe.set_onclose(None);
        probe.set_onopen(None);
        probe.set_onmessage(None);
        drop((on_close, on_open, on_message));
        if !closed {
            let _ = probe.close();
            return None;
        }
        let hello = said
            .borrow()
            .as_deref()
            .and_then(|text| serde_json::from_str::<BridgeHello>(text).ok());
        Some((opened.get(), hello))
    }
}

#[cfg(test)]
mod tests {
    use herder_protocol::{BridgeHub, BridgeMachine, HostId};

    use super::*;

    const HUB: &str = "AB12000000000000000000000000000000000000000000000000000000000000";

    fn hello(hub: Option<BridgeHub>) -> BridgeHello {
        BridgeHello {
            machine: BridgeMachine {
                host_id: HostId::new("01J9MAC"),
                name: "studio-mac".into(),
                fingerprint: "cd".repeat(32),
            },
            hub,
        }
    }

    #[test]
    fn the_probe_names_what_the_page_signs_in_to_through_the_bridge() {
        // Linked: the hub, at the bridge, by the name and id it gave.
        let linked = hello(Some(BridgeHub {
            fingerprint: HUB.into(),
            name: Some("home-hub".into()),
            host_id: Some(HostId::new("01J9HUB")),
        }));
        let hub = target(&linked).unwrap();
        assert_eq!(hub.hosts, [url(HUB).unwrap()]);
        assert_eq!(hub.fingerprint, HUB.to_ascii_lowercase());
        assert_eq!(hub.name.as_deref(), Some("home-hub"));
        assert_eq!(hub.host_id, Some(HostId::new("01J9HUB")));
        // Linked to none: the machine itself.
        let alone = target(&hello(None)).unwrap();
        assert_eq!(alone.hosts, [url(&"cd".repeat(32)).unwrap()]);
        assert_eq!(alone.name.as_deref(), Some("studio-mac"));
        // A hub that never said its name is still signed in to, by its fingerprint.
        let unnamed = hello(Some(BridgeHub {
            fingerprint: HUB.into(),
            name: None,
            host_id: None,
        }));
        assert_eq!(target(&unnamed).unwrap().name, None);
        // What is no fingerprint goes nowhere.
        let bogus = hello(Some(BridgeHub {
            fingerprint: "../x".into(),
            name: None,
            host_id: None,
        }));
        assert_eq!(target(&bogus), None);
    }

    #[test]
    fn the_login_link_names_the_hub_by_its_id_never_the_bridge() {
        let linked = hello(Some(BridgeHub {
            fingerprint: HUB.into(),
            name: Some("home-hub".into()),
            host_id: Some(HostId::new("01J9HUB")),
        }));
        let hub = target(&linked).unwrap();
        let link = login_link(&hub, "K7Q-4PD").unwrap();
        let uri: LoginUri = link.parse().unwrap();
        assert_eq!(uri.hosts, ["hub://01J9HUB"]);
        assert_eq!(uri.fingerprint, HUB.to_ascii_lowercase());
        assert_eq!(uri.code, "K7Q-4PD");
        assert!(!link.contains("127.0.0.1"), "{link}");
        // With no id to name it by, there is no link: the code alone is typed.
        let mut unnamed = hub;
        unnamed.host_id = None;
        assert_eq!(login_link(&unnamed, "K7Q-4PD"), None);
    }

    #[test]
    fn a_hub_on_the_home_network_only_is_named_by_its_address() {
        let hub = FleetMachine::at(vec!["172.20.40.200:7447".into()], HUB.into());
        let behind = FleetMachine::at(vec!["hub://hub-1".into()], "cd".repeat(32));
        let address = home_address(&[hub, behind.clone()]).unwrap();
        assert_eq!(address, "172.20.40.200:7447");
        // Nothing goes through the bridge: no address to name.
        assert_eq!(home_address(&[behind]), None);

        // Neither the hub nor herder on this computer answered.
        assert_eq!(
            reached_nothing_words(Found::Nothing, &address).unwrap(),
            "This browser can't reach 172.20.40.200:7447: your hub is on your home network \
             only. Start or update herder on this computer, then try again."
        );
        // herder here answered, and couldn't reach the hub either.
        let said = reached_nothing_words(Found::Herder, &address).unwrap();
        assert!(
            said.starts_with("herder on this computer can't reach your hub at 172.20.40.200:7447"),
            "{said}"
        );
        assert!(said.contains("Join your home network"), "{said}");
        // A page on this computer probed nothing: P40.30's words stay.
        assert_eq!(reached_nothing_words(Found::Unprobed, &address), None);
    }

    #[test]
    fn a_machine_behind_a_hub_the_link_doesnt_name_says_which_didnt_answer() {
        // Nothing answered on 7450, or a herder too old to open the probe.
        assert_eq!(
            behind_hub_words(Found::Nothing, "studio").unwrap(),
            "This browser reaches studio only through your hub, which is on your home network \
             only. Start or update herder on this computer, then try again."
        );
        // herder here answered, and reached no hub either.
        assert_eq!(
            behind_hub_words(Found::Herder, "studio").unwrap(),
            "herder on this computer can't reach your hub either. Join your home network, or \
             check that the hub is on and that this computer is linked to it, then try again."
        );
        assert_eq!(behind_hub_words(Found::Unprobed, "studio"), None);
    }

    #[test]
    fn a_machine_behind_a_hub_the_link_doesnt_name_goes_through_the_bridge_to_itself() {
        let mac = FleetMachine::at(
            vec!["192.168.1.112:7447".into(), "hub://hub-1".into()],
            "cd".repeat(32),
        );
        let tunneled = FleetMachine::at(vec!["wss://box.example.com".into()], "ef".repeat(32));
        let bridged = to_itself(vec![mac.clone(), tunneled.clone()]);
        assert_eq!(bridged[0].hosts[0], url(&"cd".repeat(32)).unwrap());
        assert_eq!(bridged[0].hosts[1..], mac.hosts[..]);
        // One a browser opens itself needs no bridge.
        assert_eq!(bridged[1], tunneled);
        // `through` leaves it alone: it counts on the hub's bridge.
        assert_eq!(through(vec![mac.clone()]), vec![mac]);
    }

    #[test]
    fn a_machine_behind_a_hub_the_link_doesnt_name_never_says_the_generic_words_for_a_cause() {
        use crate::sign_in_words::{BUSY, not_connected};
        let reach = || Reach::BehindHub("studio".to_owned());
        // Nothing answered on this computer, or herder there answered and reached no hub.
        for found in [Found::Nothing, Found::Herder] {
            let said = behind_hub_words(found, "studio");
            assert_eq!(
                failure(reach(), said.clone(), UNREACHABLE.to_owned()),
                Failure::Unreached(said.unwrap())
            );
        }
        // The hub answered and refused: its own words.
        let said = behind_hub_words(Found::Herder, "studio");
        for refused in [not_connected("studio"), BUSY.to_owned()] {
            assert_eq!(
                failure(reach(), said.clone(), refused.clone()),
                Failure::Failed(refused)
            );
        }
        // A page on this computer probed nothing, and can say no more than that.
        assert_eq!(
            failure(reach(), None, UNREACHABLE.to_owned()),
            Failure::Failed(UNREACHABLE.to_owned())
        );
    }

    #[test]
    fn a_link_out_of_reach_falls_back_to_p40_30s_words() {
        let why = "Your hub has no address a browser can reach.".to_owned();
        let reach = || Reach::OutOfReach(why.clone());
        assert_eq!(
            failure(reach(), None, UNREACHABLE.to_owned()),
            Failure::OutOfReach(why.clone())
        );
        assert_eq!(
            failure(reach(), Some("which".into()), UNREACHABLE.to_owned()),
            Failure::Unreached("which".into())
        );
        // A link the browser reaches itself keeps every failure's own words.
        assert_eq!(
            failure(Reach::Itself, Some("which".into()), UNREACHABLE.to_owned()),
            Failure::Failed(UNREACHABLE.to_owned())
        );
    }

    #[test]
    fn only_a_login_through_the_bridge_is_offered_to_the_herder_app() {
        let hub = FleetMachine::at(vec!["10.0.0.2:7447".into()], HUB.into());
        let bridged = through(vec![hub.clone()]).remove(0);
        let link = app_link(&bridged, "K7Q-4PD").unwrap();
        let uri: LoginUri = link.parse().unwrap();
        assert_eq!(uri.hosts, ["10.0.0.2:7447"]);
        assert_eq!(uri.fingerprint, HUB.to_ascii_lowercase());
        assert_eq!(uri.code, "K7Q-4PD");
        assert!(link.starts_with("herder://login?"), "{link}");
        // Not through the bridge: the page offers nothing, and types its code as before.
        assert_eq!(app_link(&hub, "K7Q-4PD"), None);
        // Nothing to name the machine by but the bridge.
        let alone = FleetMachine::at(vec![url(HUB).unwrap()], HUB.into());
        assert_eq!(app_link(&alone, "K7Q-4PD"), None);
    }

    #[test]
    fn only_a_webkit_browser_is_told_to_open_the_page_in_another() {
        let safari = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 \
                      (KHTML, like Gecko) Version/26.1 Safari/605.1.15";
        let chrome = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 \
                      (KHTML, like Gecko) Chrome/147.0.0.0 Safari/537.36";
        let edge = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like \
                    Gecko) Chrome/147.0.0.0 Safari/537.36 Edg/147.0.0.0";
        let firefox = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10.15; rv:153.0) Gecko/20100101 \
                       Firefox/153.0";
        assert_eq!(refused(safari), SAFARI);
        for other in [chrome, edge, firefox, ""] {
            assert_eq!(refused(other), REFUSED, "{other}");
        }
    }

    #[test]
    fn the_page_waits_for_its_first_connection_only_while_the_person_may_answer() {
        assert_eq!(probe_timeout(false), std::time::Duration::from_secs(10));
        assert_eq!(probe_timeout(true), std::time::Duration::from_secs(120));
        // A browser that doesn't know the permission's name may still ask.
        assert!(Permission::Prompt.may_ask());
        assert!(Permission::Unknown.may_ask());
        assert!(!Permission::Granted.may_ask());
        assert!(!Permission::Denied.may_ask());
    }

    #[test]
    fn the_bridge_names_its_machine_by_fingerprint_on_its_port() {
        let bridge = url(HUB).unwrap();
        assert_eq!(
            bridge,
            format!("ws://127.0.0.1:7450/bridge/{}", HUB.to_ascii_lowercase())
        );
        assert!(is_bridge(&bridge));
        // Nothing but a fingerprint goes in the path.
        assert_eq!(url("../hub"), None);
        assert_eq!(url(&format!("{}?x", &HUB[..63])), None);
        assert!(is_bridge(&probe_url()));
        assert!(!is_bridge("ws://127.0.0.1:7447"));
    }

    #[test]
    fn only_machines_a_browser_cant_reach_go_through_the_bridge_first() {
        let hub = FleetMachine::at(vec!["10.0.0.2:7447".into()], HUB.into());
        let behind = FleetMachine::at(vec!["hub://hub-1".into()], "cd".repeat(32));
        let tunneled = FleetMachine::at(vec!["wss://box.example.com".into()], "ef".repeat(32));
        let bogus = FleetMachine::at(vec!["10.0.0.3:7447".into()], "../x".into());
        let through = through(vec![hub, behind.clone(), tunneled.clone(), bogus.clone()]);
        assert_eq!(
            through[0].hosts,
            [url(HUB).unwrap(), "10.0.0.2:7447".to_owned()]
        );
        assert_eq!(through[1], behind);
        assert_eq!(through[2], tunneled);
        assert_eq!(through[3], bogus, "no bridge for what is no fingerprint");
    }

    #[test]
    fn only_reaching_nothing_through_the_bridge_counts_as_out_of_reach() {
        assert!(reached_nothing(UNREACHABLE));
        assert!(!reached_nothing("No passkey."));
    }

    #[test]
    fn loopback_waits_for_a_click_while_the_browser_would_ask() {
        assert_eq!(Permission::read(Some("granted")), Permission::Granted);
        assert_eq!(Permission::read(Some("prompt")), Permission::Prompt);
        assert_eq!(Permission::read(Some("denied")), Permission::Denied);
        assert_eq!(Permission::read(None), Permission::Unknown);
        assert!(Permission::Granted.allows_on_load());
        assert!(Permission::Unknown.allows_on_load());
        assert!(!Permission::Prompt.allows_on_load());
        assert!(!Permission::Denied.allows_on_load());
    }

    #[test]
    fn a_page_served_from_this_computer_is_local() {
        assert!(local_page("localhost"));
        assert!(local_page("127.0.0.1"));
        assert!(local_page("[::1]"));
        assert!(!local_page("herder.sh"));
    }
}
