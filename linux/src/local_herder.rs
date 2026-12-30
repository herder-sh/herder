//! herder on this computer, as the Mac app's This Mac says it (#1705): while the daemon
//! `herder service install` runs here doesn't answer, Hub's Overview says so in a calm grey
//! line with **Start**, and the hub's row doesn't read Connected for the app's own route to
//! it. Browser sign-ins and the hub's relays to this computer go through its daemon.

use std::io::Read;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use adw::prelude::*;
use herder_client_core::GatewayState;

/// herder's port on loopback, unless its config says another.
const PORT: u16 = 7447;

/// The line it shows while herder here is down.
pub const LINE: &str = "herder on this computer isn’t running.";

/// Whether herder's daemon on this computer runs, as the app finds it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// It answers, or the app goes through it.
    #[default]
    Running,
    /// No herder service is set up here.
    NotSetUp,
    /// It is set up here but doesn't answer.
    Down,
}

impl State {
    /// `gateway` is client-core's, `installed` whether `herder service install`'s unit is
    /// here, `listening` whether herder's port answers on loopback. One going through is up;
    /// one that announced itself is down until its port answers again, as client-core says it
    /// down until a connection next goes through it.
    pub fn of(gateway: &GatewayState, installed: bool, listening: bool) -> Self {
        match gateway {
            GatewayState::Through { .. } => Self::Running,
            _ if listening => Self::Running,
            GatewayState::Down { .. } => Self::Down,
            GatewayState::Direct if installed => Self::Down,
            GatewayState::Direct => Self::NotSetUp,
        }
    }

    /// A hub's connection word as its row says it: the app reaching a hub on its own while
    /// herder here is down is not this computer being connected.
    pub fn hub_state(self, word: &str, connected: bool) -> String {
        if self == Self::Down && connected {
            "This app reaches it, but herder on this computer isn’t on it".to_owned()
        } else {
            word.to_owned()
        }
    }
}

/// What Start runs: `herder service restart` where the service is installed, else
/// `herder service install`.
pub fn start_action(installed: bool) -> &'static str {
    if installed { "restart" } else { "install" }
}

/// Where `herder service install` puts its systemd user unit.
fn unit_path(xdg_config_home: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
    let config = match xdg_config_home {
        Some(dir) if dir.is_absolute() => dir.to_path_buf(),
        _ => home.filter(|home| home.is_absolute())?.join(".config"),
    };
    Some(config.join("systemd/user/herder.service"))
}

/// Whether `herder service install`'s unit is here.
fn installed() -> bool {
    let xdg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    unit_path(xdg.as_deref(), home.as_deref()).is_some_and(|path| path.is_file())
}

/// Whether something answers on herder's port of loopback, within a second.
fn listening() -> bool {
    TcpStream::connect_timeout(
        &SocketAddr::from(([127, 0, 0, 1], PORT)),
        Duration::from_secs(1),
    )
    .is_ok()
}

/// What this computer's herder is now, asked off the main thread: whether its service is
/// installed, and the state.
pub async fn check(gateway: GatewayState) -> (bool, State) {
    gtk::gio::spawn_blocking(move || {
        let installed = installed();
        // The port is asked only when the gateway doesn't go through it.
        let listening = !matches!(gateway, GatewayState::Through { .. }) && listening();
        (installed, State::of(&gateway, installed, listening))
    })
    .await
    .unwrap_or((false, State::Running))
}

/// Runs `herder service <action>` and waits up to 15 seconds for herder to answer; why it
/// didn't, or nil.
pub async fn start(action: &'static str) -> Option<String> {
    gtk::gio::spawn_blocking(move || run(action))
        .await
        .unwrap_or_else(|_| Some("Starting herder stopped.".to_owned()))
}

fn run(action: &str) -> Option<String> {
    let in_terminal = format!("Run herder service {action} in a terminal.");
    let child = Command::new("herder")
        .args(["service", action])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn();
    let Ok(mut child) = child else {
        return Some(in_terminal);
    };
    let mut errors = String::new();
    if let Some(mut stderr) = child.stderr.take() {
        let _ = stderr.read_to_string(&mut errors);
    }
    match child.wait() {
        Ok(status) if status.success() => {}
        Ok(_) => {
            return Some(
                errors
                    .lines()
                    .rev()
                    .find(|line| !line.trim().is_empty())
                    .map_or(in_terminal, |line| line.trim().to_owned()),
            );
        }
        Err(_) => return Some(in_terminal),
    }
    for _ in 0..15 {
        if listening() {
            return None;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    Some("herder started but isn’t answering. See journalctl --user -u herder.".to_owned())
}

/// The calm line Hub's Overview shows while herder here is down: what is wrong, why Start
/// failed under it, and Start, or a spinner while it starts.
// screen: local-herder-down
pub fn card(
    problem: Option<&str>,
    starting: bool,
    start: impl Fn() + 'static,
) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::new();
    group.add_css_class("local-herder-down");
    let text = gtk::Box::new(gtk::Orientation::Vertical, 4);
    text.set_hexpand(true);
    let line = gtk::Label::builder()
        .label(LINE)
        .xalign(0.0)
        .wrap(true)
        .build();
    line.add_css_class("dim-label");
    text.append(&line);
    if let Some(problem) = problem {
        let why = gtk::Label::builder()
            .label(problem)
            .xalign(0.0)
            .wrap(true)
            .selectable(true)
            .build();
        why.add_css_class("dim-label");
        why.add_css_class("caption");
        text.append(&why);
    }
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.append(&text);
    if starting {
        let spinner = gtk::Spinner::builder()
            .spinning(true)
            .valign(gtk::Align::Center)
            .build();
        row.append(&spinner);
    } else {
        let button = crate::design::button("Start", crate::design::Kind::Secondary);
        button.connect_clicked(move |_| start());
        row.append(&button);
    }
    group.add(&row);
    group
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A daemon that announced itself and doesn't answer is down, as is an installed service
    /// whose port doesn't answer; going through it, or answering, is running; nothing set up
    /// is not down.
    #[test]
    fn herder_here_is_down_when_set_up_and_not_answering() {
        let down = GatewayState::Down {
            host_id: herder_protocol::HostId::new("this-computer"),
            error: "connection refused".to_owned(),
        };
        let through = GatewayState::Through {
            host_id: herder_protocol::HostId::new("this-computer"),
        };
        assert_eq!(State::of(&down, false, false), State::Down);
        // Started again, it answers before a connection goes through it.
        assert_eq!(State::of(&down, true, true), State::Running);
        assert_eq!(State::of(&through, true, false), State::Running);
        assert_eq!(State::of(&GatewayState::Direct, true, false), State::Down);
        assert_eq!(State::of(&GatewayState::Direct, true, true), State::Running);
        assert_eq!(
            State::of(&GatewayState::Direct, false, true),
            State::Running
        );
        assert_eq!(
            State::of(&GatewayState::Direct, false, false),
            State::NotSetUp
        );
    }

    /// The hub's row doesn't say Connected for the app's own route while herder here is down.
    #[test]
    fn the_hub_reached_on_the_apps_own_route_is_not_connected_for_this_computer() {
        assert_eq!(State::Running.hub_state("Connected", true), "Connected");
        assert_eq!(State::NotSetUp.hub_state("Connected", true), "Connected");
        let down = State::Down.hub_state("Connected", true);
        assert!(!down.starts_with("Connected"));
        assert!(down.contains("herder on this computer isn’t on it"));
        assert_eq!(State::Down.hub_state("Offline", false), "Offline");
    }

    /// Start restarts an installed service and installs one where there is none.
    #[test]
    fn start_restarts_or_installs_the_service() {
        assert_eq!(start_action(true), "restart");
        assert_eq!(start_action(false), "install");
    }

    /// The unit is where `herder service install` writes it: under `XDG_CONFIG_HOME` when
    /// it is absolute, else under the home's .config.
    #[test]
    fn the_unit_is_found_where_the_service_installs_it() {
        let home = Path::new("/home/me");
        assert_eq!(
            unit_path(None, Some(home)),
            Some(PathBuf::from(
                "/home/me/.config/systemd/user/herder.service"
            ))
        );
        assert_eq!(
            unit_path(Some(Path::new("/xdg")), Some(home)),
            Some(PathBuf::from("/xdg/systemd/user/herder.service"))
        );
        assert_eq!(
            unit_path(Some(Path::new("relative")), Some(home)),
            Some(PathBuf::from(
                "/home/me/.config/systemd/user/herder.service"
            ))
        );
        assert_eq!(unit_path(None, None), None);
    }
}
