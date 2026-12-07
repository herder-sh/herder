//! The accounts view, in the main pane: each machine and its accounts, which ones sessions
//! fail over to, and how much of each usage window they used, with a bar and when it resets.
//!
//! ```text
//!  accounts                                              rotates on a limit only
//!
//!  ● box                                                          sessions pinned
//! ▶  claude-main  claude · fallback                                     3 sessions
//!      Session         ███████░░░░░░░░░░░░░  38%   resets in 2h 13m
//!      Weekly          ██░░░░░░░░░░░░░░░░░░  12%   resets in 5d 3h
//!    claude-proxy  claude
//!      endpoint  http://127.0.0.1:8317
//! ```
//!
//! An endpoint account shows its endpoint instead: it has no login, so no usage of its own.
//! An account on one of the hub's logins is marked `Hub · all machines` and shows the login's usage; its
//! name and fallback mark are the hub's, changed in the app's hub Logins tab.
//!
//! Removing an account asks first, in a dialog over the view.

use herder_client_core::{Machine, provider_hints};
use herder_protocol::{Account, AccountId, HostId, SessionStatus, Timestamp, UsageWindow};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::account_screen::{self, AccountScreen, Pick, Removing};
use crate::app::App;
use crate::mouse::{Click, Hits, List as Rows, Wheel};
use crate::removal::Removal;
use crate::ui::Tone;
use crate::ui::dialog::{Dialog, Size};
use crate::ui::hints::Hint;
use crate::ui::list::{ListView, Row};
use crate::ui::{GAP, Ui, badge, usage};

/// The widest a usage bar gets.
const BAR: u16 = 24;

/// The narrowest a usage bar gets beside its reset time; narrower, the reset goes under it.
const MIN_BAR: u16 = 8;

pub(super) fn draw(
    frame: &mut Frame,
    area: Rect,
    app: &App,
    screen: &AccountScreen,
    hits: &mut Hits,
) {
    let ui = app.ui();
    let compact = app.width < super::NARROW;
    super::clear(frame, area, ui);
    let picks = account_screen::rows(&app.machines);
    let area = super::heading(
        frame,
        area,
        ui,
        "accounts",
        &count(app, &picks),
        "",
        compact,
    );

    let selected = screen.selected(&picks);
    // Past the pointer and the body's indent, and the right inset.
    let width = area.width.saturating_sub(5);
    let now = app.now();
    // Every window's label and reset take the widest one's room, so the bars line up.
    let windows = app
        .machines
        .iter()
        .flat_map(|machine| &machine.accounts)
        .flat_map(|account| &account.usage);
    let columns = Columns {
        label: windows
            .clone()
            .map(|usage| crate::ui::width(&account_screen::window_label(&usage.window)))
            .max()
            .unwrap_or(0),
        resets: windows
            .filter_map(|usage| usage.resets_at)
            .map(|at| crate::ui::width(&resets(at, now, compact)))
            .max()
            .unwrap_or(0),
        compact,
        now,
        chip: picks
            .iter()
            .filter_map(|pick| match pick {
                Pick::Account(host_id, account_id) => {
                    let machine = app.machines.iter().find(|m| m.host_id == *host_id)?;
                    let account = machine
                        .accounts
                        .iter()
                        .find(|a| a.account_id == *account_id)?;
                    scope(app, machine, account).map(|tag| crate::ui::width(&tag) + 2)
                }
                Pick::Machine(_) => None,
            })
            .max()
            .unwrap_or(0),
        count: picks
            .iter()
            .filter_map(|pick| match pick {
                Pick::Account(host_id, account_id) => {
                    Some(crate::ui::width(&sessions_label(app, host_id, account_id)))
                }
                Pick::Machine(_) => None,
            })
            .max()
            .unwrap_or(0),
    };
    let mut rows = Vec::new();
    // The pick of each row; gaps have none.
    let mut of_row = Vec::new();
    let mut selected_row = None;
    let mut hinted: Option<HostId> = None;
    for (at, pick) in picks.iter().enumerate() {
        let Some(machine) = app.machines.iter().find(|m| m.host_id == *pick.host_id()) else {
            continue;
        };
        if matches!(pick, Pick::Machine(_))
            && let Some(host_id) = hinted.take()
            && let Some(previous) = app.machines.iter().find(|m| m.host_id == host_id)
        {
            push_hints(ui, previous, &app.machines, &mut rows, &mut of_row);
        }
        let hub_login = match pick {
            Pick::Account(_, account_id) => machine
                .accounts
                .iter()
                .any(|a| a.account_id == *account_id && a.hub_login.is_some()),
            Pick::Machine(_) => false,
        };
        if hub_login && rows.is_empty() {
            // The hub's logins, once: they reach every machine on the hub.
            // Its words line up with the machines' names, past their connection dot.
            let mut title = vec![Span::raw("  ")];
            title.extend(ui.joined([
                Span::styled("Hub", ui.strong()),
                Span::styled("all machines", ui.secondary()),
            ]));
            rows.push(Row::item(Line::from(title)));
            of_row.push(None);
        }
        let row = match pick {
            Pick::Machine(_) => {
                if !rows.is_empty() {
                    rows.push(Row::Gap);
                    of_row.push(None);
                }
                hinted = Some(machine.host_id.clone());
                machine_row(ui, machine)
            }
            Pick::Account(_, account_id) => {
                let Some(account) = machine
                    .accounts
                    .iter()
                    .find(|account| account.account_id == *account_id)
                else {
                    continue;
                };
                let selected = selected == Some(at);
                account_row(app, ui, machine, account, width, columns, selected)
            }
        };
        if selected == Some(at) {
            selected_row = Some(rows.len());
        }
        rows.push(row);
        of_row.push(Some(at));
    }
    if let Some(host_id) = hinted
        && let Some(previous) = app.machines.iter().find(|m| m.host_id == host_id)
    {
        push_hints(ui, previous, &app.machines, &mut rows, &mut of_row);
    }

    let total = u16::try_from(rows.iter().map(Row::height).sum::<usize>()).unwrap_or(u16::MAX);
    let list = Rect {
        height: total.min(area.height),
        ..area
    };
    let mut offset = 0;
    let placed = ListView::new(ui, rows)
        .select(selected_row)
        .focused(screen.adding.is_none() && screen.removing.is_none())
        .render(list, frame.buffer_mut(), &mut offset);
    if screen.adding.is_none() && screen.removing.is_none() {
        hits.wheel(area, Wheel::Keys);
        for (row, rect) in placed {
            if let Some(Some(at)) = of_row.get(row) {
                hits.click(rect, Click::Row(Rows::Accounts, *at));
            }
        }
    }
    if let Some(adding) = &screen.adding {
        super::machines::account_dialog(frame, area, app, adding);
    }
    if let Some(removing) = &screen.removing {
        remove_dialog(frame, area, app, removing, hits);
    }
}

/// Asks before removing an account: what stops it, and what stays on the machine.
fn remove_dialog(frame: &mut Frame, area: Rect, app: &App, removing: &Removing, hits: &mut Hits) {
    let ui = app.ui();
    let machine = app
        .machines
        .iter()
        .find(|machine| machine.host_id == removing.host_id)
        .map_or_else(
            || removing.host_id.to_string(),
            |machine| machine.name.clone(),
        );
    let removal = account_screen::find(&app.machines, &removing.host_id, &removing.account_id)
        .map(|account| Removal::account(account, &machine));
    let width = usize::from(
        Size::Medium
            .width()
            .min(area.width)
            .saturating_sub(2 + 2 * crate::ui::dialog::PAD_X),
    )
    .max(8);
    let wrapped = |text: &str, style: Style| -> Vec<Line<'static>> {
        textwrap::wrap(text, width)
            .into_iter()
            .map(|line| Line::styled(line.into_owned(), style))
            .collect()
    };
    let (question, scope, consequence, action) = match &removal {
        Some(removal) => (
            removal.question.clone(),
            removal.scope.clone(),
            removal.consequence.clone(),
            removal.action.clone(),
        ),
        // Gone from the list while asked: its id is all there is to name it by.
        None => (
            format!("Remove {} from {machine}?", removing.account_id),
            format!("Only from {machine}."),
            String::new(),
            format!("remove from {machine}"),
        ),
    };
    let mut lines = wrapped(&question, ui.tone(Tone::Warning));
    lines.push(Line::default());
    lines.extend(wrapped(&scope, ui.text()));
    lines.extend(wrapped(&consequence, ui.muted()));
    if removing.sending {
        lines.push(Line::default());
        lines.push(Line::styled(
            format!("Removing{}", ui.glyphs.ellipsis),
            ui.muted(),
        ));
    }
    let hints = [Hint::new("y", action), Hint::new("n", "keep")];
    let narrow = area.width < super::NARROW;
    let height = u16::try_from(lines.len()).unwrap_or(u16::MAX);
    let areas = Dialog::new(ui, "remove account", Size::Medium)
        .hints(if narrow || removing.sending {
            &[]
        } else {
            &hints
        })
        .render(area, height, frame.buffer_mut());
    super::palette::dialog_taps(hits, area, &areas);
    frame.render_widget(Paragraph::new(lines), areas.body);
}

/// A machine: its connection and name, whether it pins sessions to their account, and why it
/// is not connected.
fn machine_row(ui: Ui, machine: &Machine) -> Row<'static> {
    let (mark, color) = super::add_machine::connection_mark(ui, machine);
    let left = Line::from(vec![
        Span::styled(mark, ratatui::style::Style::new().fg(color)),
        Span::raw(" "),
        Span::styled(machine.name.clone(), ui.strong()),
    ]);
    let mut right = Vec::new();
    if let herder_client_core::ConnectionState::Disconnected { error } = &machine.connection {
        right.push(Span::styled(error.clone(), ui.muted()));
    }
    if machine.failover.pin {
        right.push(Span::styled("sessions pinned", ui.muted()));
    }
    let mut row = Row::item(left).right(Line::from(ui.joined(right)));
    // A machine on a hub has the hub's logins, listed above, even with none of its own.
    if machine.accounts.is_empty() {
        row = row.body(vec![Line::styled("no accounts: n adds one", ui.muted())]);
    } else if machine
        .accounts
        .iter()
        .all(|account| account.hub_login.is_some())
    {
        row = row.body(vec![Line::styled("no accounts of its own", ui.muted())]);
    }
    row
}

/// How many sessions use an account, as `3 sessions`; empty for none. A hub login's are
/// counted on every machine, as it reaches them all.
fn sessions_label(app: &App, host_id: &HostId, account_id: &AccountId) -> String {
    let hub_login = account_screen::find(&app.machines, host_id, account_id)
        .is_some_and(|account| account.hub_login.is_some());
    let n = app
        .sessions
        .iter()
        .filter(|(key, session)| {
            (hub_login || key.host_id == *host_id)
                && session.account_id.as_ref() == Some(account_id)
                && session.status != SessionStatus::Archived
        })
        .count();
    match n {
        0 => String::new(),
        1 => "1 session".to_owned(),
        n => format!("{n} sessions"),
    }
}

/// Where a machine's own login lives, as the apps' scope tag says it, when that tells it apart
/// from another account with its provider and email: the machine's name. A hub's logins need
/// none: their group says where they are.
fn scope(app: &App, machine: &Machine, account: &Account) -> Option<String> {
    if account.hub_login.is_some() {
        return None;
    }
    let email = account.email.as_ref()?;
    let alike = app
        .machines
        .iter()
        .flat_map(|machine| &machine.accounts)
        .filter(|other| other.provider == account.provider && other.email.as_ref() == Some(email))
        .count();
    (alike > 1).then(|| machine.name.clone())
}

/// The heading's status: how many accounts there are, and how many need signing in again.
fn count(app: &App, picks: &[Pick]) -> String {
    // The rows count each hub login once, however many machines list it.
    let accounts: Vec<&Account> = picks
        .iter()
        .filter_map(|pick| match pick {
            Pick::Account(host_id, account_id) => {
                account_screen::find(&app.machines, host_id, account_id)
            }
            Pick::Machine(_) => None,
        })
        .collect();
    let total = accounts.len();
    let signed_out = accounts
        .iter()
        .filter(|account| account.needs_login.is_some())
        .count();
    let mut text = format!("{total} account{}", if total == 1 { "" } else { "s" });
    if signed_out > 0 {
        text.push_str(&format!(" · {signed_out} to sign in again"));
    }
    text
}

/// The columns the rows share, whether they are drawn on a phone, and when.
#[derive(Clone, Copy)]
struct Columns {
    label: usize,
    resets: usize,
    compact: bool,
    /// The widest scope chip, with its padding: the chips start in one column.
    chip: usize,
    /// The widest session count.
    count: usize,
    /// When the screen is drawn, for the reset times.
    now: Timestamp,
}

fn account_row(
    app: &App,
    ui: Ui,
    machine: &Machine,
    account: &Account,
    width: u16,
    columns: Columns,
    selected: bool,
) -> Row<'static> {
    let mut facts = vec![Span::styled(
        account.provider.as_str().to_owned(),
        ui.muted(),
    )];
    if account.label != account.account_id.as_str() && !columns.compact {
        facts.push(Span::styled(account.account_id.to_string(), ui.muted()));
    }
    let mut left = vec![
        Span::raw("  "),
        Span::styled(account.label.clone(), ui.text()),
        Span::raw(" ".repeat(GAP)),
    ];
    left.extend(ui.joined(facts));
    // Quiet badges, as the apps': used last, and where the account lives.
    if account.fallback {
        left.push(Span::raw(" ".repeat(GAP)));
        left.push(badge::subtle(ui, "fallback", ui.theme.text_secondary));
    }
    // At the right, in two aligned columns: the scope chip, which a long label is cut to make
    // room for so it always shows, and the session count. On the selected row the chip takes
    // the screen's background, so it stays a chip on the highlight.
    let mut right = Vec::new();
    if columns.chip > 0 {
        let chip = scope(app, machine, account).map(|tag| {
            let chip = badge::subtle(ui, &tag, ui.theme.text_secondary);
            if selected {
                chip.patch_style(ratatui::style::Style::new().bg(ui.theme.background))
            } else {
                chip
            }
        });
        let used = chip.as_ref().map_or(0, Span::width);
        right.extend(chip);
        right.push(Span::raw(" ".repeat(columns.chip - used)));
    }
    if columns.count > 0 {
        let count = sessions_label(app, &machine.host_id, &account.account_id);
        if !right.is_empty() {
            right.push(Span::raw(" ".repeat(GAP)));
        }
        right.push(Span::raw(
            " ".repeat(columns.count - crate::ui::width(&count)),
        ));
        right.push(Span::styled(count, ui.muted()));
    }
    let mut body = Vec::new();
    let hub_login = account.hub_login.is_some();
    // A login that has reported no usage yet shows none: no line says so.
    if !hub_login && let Some(endpoint) = &account.endpoint {
        // An endpoint account has no login, so no usage windows: the server behind it
        // holds the provider's limits.
        body.push(Line::from(vec![
            Span::styled("  endpoint  ", ui.muted()),
            Span::styled(endpoint.clone(), ui.text()),
        ]));
        if account.key_secret.is_some() {
            body.push(Line::styled("  key from the hub", ui.muted()));
        }
    }
    if hub_login || account.endpoint.is_none() {
        for window in &account.usage {
            body.extend(window_lines(ui, window, columns, width, columns.now));
        }
    }
    Row::item(Line::from(left))
        .right(Line::from(right))
        .body(body)
}

/// When a window resets, from `now`: `resets in 2h 13m`, or on a phone `2h 13m`.
fn resets(at: Timestamp, now: Timestamp, compact: bool) -> String {
    let until = account_screen::until(at.duration_since(now).as_secs());
    if compact {
        until
    } else {
        format!("resets in {until}")
    }
}

/// A usage window: its name, a bar with the share used, and when it resets; the reset on a
/// line of its own when a bar beside it would be too short.
fn window_lines(
    ui: Ui,
    window: &UsageWindow,
    columns: Columns,
    width: u16,
    now: Timestamp,
) -> Vec<Line<'static>> {
    let label = account_screen::window_label(&window.window);
    let label_width = columns.label;
    // Clamped to 0..=100 first, so the cast cannot wrap.
    let percent = window.used_percent.clamp(0.0, 100.0).round() as u8;
    let resets = window.resets_at.map(|at| resets(at, now, columns.compact));
    let label_span = Span::styled(format!("  {label:<label_width$}  "), ui.muted());
    // The indent and gap round the label, and the share after the bar.
    let fixed = u16::try_from(2 + label_width + 2 + 5).unwrap_or(u16::MAX);
    let resets_width = u16::try_from(GAP + columns.resets).unwrap_or(u16::MAX);
    let beside = width.saturating_sub(fixed + resets_width);
    let mut first = vec![label_span];
    if beside >= MIN_BAR {
        first.extend(usage::bar(ui, percent, beside.min(BAR)).spans);
        if let Some(resets) = resets {
            first.push(Span::styled(
                format!("{}{resets}", " ".repeat(GAP)),
                ui.muted(),
            ));
        }
        return vec![Line::from(first)];
    }
    let bar = width.saturating_sub(fixed).clamp(1, BAR);
    first.extend(usage::bar(ui, percent, bar).spans);
    let mut lines = vec![Line::from(first)];
    if let Some(resets) = resets {
        lines.push(Line::styled(
            format!("  {:<label_width$}  {resets}", ""),
            ui.muted(),
        ));
    }
    lines
}

fn push_hints(
    ui: Ui,
    machine: &Machine,
    machines: &[Machine],
    rows: &mut Vec<Row<'static>>,
    of_row: &mut Vec<Option<usize>>,
) {
    for hint in provider_hints(machine, machines) {
        rows.push(Row::item(Line::styled(hint.text(), ui.muted())));
        of_row.push(None);
    }
}
