//! herder in a browser: the web app's UI, in Leptos, over `herder-client-core` running as
//! WASM (docs/specs/web-app.md). The browser is an ordinary herder device: it keeps its device
//! keys in IndexedDB and reaches machines at their `wss://` addresses, or through their hub.
//!
//! [`start`] mounts the app on the page `trunk` builds from `index.html`. The UI exists only
//! on wasm32; natively the crate is what a person pastes ([`paste`]), the fleet's rows and the
//! Board ([`fleet`]), the window's lists ([`lists`]), a machine's page ([`machine`]), the Hub
//! and a hub's page ([`hub`]), its scheduled jobs ([`jobs`]), providers and accounts
//! ([`accounts`]), what the personal agent's line is told ([`agent_line`]), the person's
//! pending asks ([`asks`]), a
//! session's transcript as folded from its events ([`session`]), the agent's Markdown
//! ([`markdown`]), replies in the agent's chat ([`replies`]), what starting a session picks ([`starting`]), the Tasks board ([`tasks`]), the terminal emulator
//! ([`term`]), integrations and bots ([`integrations`]), skills ([`skills`]), keyboard
//! shortcuts ([`shortcuts`]) and the fleet's people, devices and passkeys ([`people`]) and
//! the login an approval shows ([`waiting`]), and reaching a hub through herder on this
//! computer ([`bridge`]),
//! which unit tests cover.

/// The web app's address. Moving the app changes only this line; [`WEB_APP`] follows it.
pub const WEB_APP_URL: &str = "https://app.herder.sh/";

/// The web app's address as texts name it: [`WEB_APP_URL`] without its scheme and its last
/// slash.
pub const WEB_APP: &str = shown(WEB_APP_URL);

/// `url` as texts name it: without `https://` and a last `/`.
const fn shown(url: &'static str) -> &'static str {
    let scheme = "https://".len();
    let (_, rest) = url.split_at(scheme);
    match rest.as_bytes() {
        [.., b'/'] => rest.split_at(rest.len() - 1).0,
        _ => rest,
    }
}

pub mod accounts;
pub mod activity;
pub mod agent_line;
pub mod asks;
pub mod bots;
pub mod bridge;
pub mod fleet;
pub mod hub;
pub mod integrations;
pub mod jobs;
pub mod lists;
pub mod machine;
pub mod markdown;
pub mod passage;
pub mod paste;
pub mod people;
pub mod project_settings;
pub mod replies;
pub mod session;
pub mod shortcuts;
pub mod sign_in_words;
pub mod skills;
pub mod starting;
pub mod step_up;
pub mod tasks;
pub mod term;
pub mod transcript;
pub mod waiting;
pub mod workload;

#[cfg(target_arch = "wasm32")]
mod activity_view;
#[cfg(target_arch = "wasm32")]
mod add_device;
#[cfg(target_arch = "wasm32")]
mod agent_view;
#[cfg(target_arch = "wasm32")]
mod app;
#[cfg(target_arch = "wasm32")]
mod approve;
#[cfg(target_arch = "wasm32")]
mod artifacts;
#[cfg(target_arch = "wasm32")]
mod asks_view;
#[cfg(target_arch = "wasm32")]
mod board;
#[cfg(target_arch = "wasm32")]
mod bots_view;
#[cfg(target_arch = "wasm32")]
mod card_motion;
#[cfg(target_arch = "wasm32")]
mod composer;
#[cfg(target_arch = "wasm32")]
mod fetch;
#[cfg(target_arch = "wasm32")]
mod fleet_people;
#[cfg(target_arch = "wasm32")]
mod folder_browser;
#[cfg(target_arch = "wasm32")]
mod hub_area;
#[cfg(target_arch = "wasm32")]
mod hub_page_view;
#[cfg(target_arch = "wasm32")]
mod hub_view;
#[cfg(target_arch = "wasm32")]
mod icon;
#[cfg(target_arch = "wasm32")]
mod inspector;
#[cfg(target_arch = "wasm32")]
mod integrations_view;
#[cfg(target_arch = "wasm32")]
mod jobs_view;
#[cfg(target_arch = "wasm32")]
mod lists_view;
#[cfg(target_arch = "wasm32")]
mod machine_view;
#[cfg(target_arch = "wasm32")]
mod new_session;
#[cfg(target_arch = "wasm32")]
mod passage_view;
#[cfg(target_arch = "wasm32")]
mod passkey;
#[cfg(target_arch = "wasm32")]
mod people_view;
#[cfg(target_arch = "wasm32")]
mod project_settings_view;
#[cfg(target_arch = "wasm32")]
mod providers_view;
#[cfg(target_arch = "wasm32")]
mod secrets;
#[cfg(target_arch = "wasm32")]
mod session_parts;
#[cfg(target_arch = "wasm32")]
mod session_view;
#[cfg(target_arch = "wasm32")]
mod sheet;
#[cfg(target_arch = "wasm32")]
mod shell;
#[cfg(target_arch = "wasm32")]
mod shortcuts_view;
#[cfg(target_arch = "wasm32")]
mod sign_in;
#[cfg(target_arch = "wasm32")]
mod skill_picker;
#[cfg(target_arch = "wasm32")]
mod skills_view;
#[cfg(target_arch = "wasm32")]
mod sparkline;
#[cfg(target_arch = "wasm32")]
mod splash;
#[cfg(target_arch = "wasm32")]
mod tasks_view;
#[cfg(target_arch = "wasm32")]
mod terminal;
#[cfg(target_arch = "wasm32")]
mod welcome;
#[cfg(target_arch = "wasm32")]
mod you;

#[cfg(target_arch = "wasm32")]
pub use app::{App, start};
#[cfg(target_arch = "wasm32")]
pub use passkey::Passkeys;
