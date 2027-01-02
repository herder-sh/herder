//! Usage bars: how full an account's window is, coloured by how close to its limit
//! ([`super::theme::Theme::usage`]).
//!
//! The bar is a thin line, `━` in the usage colour on a `━` track in the faintest border
//! colour (`#-` in ASCII), so bars on rows one under another stay apart: a solid block of
//! background colour would merge with the next row's into stair-steps.
//!
//! ```text
//! ━━━━━━━━━━━━━━━━━━━━  38% used
//! ```
//!
//! A full window is a wait, not a failure: its bar takes the same neutral fill.

use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

use super::Ui;

/// Columns the share after a bar takes: ` 100% used`.
pub const SHARE: u16 = 10;

/// A bar `width` cells long, `percent` full, then the share used, its number right-aligned.
pub fn bar(ui: Ui, percent: u8, width: u16) -> Line<'static> {
    let percent = percent.min(100);
    let cells = usize::from(width);
    let color = ui.theme.usage(percent);
    let track = if ui.theme.border_subtle == Color::Reset {
        ui.theme.border
    } else {
        ui.theme.border_subtle
    };
    // Whole cells, and any use at all shows, in a bar with room for it.
    let full = (cells * usize::from(percent) + 50) / 100;
    let full = if percent > 0 {
        full.max(1).min(cells)
    } else {
        0
    };
    Line::from(vec![
        Span::styled(ui.glyphs.usage_full.repeat(full), Style::new().fg(color)),
        Span::styled(
            ui.glyphs.usage_empty.repeat(cells - full),
            Style::new().fg(track),
        ),
        Span::styled(format!(" {percent:>3}% used"), Style::new().fg(color)),
    ])
}

#[cfg(test)]
mod tests {
    use super::super::glyphs::Glyphs;
    use super::super::snapshot;
    use super::super::theme::Theme;
    use super::*;

    #[test]
    fn usage_bars() {
        snapshot::each("usage", |variant| {
            let ui = variant.ui();
            let row = |label: &str, percent| {
                let mut line = bar(ui, percent, 20);
                line.spans
                    .insert(0, Span::styled(format!(" {label:<7} "), ui.muted()));
                line
            };
            snapshot::lines(
                variant,
                39,
                vec![
                    row("Session", 38),
                    row("Weekly", 74),
                    row("Daily", 100),
                    row("Idle", 0),
                ],
            )
        });
        let variant = snapshot::variants().remove(0);
        let ui = variant.ui();
        assert_eq!(super::super::line_width(&bar(ui, 100, 10)), 20);
        // Any use shows: a cell of fill.
        assert_eq!(bar(ui, 1, 10).spans[0].content, "━");
        assert_eq!(bar(ui, 50, 10).spans[0].content, "━━━━━");
        // No room for a bar: only the percentage.
        assert_eq!(super::super::line_width(&bar(ui, 1, 0)), 10);
        // One row each: no block glyph that fills its cell to the next row's.
        assert!(
            !bar(ui, 50, 10)
                .spans
                .iter()
                .any(|s| s.content.contains('█'))
        );
        assert_eq!(
            bar(Ui::new(&Theme::ansi(), Glyphs::Ascii), 1, 10).spans[0].content,
            "#"
        );
    }
}
