//! The accounts screen: every machine's accounts with their usage windows, the add-account
//! dialog for the selected machine, and logging the selected account in again once its login
//! expired, in a login terminal like adding one, and removing the selected account after
//! asking. The machine refuses removing an account sessions still run on; the account's
//! config dir, with any login in it, stays on the machine.
//!
//! Usage is what the daemon last heard from each provider. Every account takes part in
//! failover; pinning is set in each daemon's own config, and the screen shows it as the daemon
//! reports it and says where it lives.

use herder_client_core::{ConnectionState, Machine};
use herder_protocol::{Account, AccountId, CommandBody, CommandResult, HostId, Role};
use ratatui::crossterm::event::{KeyCode, KeyEvent};

use crate::accounts::{self, AddAccount, Outcome};
use crate::action::Action;
use crate::app::{App, Effect};
use crate::compose::Origin;
use crate::terminal::{self, Target};

/// The accounts screen, shown over the main screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AccountScreen {
    /// The row the user selected; until they move, the first one.
    pub chosen: Option<Pick>,
    /// The add-account dialog, over the screen.
    pub adding: Option<AddAccount>,
    /// Asking before removing an account, over the screen.
    pub removing: Option<Removing>,
}

/// The account the screen asks before removing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removing {
    /// Its machine.
    pub host_id: HostId,
    /// The account.
    pub account_id: AccountId,
    /// The removal is on its way.
    pub sending: bool,
}

/// A row of the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    /// A machine's heading.
    Machine(HostId),
    /// One of its accounts.
    Account(HostId, AccountId),
}

impl Pick {
    /// The machine the row belongs to.
    pub fn host_id(&self) -> &HostId {
        match self {
            Pick::Machine(host_id) | Pick::Account(host_id, _) => host_id,
        }
    }
}

/// Every row: the hub's logins once, as every machine on the hub lists them (each at the
/// first machine that does), then each machine and its own accounts in the daemon's order.
pub fn rows(machines: &[Machine]) -> Vec<Pick> {
    let mut seen = std::collections::HashSet::new();
    let hub = machines.iter().flat_map(|machine| {
        machine
            .accounts
            .iter()
            .filter(|account| account.hub_login.is_some())
            .filter(|account| seen.insert(account.account_id.clone()))
            .map(|account| Pick::Account(machine.host_id.clone(), account.account_id.clone()))
            .collect::<Vec<_>>()
    });
    let hub: Vec<Pick> = hub.collect();
    let own = machines.iter().flat_map(|machine| {
        let host_id = &machine.host_id;
        std::iter::once(Pick::Machine(host_id.clone())).chain(
            machine
                .accounts
                .iter()
                .filter(|account| account.hub_login.is_none())
                .map(|account| Pick::Account(host_id.clone(), account.account_id.clone())),
        )
    });
    hub.into_iter().chain(own).collect()
}

impl AccountScreen {
    /// Index of the selected row in `rows`: the chosen one, else the first account, else the
    /// first machine.
    pub fn selected(&self, rows: &[Pick]) -> Option<usize> {
        match &self.chosen {
            Some(chosen) => rows.iter().position(|row| row == chosen),
            None => rows
                .iter()
                .position(|row| matches!(row, Pick::Account(..)))
                .or((!rows.is_empty()).then_some(0)),
        }
    }
}

/// Input to the screen or its dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// Close the screen.
    Close,
    /// Select the previous row.
    Up,
    /// Select the next row.
    Down,
    /// Select the first row.
    Top,
    /// Select the last row.
    Bottom,
    /// Open the add-account dialog for the selected row's machine.
    Add,
    /// Log the selected account in again.
    LogInAgain,
    /// Ask before removing the selected account.
    Remove,
    /// Remove the account asked about.
    ConfirmRemove,
    /// Keep the account asked about.
    KeepAccount,
    /// Input to the add-account dialog.
    Dialog(crate::machines::Input),
}

/// The action a key asks for while the screen is open.
pub fn for_key(key: KeyEvent, screen: &AccountScreen) -> Option<Action> {
    if screen.adding.is_some() {
        return accounts::input_for_key(key).map(|input| Action::Accounts(Input::Dialog(input)));
    }
    if screen.removing.is_some() {
        let input = match key.code {
            KeyCode::Enter | KeyCode::Char('y') => Input::ConfirmRemove,
            KeyCode::Esc | KeyCode::Backspace | KeyCode::Char('n') => Input::KeepAccount,
            _ => return None,
        };
        return Some(Action::Accounts(input));
    }
    let input = match key.code {
        KeyCode::Esc | KeyCode::Backspace | KeyCode::Left | KeyCode::Char('A' | 'h' | 'q') => {
            Input::Close
        }
        KeyCode::Char('k') | KeyCode::Up => Input::Up,
        KeyCode::Char('j') | KeyCode::Down => Input::Down,
        KeyCode::Char('g') | KeyCode::Home | KeyCode::PageUp => Input::Top,
        KeyCode::Char('G') | KeyCode::End | KeyCode::PageDown => Input::Bottom,
        KeyCode::Char('n') => Input::Add,
        KeyCode::Char('l') => Input::LogInAgain,
        KeyCode::Char('d') => Input::Remove,
        KeyCode::Char('r') => return Some(Action::Reconnect),
        KeyCode::Char('?') => return Some(Action::ToggleHelp),
        _ => return None,
    };
    Some(Action::Accounts(input))
}

impl App {
    /// Carries out one input to the accounts screen.
    pub(crate) fn account_input(&mut self, input: Input) -> Vec<Effect> {
        let Some(screen) = &mut self.account_screen else {
            return Vec::new();
        };
        if let Input::Dialog(input) = input {
            let Some(adding) = &mut screen.adding else {
                return Vec::new();
            };
            match adding.input(input) {
                Outcome::Open => {}
                Outcome::Closed => screen.adding = None,
                Outcome::Login(new) => {
                    let host_id = adding.host_id.clone();
                    let target = terminal::login_or_install(&self.machines, &host_id, new);
                    screen.adding = None;
                    return vec![Effect::AttachTerminal { host_id, target }];
                }
                Outcome::AddEndpoint(command) => {
                    return vec![accounts::send(adding.host_id.clone(), command)];
                }
            }
            return Vec::new();
        }
        let rows = rows(&self.machines);
        let at = screen.selected(&rows);
        let last = rows.len().saturating_sub(1);
        let go = |to: usize| rows.get(to).cloned();
        match input {
            Input::Close => self.account_screen = None,
            Input::Up => screen.chosen = at.and_then(|at| go(at.saturating_sub(1))),
            Input::Down => screen.chosen = at.and_then(|at| go((at + 1).min(last))),
            Input::Top => screen.chosen = go(0),
            Input::Bottom => screen.chosen = go(last),
            Input::Add => {
                let Some(host_id) = at.map(|at| rows[at].host_id().clone()) else {
                    return Vec::new();
                };
                match terminal::refusal(&self.machines, &host_id) {
                    Some(refusal) => self.notice = Some(format!("adding accounts: {refusal}")),
                    None => {
                        screen.adding =
                            Some(AddAccount::for_provider(host_id.clone(), 0, &self.machines));
                        return vec![crate::accounts::ask_hub(host_id)];
                    }
                }
            }
            Input::LogInAgain => {
                let Some(Pick::Account(host_id, account_id)) = at.map(|at| rows[at].clone()) else {
                    self.notice = Some("select an account to log in again".to_owned());
                    return Vec::new();
                };
                match find(&self.machines, &host_id, &account_id) {
                    Some(account) if account.hub_login.is_some() => {
                        self.notice = Some("a hub login signs in on the hub".to_owned());
                        return Vec::new();
                    }
                    Some(account) if account.endpoint.is_some() => {
                        self.notice = Some("an endpoint account has no login".to_owned());
                        return Vec::new();
                    }
                    _ => {}
                }
                match terminal::refusal(&self.machines, &host_id) {
                    Some(refusal) => self.notice = Some(format!("logging in again: {refusal}")),
                    None => {
                        return vec![Effect::AttachTerminal {
                            host_id,
                            target: Target::LogInAgain(account_id),
                        }];
                    }
                }
            }
            Input::Remove => {
                let Some(Pick::Account(host_id, account_id)) = at.map(|at| rows[at].clone()) else {
                    self.notice = Some("select an account to remove".to_owned());
                    return Vec::new();
                };
                match remove_refusal(&self.machines, &host_id, &account_id) {
                    Some(refusal) => self.notice = Some(refusal.to_owned()),
                    None => {
                        screen.removing = Some(Removing {
                            host_id,
                            account_id,
                            sending: false,
                        });
                    }
                }
            }
            Input::ConfirmRemove => {
                let Some(removing) = screen.removing.as_mut().filter(|r| !r.sending) else {
                    return Vec::new();
                };
                removing.sending = true;
                return vec![Effect::Send {
                    host_id: removing.host_id.clone(),
                    command: CommandBody::RemoveAccount {
                        account_id: removing.account_id.clone(),
                    },
                    origin: Origin::RemoveAccount(removing.host_id.clone()),
                }];
            }
            Input::KeepAccount => screen.removing = None,
            Input::Dialog(_) => {}
        }
        Vec::new()
    }

    /// The machine's answer to removing an account: the dialog closes, and the status line
    /// says it is gone, or why the machine refused.
    pub(crate) fn account_removed(
        &mut self,
        host_id: &HostId,
        result: Result<CommandResult, String>,
    ) {
        let Some(screen) = &mut self.account_screen else {
            return;
        };
        let Some(removing) = screen
            .removing
            .take_if(|removing| removing.host_id == *host_id && removing.sending)
        else {
            return;
        };
        let account_id = removing.account_id;
        self.notice = Some(match result {
            Ok(_) => {
                // Its row is gone: its machine's takes the selection.
                screen.chosen = Some(Pick::Machine(removing.host_id));
                format!("removed {account_id}; its config dir stays on the machine")
            }
            Err(error) => format!("removing {account_id}: {error}"),
        });
    }

    /// Whether the accounts screen is open on an account its machine lets this user remove.
    pub(crate) fn on_removable_account(&self) -> bool {
        self.account_screen.as_ref().is_some_and(|screen| {
            let rows = rows(&self.machines);
            screen.selected(&rows).is_some_and(|at| match &rows[at] {
                Pick::Account(host_id, account_id) => {
                    remove_refusal(&self.machines, host_id, account_id).is_none()
                }
                Pick::Machine(_) => false,
            })
        })
    }

    /// Whether the accounts screen is open on a login account, which can be logged in again.
    pub(crate) fn on_account(&self) -> bool {
        self.account_screen.as_ref().is_some_and(|screen| {
            let rows = rows(&self.machines);
            screen.selected(&rows).is_some_and(|at| match &rows[at] {
                Pick::Account(host_id, account_id) => find(&self.machines, host_id, account_id)
                    .is_some_and(|account| {
                        account.endpoint.is_none() && account.hub_login.is_none()
                    }),
                Pick::Machine(_) => false,
            })
        })
    }

    /// Pasted text for the add-account dialog of the accounts screen; returns whether it took
    /// the text.
    pub(crate) fn paste_accounts(&mut self, text: &str) -> bool {
        let Some(screen) = &mut self.account_screen else {
            return false;
        };
        if let Some(field) = screen.adding.as_mut().and_then(AddAccount::field) {
            field.push_str(text.trim().lines().next().unwrap_or(""));
        }
        true
    }
}

/// Why this user cannot remove `account_id` from `host_id`'s machine; the machine checks the
/// rest, such as the sessions that still run on it.
fn remove_refusal(
    machines: &[Machine],
    host_id: &HostId,
    account_id: &AccountId,
) -> Option<&'static str> {
    let Some(machine) = machines.iter().find(|m| m.host_id == *host_id) else {
        return Some("the machine is gone");
    };
    if machine.role != Some(Role::Owner) {
        return Some("only the machine's owners remove accounts");
    }
    if machine.connection != ConnectionState::Connected {
        return Some("removing accounts: the machine is not connected");
    }
    match find(machines, host_id, account_id) {
        None => Some("the account is gone"),
        Some(account) if account.hub_login.is_some() => {
            Some("a hub login is removed on the hub's Logins page")
        }
        Some(_) => None,
    }
}

/// The account `account_id` of `host_id`'s machine, if listed.
pub fn find<'a>(
    machines: &'a [Machine],
    host_id: &HostId,
    account_id: &AccountId,
) -> Option<&'a Account> {
    machines
        .iter()
        .find(|machine| machine.host_id == *host_id)?
        .accounts
        .iter()
        .find(|account| account.account_id == *account_id)
}

/// A usage window's name as people say it: `five_hour` is the session limit, `seven_day` the
/// weekly one, and `seven_day_<model>` the weekly one of a model.
pub fn window_label(window: &str) -> String {
    // Codex names a window of a limit other than its own `<limit>.<length>`.
    if let Some((limit, length)) = window.split_once('.') {
        return format!("{} · {limit}", window_label(length));
    }
    match window {
        "five_hour" => "Session".to_owned(),
        "seven_day" | "weekly" => "Weekly".to_owned(),
        "daily" => "Daily".to_owned(),
        _ => match window.strip_prefix("seven_day_") {
            Some(model) => format!("Weekly · {}", capitalized(model)),
            None => window.replace('_', " "),
        },
    }
}

fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// How long until `secs` seconds from now, as `2h 13m` or `5d 3h`.
pub fn until(secs: i64) -> String {
    let minutes = secs.max(0) / 60;
    let (days, hours, minutes) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {minutes}m")
    } else {
        format!("{minutes}m")
    }
}

#[cfg(test)]
mod tests {
    use herder_protocol::Provider;
    use ratatui::crossterm::event::KeyModifiers;

    use super::*;
    use crate::app::Msg;
    use crate::fake::{self, machine};

    fn press(app: &mut App, code: KeyCode) -> Vec<Effect> {
        app.update(Msg::Key(KeyEvent::new(code, KeyModifiers::NONE)))
    }

    fn app() -> App {
        let mut app = App::default();
        let mut h1 = machine("h1", "box", &[]);
        h1.accounts = vec![
            fake::account("claude-main", "Main"),
            fake::account("claude-work", "Work"),
        ];
        app.update(Msg::Machines(vec![h1, machine("h2", "laptop", &[])]));
        app
    }

    fn chosen(app: &App) -> Option<Pick> {
        let screen = app.account_screen.as_ref().unwrap();
        let rows = rows(&app.machines);
        screen.selected(&rows).map(|at| rows[at].clone())
    }

    #[test]
    fn the_screen_moves_over_machines_and_accounts_and_closes() {
        let mut app = app();
        press(&mut app, KeyCode::Char('A'));
        let main = Pick::Account(HostId::new("h1"), AccountId::new("claude-main"));
        assert_eq!(chosen(&app), Some(main));
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(chosen(&app), Some(Pick::Machine(HostId::new("h2"))));
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(chosen(&app), Some(Pick::Machine(HostId::new("h2"))));
        press(&mut app, KeyCode::Char('g'));
        assert_eq!(chosen(&app), Some(Pick::Machine(HostId::new("h1"))));
        // Keys meant for the session list do not reach it.
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.open, None);
        assert_eq!(press(&mut app, KeyCode::Char('r')), [Effect::Wake]);
        press(&mut app, KeyCode::Backspace);
        assert_eq!(app.account_screen, None);
    }

    #[test]
    fn n_runs_the_login_of_an_account_on_the_selected_machine() {
        let mut app = app();
        press(&mut app, KeyCode::Char('A'));
        press(&mut app, KeyCode::Char('G'));
        press(&mut app, KeyCode::Char('n'));
        let adding = |app: &App| app.account_screen.as_ref().unwrap().adding.clone();
        assert_eq!(adding(&app).unwrap().host_id, HostId::new("h2"));
        // Esc closes only the dialog.
        press(&mut app, KeyCode::Esc);
        assert_eq!(adding(&app), None);
        assert!(app.account_screen.is_some());

        press(&mut app, KeyCode::Char('n'));
        press(&mut app, KeyCode::Right);
        assert_eq!(
            press(&mut app, KeyCode::Enter),
            [Effect::AttachTerminal {
                host_id: HostId::new("h2"),
                target: Target::Login(herder_client_core::NewAccount {
                    account_id: AccountId::new("codex"),
                    provider: Provider::Codex,
                    label: None,
                    config_dir: None,
                }),
            }]
        );
        // The screen stays, to show the account once its login succeeds.
        assert_eq!(adding(&app), None);
        assert!(app.account_screen.is_some());
    }

    fn adding(app: &App) -> Option<AddAccount> {
        app.account_screen.as_ref().unwrap().adding.clone()
    }

    #[test]
    fn the_endpoint_form_sends_the_account_and_closes_once_the_machine_takes_it() {
        let mut app = app();
        press(&mut app, KeyCode::Char('A'));
        press(&mut app, KeyCode::Char('n'));
        // Claude can use an endpoint: the kind follows the provider.
        assert_eq!(adding(&app).unwrap().fields()[1], accounts::Field::Kind);
        press(&mut app, KeyCode::Tab);
        press(&mut app, KeyCode::Char(' '));
        assert_eq!(
            adding(&app).unwrap().fields(),
            [
                accounts::Field::Provider,
                accounts::Field::Kind,
                accounts::Field::Id,
                accounts::Field::Label,
                accounts::Field::Url,
                accounts::Field::Key,
            ]
        );
        // Without a URL, nothing is sent and the URL is focused.
        assert_eq!(press(&mut app, KeyCode::Enter), []);
        let form = adding(&app).unwrap();
        assert_eq!(form.focus, accounts::Field::Url);
        assert_eq!(
            form.error.as_deref(),
            Some("enter the endpoint's http:// or https:// URL")
        );
        fake::type_text(&mut app, "ftp://box");
        assert_eq!(press(&mut app, KeyCode::Enter), []);
        app.update(Msg::Key(KeyEvent::new(
            KeyCode::Char('u'),
            KeyModifiers::CONTROL,
        )));
        fake::type_text(&mut app, "https://proxy.lan/v1");
        // Without a key, the key is focused.
        assert_eq!(press(&mut app, KeyCode::Enter), []);
        let form = adding(&app).unwrap();
        assert_eq!(form.focus, accounts::Field::Key);
        assert_eq!(form.error.as_deref(), Some("enter the endpoint's key"));
        fake::type_text(&mut app, "sk-1");
        // The key never shows in the app's state.
        assert!(!format!("{app:?}").contains("sk-1"));

        let sent = press(&mut app, KeyCode::Enter);
        assert_eq!(
            sent,
            [Effect::Send {
                host_id: HostId::new("h1"),
                command: herder_protocol::CommandBody::AddEndpointAccount {
                    account_id: AccountId::new("claude"),
                    provider: Provider::Claude,
                    label: None,
                    endpoint: "https://proxy.lan/v1".into(),
                    key: Some(herder_protocol::SecretValue::new("sk-1").unwrap()),
                    key_secret: None,
                },
                origin: crate::compose::Origin::AddAccount(HostId::new("h1")),
            }]
        );
        // One at a time.
        assert!(adding(&app).unwrap().sending);
        assert_eq!(press(&mut app, KeyCode::Enter), []);

        // A refusal shows in the form, which may try again.
        app.update(Msg::Sent {
            origin: crate::compose::Origin::AddAccount(HostId::new("h1")),
            result: Err("account claude already exists".into()),
        });
        let form = adding(&app).unwrap();
        assert!(!form.sending);
        assert_eq!(form.error.as_deref(), Some("account claude already exists"));
        assert_eq!(press(&mut app, KeyCode::Enter).len(), 1);

        // Taken: the form closes, and the screen shows the account once listed.
        app.update(Msg::Sent {
            origin: crate::compose::Origin::AddAccount(HostId::new("h1")),
            result: Ok(herder_protocol::CommandResult::Applied),
        });
        assert_eq!(adding(&app), None);
        assert!(app.account_screen.is_some());
    }

    /// The machine's answer to where it backs up: linked to a hub whose CLIProxyAPI it
    /// reaches at `cliproxyapi`, fetching secrets from it or not.
    fn linked(cliproxyapi: Option<&str>, secrets: bool) -> Msg {
        Msg::Sent {
            origin: crate::compose::Origin::AccountHub(HostId::new("h1")),
            result: Ok(herder_protocol::CommandResult::HubLink {
                is_hub: false,
                hub: Some(herder_protocol::LinkedHub {
                    address: "hub.lan:7447".into(),
                    fingerprint: "ab".repeat(32),
                    backup: true,
                    secrets,
                    cliproxyapi: cliproxyapi.map(str::to_owned),
                }),
                volume: None,
                local_hub: false,
            }),
        }
    }

    #[test]
    fn the_hubs_logins_are_offered_where_the_machine_reaches_them_and_need_nothing_typed() {
        let mut app = app();
        press(&mut app, KeyCode::Char('A'));
        // Opening the form asks the machine where it backs up.
        assert_eq!(
            press(&mut app, KeyCode::Char('n')),
            [Effect::Send {
                host_id: HostId::new("h1"),
                command: herder_protocol::CommandBody::GetHubLink,
                origin: crate::compose::Origin::AccountHub(HostId::new("h1")),
            }]
        );
        let kinds = [accounts::Kind::Login, accounts::Kind::Endpoint];
        assert_eq!(adding(&app).unwrap().kinds(), kinds);
        // A hub without a CLIProxyAPI, or one the machine fetches no secrets from, offers none.
        app.update(linked(None, true));
        assert_eq!(adding(&app).unwrap().kinds(), kinds);
        app.update(linked(Some("https://cpa.lan:8317"), false));
        assert_eq!(adding(&app).unwrap().kinds(), kinds);
        app.update(linked(Some("https://cpa.lan:8317"), true));
        assert_eq!(
            adding(&app).unwrap().kinds(),
            [
                accounts::Kind::Login,
                accounts::Kind::Endpoint,
                accounts::Kind::Hub
            ]
        );
        // Left from a login wraps round to the hub's logins: no URL, no key, no config dir.
        press(&mut app, KeyCode::Tab);
        press(&mut app, KeyCode::Left);
        let form = adding(&app).unwrap();
        assert_eq!(form.kind, accounts::Kind::Hub);
        assert_eq!(form.kind.name(), "the hub's logins");
        assert_eq!(
            form.fields(),
            [
                accounts::Field::Provider,
                accounts::Field::Kind,
                accounts::Field::Id,
                accounts::Field::Label,
            ]
        );
        assert_eq!(
            press(&mut app, KeyCode::Enter),
            [Effect::Send {
                host_id: HostId::new("h1"),
                command: herder_protocol::CommandBody::AddEndpointAccount {
                    account_id: AccountId::new("claude"),
                    provider: Provider::Claude,
                    label: None,
                    endpoint: "https://cpa.lan:8317".into(),
                    key: None,
                    key_secret: Some("CLIPROXYAPI_KEY".parse().unwrap()),
                },
                origin: crate::compose::Origin::AddAccount(HostId::new("h1")),
            }]
        );
    }

    #[test]
    fn providers_without_endpoints_only_log_in() {
        let mut app = app();
        press(&mut app, KeyCode::Char('A'));
        press(&mut app, KeyCode::Char('n'));
        press(&mut app, KeyCode::Tab);
        press(&mut app, KeyCode::Right);
        assert_eq!(adding(&app).unwrap().kind, accounts::Kind::Endpoint);
        // Cursor has no endpoint: the form goes back to a login, without the choice.
        press(&mut app, KeyCode::BackTab);
        press(&mut app, KeyCode::Right);
        press(&mut app, KeyCode::Right);
        let form = adding(&app).unwrap();
        assert_eq!(form.provider(), &Provider::Cursor);
        assert_eq!(form.kind, accounts::Kind::Login);
        assert!(!form.fields().contains(&accounts::Field::Kind));
    }

    #[test]
    fn a_hub_login_has_no_login_to_run_here() {
        let mut app = App::default();
        let mut h1 = machine("h1", "box", &[]);
        h1.accounts = vec![fake::hub_login_account("work", "claude-ada.json", "Work")];
        app.update(Msg::Machines(vec![h1]));
        press(&mut app, KeyCode::Char('A'));
        assert!(!app.on_account());
        assert_eq!(press(&mut app, KeyCode::Char('l')), []);
        assert_eq!(
            app.notice.as_deref(),
            Some("a hub login signs in on the hub")
        );
    }

    #[test]
    fn an_endpoint_account_has_no_login_to_run_again() {
        let mut app = App::default();
        let mut h1 = machine("h1", "box", &[]);
        h1.accounts = vec![fake::endpoint_account(
            "claude-proxy",
            "Proxy",
            "http://127.0.0.1:8317",
        )];
        app.update(Msg::Machines(vec![h1]));
        press(&mut app, KeyCode::Char('A'));
        assert!(!app.on_account());
        assert_eq!(press(&mut app, KeyCode::Char('l')), []);
        assert_eq!(
            app.notice.as_deref(),
            Some("an endpoint account has no login")
        );
    }

    #[test]
    fn l_logs_the_selected_account_in_again() {
        let mut app = app();
        press(&mut app, KeyCode::Char('A'));
        press(&mut app, KeyCode::Char('j'));
        assert!(app.on_account());
        assert_eq!(
            press(&mut app, KeyCode::Char('l')),
            [Effect::AttachTerminal {
                host_id: HostId::new("h1"),
                target: Target::LogInAgain(AccountId::new("claude-work")),
            }]
        );
        assert!(app.account_screen.is_some());
        // A machine's row has no account to log in.
        press(&mut app, KeyCode::Char('g'));
        assert!(!app.on_account());
        assert_eq!(press(&mut app, KeyCode::Char('l')), []);
        assert_eq!(
            app.notice.as_deref(),
            Some("select an account to log in again")
        );
    }

    #[test]
    fn members_cannot_log_accounts_in_again() {
        let mut app = App::default();
        let mut member = machine("h1", "box", &[]);
        member.role = Some(herder_protocol::Role::Member);
        member.accounts = vec![fake::account("claude-main", "Main")];
        app.update(Msg::Machines(vec![member]));
        press(&mut app, KeyCode::Char('A'));
        assert_eq!(press(&mut app, KeyCode::Char('l')), []);
        assert_eq!(
            app.notice.as_deref(),
            Some("logging in again: terminals are owner-only")
        );
    }

    #[test]
    fn members_cannot_add_accounts_from_the_screen() {
        let mut app = App::default();
        let mut member = machine("h1", "box", &[]);
        member.role = Some(herder_protocol::Role::Member);
        app.update(Msg::Machines(vec![member]));
        press(&mut app, KeyCode::Char('A'));
        press(&mut app, KeyCode::Char('n'));
        assert_eq!(app.account_screen.as_ref().unwrap().adding, None);
        assert_eq!(
            app.notice.as_deref(),
            Some("adding accounts: terminals are owner-only")
        );
    }

    fn removing(app: &App) -> Option<Removing> {
        app.account_screen.as_ref().unwrap().removing.clone()
    }

    fn answer(app: &mut App, result: Result<herder_protocol::CommandResult, String>) {
        app.update(Msg::Sent {
            origin: Origin::RemoveAccount(HostId::new("h1")),
            result,
        });
    }

    #[test]
    fn d_removes_the_selected_account_after_asking() {
        let mut app = app();
        press(&mut app, KeyCode::Char('A'));
        press(&mut app, KeyCode::Char('j'));
        assert!(app.on_removable_account());
        // d only asks; n keeps the account.
        assert_eq!(press(&mut app, KeyCode::Char('d')), []);
        let asked = Removing {
            host_id: HostId::new("h1"),
            account_id: AccountId::new("claude-work"),
            sending: false,
        };
        assert_eq!(removing(&app), Some(asked.clone()));
        // Keys meant for the screen wait.
        assert_eq!(press(&mut app, KeyCode::Char('n')), []);
        assert_eq!(removing(&app), None);
        press(&mut app, KeyCode::Char('d'));
        assert_eq!(press(&mut app, KeyCode::Char('l')), []);
        assert_eq!(removing(&app), Some(asked));

        // y sends the removal, once.
        assert_eq!(
            press(&mut app, KeyCode::Char('y')),
            [Effect::Send {
                host_id: HostId::new("h1"),
                command: CommandBody::RemoveAccount {
                    account_id: AccountId::new("claude-work"),
                },
                origin: Origin::RemoveAccount(HostId::new("h1")),
            }]
        );
        assert!(removing(&app).unwrap().sending);
        assert_eq!(press(&mut app, KeyCode::Char('y')), []);

        // Removed: the dialog closes, the status line says so, and the machine's row takes
        // the selection.
        answer(&mut app, Ok(CommandResult::Applied));
        assert_eq!(removing(&app), None);
        assert_eq!(
            app.notice.as_deref(),
            Some("removed claude-work; its config dir stays on the machine")
        );
        assert_eq!(chosen(&app), Some(Pick::Machine(HostId::new("h1"))));
    }

    #[test]
    fn the_machines_refusal_to_remove_an_account_shows_in_the_status_line() {
        let mut app = app();
        press(&mut app, KeyCode::Char('A'));
        press(&mut app, KeyCode::Char('d'));
        assert_eq!(press(&mut app, KeyCode::Enter).len(), 1);
        let why = "1 unarchived session runs on account claude-main; archive it first: s1";
        answer(&mut app, Err(why.to_owned()));
        assert_eq!(removing(&app), None);
        assert_eq!(
            app.notice.as_deref(),
            Some(format!("removing claude-main: {why}").as_str())
        );
        // The account stays selected, to try again once its sessions are archived.
        assert_eq!(
            chosen(&app),
            Some(Pick::Account(
                HostId::new("h1"),
                AccountId::new("claude-main")
            ))
        );
    }

    #[test]
    fn only_an_owner_removes_an_account_and_never_a_hub_login() {
        // A machine's row has no account.
        let mut app = app();
        press(&mut app, KeyCode::Char('A'));
        press(&mut app, KeyCode::Char('g'));
        assert!(!app.on_removable_account());
        press(&mut app, KeyCode::Char('d'));
        assert_eq!(removing(&app), None);
        assert_eq!(app.notice.as_deref(), Some("select an account to remove"));

        let mut app = App::default();
        let mut h1 = machine("h1", "box", &[]);
        h1.accounts = vec![fake::hub_login_account("work", "claude-ada.json", "Work")];
        app.update(Msg::Machines(vec![h1]));
        press(&mut app, KeyCode::Char('A'));
        assert!(!app.on_removable_account());
        press(&mut app, KeyCode::Char('d'));
        assert_eq!(removing(&app), None);
        assert_eq!(
            app.notice.as_deref(),
            Some("a hub login is removed on the hub's Logins page")
        );

        let mut app = App::default();
        let mut member = machine("h1", "box", &[]);
        member.role = Some(herder_protocol::Role::Member);
        member.accounts = vec![fake::account("claude-main", "Main")];
        app.update(Msg::Machines(vec![member]));
        press(&mut app, KeyCode::Char('A'));
        assert!(!app.on_removable_account());
        press(&mut app, KeyCode::Char('d'));
        assert_eq!(removing(&app), None);
        assert_eq!(
            app.notice.as_deref(),
            Some("only the machine's owners remove accounts")
        );
    }

    #[test]
    fn windows_are_named_as_people_say_them() {
        assert_eq!(window_label("five_hour"), "Session");
        assert_eq!(window_label("seven_day"), "Weekly");
        assert_eq!(window_label("weekly"), "Weekly");
        assert_eq!(window_label("seven_day_fable"), "Weekly · Fable");
        assert_eq!(window_label("gpt-5.weekly"), "Weekly · gpt-5");
        assert_eq!(window_label("90_minute"), "90 minute");
    }

    #[test]
    fn reset_times_count_down() {
        assert_eq!(until(-5), "0m");
        assert_eq!(until(59 * 60 + 59), "59m");
        assert_eq!(until(2 * 3600 + 13 * 60 + 30), "2h 13m");
        assert_eq!(until(5 * 86400 + 3 * 3600 + 59 * 60), "5d 3h");
    }
}
