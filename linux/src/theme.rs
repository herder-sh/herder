//! The app's theme: the design system (`apple/HerderKit/DESIGN.md`) in libadwaita's own
//! terms. The Mac draws System Settings' look; its GNOME equivalent is libadwaita's: boxed
//! lists, the system accent, the stock window, sidebar, card and dialog colours. So herder
//! keeps libadwaita's stock palette and leaves the accent to the user; its `herder_` tokens,
//! for what libadwaita has no class for, take the same stock values in each style. Like
//! the Mac app, it is dark only for now; the gallery draws light too. Views style their
//! widgets only through the classes in `style.css`, never with colours of their own.

use gtk::gdk;

/// Each token's dark and light value: libadwaita's stock palette, so the app's own widgets
/// match the stock ones beside them, and its accent, so they take the user's.
const TOKENS: &[(&str, &str, &str)] = &[
    // The accent: the one interactive colour, the user's system accent.
    ("primary", "@accent_bg_color", "@accent_bg_color"),
    ("secondary", "@accent_color", "@accent_color"),
    // Status: a dot or glyph beside a word, never a tinted box.
    ("attention", "#cd9309", "#9c6e03"),
    ("error", "#ff938c", "#c30000"),
    ("warning", "#cd9309", "#9c6e03"),
    ("success", "#78e9ab", "#007c3d"),
    ("info", "@accent_color", "@accent_color"),
    ("running", "@accent_color", "@accent_color"),
    ("idle", "alpha(#ffffff, 0.35)", "alpha(#000006, 0.35)"),
    // Danger: what removes, forgets or cannot be undone.
    ("danger", "#ff938c", "#c30000"),
    // Text, three levels, as libadwaita dims its labels.
    ("text", "#ffffff", "alpha(#000006, 0.8)"),
    (
        "text_secondary",
        "alpha(#ffffff, 0.7)",
        "alpha(#000006, 0.6)",
    ),
    ("text_muted", "alpha(#ffffff, 0.5)", "alpha(#000006, 0.45)"),
    // Surfaces, lowest first, and borders.
    ("canvas", "#222226", "#fafafb"),
    ("pane", "#2e2e32", "#ebebed"),
    ("card", "alpha(#ffffff, 0.08)", "#ffffff"),
    ("sheet", "#36363a", "#fafafb"),
    ("card_in_sheet", "alpha(#ffffff, 0.08)", "#ffffff"),
    ("raised", "alpha(#ffffff, 0.1)", "alpha(#000006, 0.07)"),
    ("stroke", "alpha(#ffffff, 0.15)", "alpha(#000006, 0.15)"),
    (
        "stroke_strong",
        "alpha(#ffffff, 0.22)",
        "alpha(#000006, 0.22)",
    ),
    ("bubble", "alpha(#ffffff, 0.1)", "alpha(#000006, 0.07)"),
    ("pr_open", "#78e9ab", "#007c3d"),
    ("pr_draft", "alpha(#ffffff, 0.5)", "alpha(#000006, 0.45)"),
    // A merged PR is neutral, as it needs no answer.
    ("pr_merged", "alpha(#ffffff, 0.7)", "alpha(#000006, 0.6)"),
    ("pr_closed", "#ff938c", "#c30000"),
    (
        "diff_added_bg",
        "alpha(#78e9ab, 0.15)",
        "alpha(#007c3d, 0.12)",
    ),
    (
        "diff_removed_bg",
        "alpha(#ff938c, 0.15)",
        "alpha(#c30000, 0.12)",
    ),
];

/// libadwaita's own surface and text colours, its stock values in each style, set so its
/// widgets and herder's agree whichever way the style was chosen. The accent is not among
/// them: it stays the user's.
const STOCK: &[(&str, &str, &str)] = &[
    ("window_bg_color", "#222226", "#fafafb"),
    ("view_bg_color", "#1d1d20", "#ffffff"),
    ("headerbar_bg_color", "#2e2e32", "#ffffff"),
    ("sidebar_bg_color", "#2e2e32", "#ebebed"),
    ("secondary_sidebar_bg_color", "#28282c", "#f3f3f5"),
    ("card_bg_color", "alpha(#ffffff, 0.08)", "#ffffff"),
    ("dialog_bg_color", "#36363a", "#fafafb"),
    ("popover_bg_color", "#36363a", "#ffffff"),
    ("window_fg_color", "#ffffff", "alpha(#000006, 0.8)"),
    ("view_fg_color", "#ffffff", "alpha(#000006, 0.8)"),
    ("headerbar_fg_color", "#ffffff", "alpha(#000006, 0.8)"),
    ("sidebar_fg_color", "#ffffff", "alpha(#000006, 0.8)"),
    ("card_fg_color", "#ffffff", "alpha(#000006, 0.8)"),
    ("dialog_fg_color", "#ffffff", "alpha(#000006, 0.8)"),
    ("popover_fg_color", "#ffffff", "alpha(#000006, 0.8)"),
];

/// The project tiles' fills, white initials on each (`Theme.avatars`), as `.tile-<n>`.
pub const TILES: &[&str] = &[
    "#6a5acd", "#2f8f83", "#b5653a", "#3d7fc1", "#a8508f", "#7a8a35",
];

/// Each provider's brand colour, dark then light (`Theme.providers`), tuned to read on both;
/// the monochrome brands get a neutral of their own so they still tell apart.
const PROVIDERS: &[(&str, &str, &str)] = &[
    ("claude", "#d97757", "#c15f3c"),
    ("codex", "#10a37f", "#0d8a6b"),
    ("gemini", "#5b9bf0", "#2f6fd6"),
    ("cursor", "#edecec", "#26251e"),
    ("grok", "#b8bec8", "#4a4f57"),
    ("opencode", "#cfcecd", "#3a3a3a"),
];

/// A provider's brand colour in the current style, if it has one.
pub fn provider_colour(provider: &str) -> Option<&'static str> {
    let dark = adw::StyleManager::default().is_dark();
    PROVIDERS
        .iter()
        .find(|(name, _, _)| *name == provider)
        .map(|(_, dark_value, light_value)| if dark { *dark_value } else { *light_value })
}

/// herder's own symbolic icons, for what Adwaita has no icon of: the hub's three connected
/// nodes, as the Mac's `point.3.filled.connected.trianglepath.dotted`, and Bots' two speech
/// bubbles, as its `bubble.left.and.bubble.right`; web artifacts' link, as its `link`; and a
/// pull request and a merge, as Tasks' cards mark them.
const ICONS: &[(&str, &str)] = &[
    (
        "herder-hub-symbolic",
        include_str!("icons/herder-hub-symbolic.svg"),
    ),
    (
        "herder-bots-symbolic",
        include_str!("icons/herder-bots-symbolic.svg"),
    ),
    (
        "herder-link-symbolic",
        include_str!("icons/herder-link-symbolic.svg"),
    ),
    (
        "herder-pull-request-symbolic",
        include_str!("icons/herder-pull-request-symbolic.svg"),
    ),
    (
        "herder-merge-symbolic",
        include_str!("icons/herder-merge-symbolic.svg"),
    ),
];

/// The splash wordmark's bands, top to bottom, as the site's gradient stops fall.
pub const WORDMARK: [u32; 5] = [0xBB9AF7, 0x7AA2F7, 0x7DCFFF, 0x9ECE6A, 0xE0AF68];

/// The warning colour of the light or dark style, for Pango markup, which takes no CSS
/// colours: what overloads a machine, before the rest of its row's line.
pub fn warning(dark: bool) -> &'static str {
    TOKENS
        .iter()
        .find(|(name, _, _)| *name == "warning")
        .map_or(
            "#cd9309",
            |(_, dark_value, light_value)| {
                if dark { dark_value } else { light_value }
            },
        )
}

/// The rules, in the tokens' names.
const RULES: &str = include_str!("style.css");

/// Loads the theme for the display's lifetime, following the light or dark style.
pub fn load() {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    install_icons(&display);
    let rules = gtk::CssProvider::new();
    rules.load_from_string(RULES);
    gtk::style_context_add_provider_for_display(
        &display,
        &rules,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    let tokens = gtk::CssProvider::new();
    // Before the rules, which use the tokens: a later provider of the same priority wins.
    gtk::style_context_add_provider_for_display(
        &display,
        &tokens,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
    );
    let style = adw::StyleManager::default();
    style.set_color_scheme(adw::ColorScheme::ForceDark);
    tokens.load_from_string(&css(style.is_dark()));
    style.connect_dark_notify(move |style| tokens.load_from_string(&css(style.is_dark())));
}

/// Puts [`ICONS`] where the icon theme finds them by name, recoloured as Adwaita's symbolic
/// icons are. The theme reads icons from directories only, so they go to herder's cache.
fn install_icons(display: &gdk::Display) {
    let dir = gtk::glib::user_cache_dir().join("herder").join("icons");
    let written = std::fs::create_dir_all(&dir).is_ok()
        && ICONS
            .iter()
            .all(|(name, svg)| std::fs::write(dir.join(format!("{name}.svg")), svg).is_ok());
    if written {
        gtk::IconTheme::for_display(display).add_search_path(&dir);
    }
}

/// The tokens of one style as CSS colours, then libadwaita's stock surfaces and text, then
/// the tiles' fills.
pub fn css(dark: bool) -> String {
    let pick = |dark_value, light_value| if dark { dark_value } else { light_value };
    let tokens = TOKENS.iter().map(|(name, dark_value, light_value)| {
        format!(
            "@define-color herder_{name} {};\n",
            pick(dark_value, light_value)
        )
    });
    let stock = STOCK.iter().map(|(name, dark_value, light_value)| {
        format!("@define-color {name} {};\n", pick(dark_value, light_value))
    });
    let tiles = TILES
        .iter()
        .enumerate()
        .map(|(n, fill)| format!(".tile-{n} {{ background-color: {fill}; }}\n"));
    tokens.chain(stock).chain(tiles).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_style_defines_every_token_and_leaves_the_accent_to_the_system() {
        for dark in [true, false] {
            let css = css(dark);
            for (name, ..) in TOKENS {
                assert!(
                    css.contains(&format!("@define-color herder_{name} ")),
                    "{name}"
                );
            }
            assert!(css.contains("@define-color herder_primary @accent_bg_color;"));
            assert!(
                !css.contains("@define-color accent"),
                "the accent is the user's"
            );
        }
        assert!(css(true).contains("herder_canvas #222226"));
        assert!(css(true).contains("@define-color window_bg_color #222226;"));
        assert!(css(false).contains("herder_canvas #fafafb"));
        for dark in [true, false] {
            assert!(css(dark).contains(".tile-0 { background-color: #6a5acd; }"));
            assert!(css(dark).contains(".tile-5 { background-color: #7a8a35; }"));
        }
        // Every token the rules use is defined.
        for word in RULES.split(|c: char| !(c.is_alphanumeric() || c == '_')) {
            if let Some(name) = word.strip_prefix("herder_") {
                assert!(TOKENS.iter().any(|(token, ..)| *token == name), "{word}");
            }
        }
    }
}
