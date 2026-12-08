//! Drawing: one module per area of the screen, each a `draw` function over the app state.
//!
//! [`draw`] lays the frame out, as Herdr's, and hands each area to its module. Views read the
//! app and write back only what layout decides, such as how many transcript lines fit.
//!
//! ```text
//!  herder         inbox 2 «│  chat   tasks 2   prs 1          claude-main · opus · ask │ api
//!                          │                                                          │ ...
//!  projects   (sidebar)    │  (main pane: the open session's tab, or a view)          │ (details,
//!  ...                     │                                                          │  ≥ 120)
//! ─────────────────────────┴──────────────────────────────────────────────────────────┴────────
//!  PROMPT  enter send  esc navigate  ctrl+x leader                            ● box  ● m2
//! ```
//!
//! - From 65 columns: the sidebar ([`sessions`]), the main pane, and from
//!   [`crate::nav::WIDE`] columns the details panel ([`details`]); the mode bar
//!   ([`status`]) at the bottom.
//! - At 64 columns or fewer ([`NARROW`]), as on a phone, Herdr's mobile layout: a two-row
//!   header with the `switch` button ([`phone`]), one pane full width (the switcher, or what
//!   it opened), and a bar of buttons ([`touch`]) as the last row.
//!
//! Each view records where its taps and swipes land ([`crate::mouse::Hits`]) as it draws;
//! dialogs cover what they hide.
//!
//! The last column stays blank: a terminal that has just written there may wrap at the next
//! character or not, and a phone SSH app over mosh does not always agree with mosh, which
//! shifts the rows below. With the ASCII glyph set the finished frame goes through
//! [`crate::ui::glyphs::fold`].

mod accounts;
mod add_machine;
mod backup;
mod board;
mod composer;
mod details;
mod fork;
mod help;
mod hub_usage;
mod inbox;
mod machines;
mod markdown;
mod new_session;
mod pairing;
mod palette;
mod phone;
mod projects;
mod prs;
mod remote_access;
mod resources;
mod secrets;
mod sessions;
mod status;
mod supply;
mod switch;
mod table;
mod tabs;
mod terminals;
mod tools;
mod touch;
mod transcript;
mod web_artifacts;

pub(crate) use transcript::Cache as TranscriptCache;
pub(crate) use transcript::{Join, Row as TranscriptRow};

use ratatui::backend::Backend;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use ratatui::{Frame, Terminal};

use crate::app::{App, Focus};
use crate::mouse::{Click, Hits};
use crate::nav::{self, Tab};
use crate::ui::Tone;
use crate::ui::glyphs::{self, Glyphs};

/// Screens drawn narrower than this show one pane at a time: 64 columns or fewer, as Herdr's
/// mobile layout, since the last column stays blank.
pub const NARROW: u16 = 64;

/// How [`paint`] puts a frame on the terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paint {
    /// Only the cells that changed since the last frame: what nearly every frame is.
    Diff,
    /// Onto a cleared screen, with nothing assumed of the last frame: after a resize or when
    /// the terminal comes back to the front.
    Full,
    /// Every cell written again over what is shown, without a clear: for a terminal that may
    /// have lost track of the screen, as a phone app over mosh, nothing ever blanks.
    Resync,
}

/// Draws the screen as `how` says: [`render`], then [`write`] if anything changed.
///
/// While resizing, the terminal may reflow or scroll what it shows, and a resize that ends at
/// the size of the last draw, as a phone keyboard opening and closing between two draws, does
/// not set off ratatui's own clear. Either leaves stale rows a diff against the last frame
/// never touches, so every resize repaints every cell ([`Paint::Full`]). So does the first
/// frame, over what the shell left on a terminal without an alternate screen, as under mosh.
#[cfg(test)]
pub fn paint<B: Backend>(
    terminal: &mut Terminal<B>,
    app: &mut App,
    how: Paint,
    last: &mut Buffer,
) -> Result<bool, B::Error> {
    if !render(terminal, app, how, last)? {
        return Ok(false);
    }
    write(terminal, how, last)?;
    Ok(true)
}

/// Draws the frame into `terminal`'s buffer; returns whether it has anything to write. A
/// [`Paint::Diff`] that comes out the same as `last`, the frame last written, has nothing:
/// the buffer is reset and the terminal gets not a byte.
pub fn render<B: Backend>(
    terminal: &mut Terminal<B>,
    app: &mut App,
    how: Paint,
    last: &Buffer,
) -> Result<bool, B::Error> {
    if how == Paint::Full {
        let size = terminal.size()?;
        terminal.resize(Rect::new(0, 0, size.width, size.height))?;
    } else {
        terminal.autoresize()?;
    }
    let mut frame = terminal.get_frame();
    draw(&mut frame, app);
    if how == Paint::Diff && terminal.current_buffer_mut() == last {
        terminal.current_buffer_mut().reset();
        return Ok(false);
    }
    Ok(true)
}

/// Writes the frame [`render`] drew: the cells that changed, or with [`Paint::Resync`] every
/// cell; keeps it in `last`.
pub fn write<B: Backend>(
    terminal: &mut Terminal<B>,
    how: Paint,
    last: &mut Buffer,
) -> Result<(), B::Error> {
    let frame = terminal.apply_buffer()?;
    last.clone_from(frame.buffer);
    if how == Paint::Resync {
        let width = last.area.width.max(1);
        let cells = last.content.iter().enumerate().map(|(at, cell)| {
            let at = u16::try_from(at).unwrap_or(u16::MAX);
            (at % width, at / width, cell)
        });
        terminal.backend_mut().draw(cells)?;
        terminal.backend_mut().flush()?;
    }
    Ok(())
}

/// Draws the whole screen.
pub fn draw(frame: &mut Frame, app: &mut App) {
    let mut hits = Hits::default();
    let screen = frame.area();
    let area = Rect {
        width: screen.width.saturating_sub(1),
        ..screen
    };
    let narrow = area.width < NARROW;
    app.width = area.width;
    frame.render_widget(Block::new().style(app.ui().base()), screen);
    // The header's and the bar's taps, which stay over the dialogs.
    let mut touch = Hits::default();
    // Dialogs go over the body; the accounts and the fleet, views, over the main pane.
    let (body, main) = if narrow {
        let body = phone_frame(frame, area, app, &mut hits, &mut touch);
        (body, body)
    } else {
        desktop_frame(frame, area, app, &mut hits, &mut touch)
    };
    // A dialog takes taps for itself and what it hides; the header and the bar stay.
    if app.dialog_open() {
        hits.cover(area);
    }
    if let Some(screen) = &app.account_screen {
        accounts::draw(frame, main, app, screen, &mut hits);
    }
    switch::draw(frame, body, app, &mut hits);
    fork::draw(frame, body, app, &mut hits);
    supply::draw(frame, body, app, &mut hits);
    if let Some(panel) = &app.machine_panel {
        machines::draw(frame, main, app, panel, &mut hits);
    }
    terminals::draw(frame, body, app, &mut hits);
    new_session::draw(frame, area, app, &mut hits);
    palette::draw(frame, area, app, &mut hits);
    if app.help {
        help::draw(frame, area, app, &mut hits);
    }
    prs::prompt(frame, area, app);
    status::leader_popup(frame, body, app);
    hits.append(touch);
    app.hits = hits;
    if Glyphs::for_width(app.glyphs, area.width) == Glyphs::Ascii {
        glyphs::fold(frame.buffer_mut());
    }
}

/// The desktop frame: the sidebar, the main pane and on a wide screen the details panel, a
/// rule, and the mode bar. Returns the body, where dialogs go, and the main pane.
fn desktop_frame(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    hits: &mut Hits,
    touch: &mut Hits,
) -> (Rect, Rect) {
    let [body, rule, bar] = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(area);
    // No button bar: Tab moves between panes.
    if !app.bar.is_empty() {
        app.bar.clear();
        app.bar_focus = None;
    }
    if !palette::quit_hint(frame, bar, app) {
        status::draw(frame, bar, app, touch);
    }
    if app.machines.is_empty() {
        pairing::draw(frame, body, app.ui());
        rule_with_joints(frame, rule, &[], app.ui());
        return (body, body);
    }
    let sidebar = if app.layout.collapsed {
        nav::STRIP
    } else {
        app.layout.sidebar.min(body.width / 2)
    };
    let [side, side_edge, rest] = Layout::horizontal([
        Constraint::Length(sidebar.saturating_sub(1)),
        Constraint::Length(1),
        Constraint::Fill(1),
    ])
    .areas(body);
    // Counting the last column, which stays blank.
    let wide = area.width + 1 >= nav::WIDE;
    // On a wide screen the details sit beside the main pane unless toggled away; on a
    // narrower one, `ctrl+x d` lays them over it.
    let details = app.open.is_some() && wide != app.layout.details;
    let (main, details_area) = if details && wide {
        let [main, panel] =
            Layout::horizontal([Constraint::Fill(1), Constraint::Length(nav::DETAILS)]).areas(rest);
        (main, Some(panel))
    } else {
        (rest, None)
    };
    sessions::draw(frame, side, app, hits);
    edge(frame, side_edge, app.ui());
    let mut joints = vec![side_edge.x];
    if !app.layout.collapsed {
        hits.click(side_edge, Click::Resize);
    }
    main_pane(frame, inset(main), app, false, details, hits);
    if let Some(panel) = details_area {
        details::draw(frame, panel, app, false);
        joints.push(panel.x);
    } else if details {
        let width = nav::DETAILS.min(main.width);
        let panel = Rect {
            x: main.right() - width,
            width,
            ..main
        };
        details::draw(frame, panel, app, true);
        joints.push(panel.x);
    }
    rule_with_joints(frame, rule, &joints, app.ui());
    (body, inset(main))
}

/// The rule over the bar, joining the separators above it at `joints`.
fn rule_with_joints(frame: &mut Frame, rule: Rect, joints: &[u16], ui: crate::ui::Ui) {
    let buf = frame.buffer_mut();
    for x in rule.left()..rule.right() {
        let symbol = if joints.contains(&x) { "┴" } else { "─" };
        if let Some(cell) = buf.cell_mut((x, rule.y)) {
            cell.set_symbol(symbol).set_fg(ui.theme.border);
        }
    }
}

/// The phone frame: the two-row header and its rule, one pane full width, a notice, and the
/// button bar. Returns the body, where dialogs go.
fn phone_frame(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    hits: &mut Hits,
    touch: &mut Hits,
) -> Rect {
    let [header, rule, body, notice, bar] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(u16::from(app.notice.is_some())),
        Constraint::Length(1),
    ])
    .areas(area);
    // The bar's buttons, then the header's switch, which Shift-Tab reaches first.
    let mut clicks = touch::clicks(app);
    let switch = phone::has_switch(app);
    if switch {
        clicks.push(Click::Act(crate::action::Action::GoTo));
    }
    // Tab's focus stays on a button only while the bar stays the same.
    if clicks != app.bar {
        app.bar = clicks;
        app.bar_focus = None;
    }
    let switch_focused = switch && app.bar_focus == Some(app.bar.len() - 1);
    // Lined in Unicode; in ASCII the header is a panel over a blank row.
    let lined = app.ui().glyphs == Glyphs::Unicode.set();
    if !lined {
        crate::ui::fill(frame.buffer_mut(), header, app.ui().panel());
    }
    phone::header(frame, header, app, switch_focused, touch);
    if lined {
        let border = Style::new().fg(app.theme.border);
        frame.render_widget(
            Span::styled("─".repeat(usize::from(rule.width)), border),
            rule,
        );
    }
    if app.machines.is_empty() {
        pairing::draw(frame, body, app.ui());
    } else if app.focus == Focus::Sessions {
        sessions::switcher(frame, body, app, hits);
    } else {
        main_pane(frame, body, app, true, false, hits);
    }
    let ui = app.ui();
    if let Some(text) = &app.notice {
        let line = Line::styled(text.clone(), ui.tone(Tone::Warning));
        frame.render_widget(
            crate::ui::fit(line, usize::from(notice.width.saturating_sub(2)), ui.glyphs),
            Rect {
                x: notice.x + 1,
                width: notice.width.saturating_sub(2),
                ..notice
            },
        );
    }
    if !palette::quit_hint(frame, bar, app) {
        touch::bar(frame, bar, app, touch);
    }
    body
}

/// The main pane: every session's PRs, the inbox, the board, or the open session's tab under the tab
/// row; `compact` on a phone, which has no tabs. `details` says whether the details panel
/// shows the session's resources, so the chat need not.
fn main_pane(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    compact: bool,
    details: bool,
    hits: &mut Hits,
) {
    if app.focus == Focus::AllPrs {
        prs::all(frame, area, app, compact, hits);
        return;
    }
    if app.focus == Focus::Inbox {
        inbox::draw(frame, area, app, compact, hits);
        return;
    }
    if app.focus == Focus::Board {
        board::draw(frame, area, app, compact, hits);
        return;
    }
    if app.open_session().is_none() {
        empty(frame, area, app);
        return;
    }
    // Under 20 rows the tab row goes; `p` and `t` still reach the tabs.
    let area = if compact || area.height < 20 {
        area
    } else {
        let [tab_row, _, rest] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Fill(1),
        ])
        .areas(area);
        tabs::row(frame, tab_row, app, hits);
        rest
    };
    match app.tab() {
        Tab::Tasks => tabs::tasks(frame, area, app, hits),
        // Compact rows where the full ones would cut the titles.
        Tab::Prs => prs::strip(frame, area, app, compact || area.width < 80, hits),
        Tab::Chat | Tab::Term => chat(frame, area, app, compact, details, hits),
    }
}

/// The chat tab: the transcript, the controls under it, and the session's resources over it
/// while the details panel does not show them.
fn chat(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    compact: bool,
    details: bool,
    hits: &mut Hits,
) {
    let (area, controls) = composer::split(area, app, compact, frame.area().height);
    let usage = if details {
        0
    } else {
        resources::strip_height(app, compact)
    };
    let [usage_area, area] =
        Layout::vertical([Constraint::Length(usage), Constraint::Fill(1)]).areas(area);
    resources::strip(frame, usage_area, app, compact);
    transcript::draw(frame, area, app, hits);
    if let Some((controls, heights)) = controls {
        composer::draw(frame, controls, heights, app, compact, hits);
    }
}

/// The main pane with no session open: what to do next.
fn empty(frame: &mut Frame, area: Rect, app: &App) {
    let ui = app.ui();
    let key = |key: &'static str, what: &'static str| {
        Line::from(vec![
            Span::styled(format!("{key:>7}"), ui.strong()),
            Span::styled(format!("  {what}"), ui.muted()),
        ])
    };
    let lines = vec![
        Line::styled("No session open", ui.strong()),
        Line::default(),
        key("enter", "open the selected session"),
        key("n", "start a new session"),
        key("I", "inbox: what waits on you"),
        key("ctrl+x", "leader: every view, from anywhere"),
        key("?", "every key"),
    ];
    let width = 44.min(area.width);
    let height = u16::try_from(lines.len()).unwrap_or(0);
    frame.render_widget(Paragraph::new(lines), centered(area, width, height));
}

/// `area` one column in on either side.
fn inset(area: Rect) -> Rect {
    Rect {
        x: area.x + crate::ui::INSET,
        width: area.width.saturating_sub(2 * crate::ui::INSET),
        ..area
    }
}

/// A vertical separator down `area`'s first column.
fn edge(frame: &mut Frame, area: Rect, ui: crate::ui::Ui) {
    let buf = frame.buffer_mut();
    for y in area.top()..area.bottom() {
        if let Some(cell) = buf.cell_mut((area.x, y)) {
            cell.set_symbol("│").set_fg(ui.theme.border);
        }
    }
}

/// A main-pane view's heading, as the session's tab row sits: `title` bold and `meta` muted
/// at the left, `right` muted at the right end, then a blank row. Returns the area under it.
/// On a phone (`compact`) the header names the view, so the view starts at the top.
fn heading(
    frame: &mut Frame,
    area: Rect,
    ui: crate::ui::Ui,
    title: &str,
    meta: &str,
    right: &str,
    compact: bool,
) -> Rect {
    if compact || area.height < 3 {
        return area;
    }
    let mut left = vec![Span::styled(title.to_owned(), ui.strong())];
    if !meta.is_empty() {
        left.push(Span::styled(ui.glyphs.separator, ui.muted()));
        left.push(Span::styled(meta.to_owned(), ui.muted()));
    }
    let line = crate::ui::spread(
        Line::from(left),
        Line::from(Span::styled(right.to_owned(), ui.muted())),
        usize::from(area.width),
        ui.glyphs,
    );
    frame.render_widget(line, Rect { height: 1, ..area });
    Rect {
        y: area.y + 2,
        height: area.height - 2,
        ..area
    }
}

/// A failure as the design draws one: the error marker, then the message muted, wrapped
/// `width` wide under itself.
fn failure(ui: crate::ui::Ui, text: &str, width: usize) -> Vec<Line<'static>> {
    let options = textwrap::Options::new(width.max(8))
        .initial_indent("  ")
        .subsequent_indent("  ");
    textwrap::wrap(text, options)
        .into_iter()
        .enumerate()
        .map(|(at, line)| {
            let marker = if at == 0 { ui.glyphs.check_fail } else { " " };
            Line::from(vec![
                Span::styled(marker, ui.failure()),
                Span::styled(line.get(1..).unwrap_or_default().to_owned(), ui.muted()),
            ])
        })
        .collect()
}

/// What an empty view says, muted and centred in `area`.
fn nothing(frame: &mut Frame, area: Rect, ui: crate::ui::Ui, text: &str) {
    let line = Line::styled(text.to_owned(), ui.muted()).centered();
    frame.render_widget(line, centered(area, area.width, 1));
}

/// Clears `area` to the screen's background, for a view drawn over the main pane.
fn clear(frame: &mut Frame, area: Rect, ui: crate::ui::Ui) {
    frame.render_widget(ratatui::widgets::Clear, area);
    crate::ui::fill(frame.buffer_mut(), area, ui.base());
}

/// A pane's block: lined with the Unicode glyph set; with the ASCII set a panel without
/// lines, as OpenCode's, since some phone fonts draw box drawing two columns wide.
fn pane(app: &App) -> Block<'static> {
    if app.ui().glyphs == Glyphs::Unicode.set() {
        Block::bordered()
    } else {
        Block::new().padding(ratatui::widgets::Padding::horizontal(1))
    }
}

/// A `width` by `height` rect centred in `area`, clipped to it.
fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let [area] = Layout::horizontal([Constraint::Length(width)])
        .flex(Flex::Center)
        .areas(area);
    let [area] = Layout::vertical([Constraint::Length(height)])
        .flex(Flex::Center)
        .areas(area);
    area
}

#[cfg(test)]
mod screenshots;
#[cfg(test)]
mod tests;
