//! The app's theme: the design system (`apple/HerderKit/DESIGN.md`) in libadwaita's own
//! terms. The Mac draws System Settings' look; its GNOME equivalent is libadwaita's: boxed
//! lists, the system accent, the stock window, sidebar, card and dialog colours. So herder
//! keeps libadwaita's stock palette and leaves the accent to the user; its `herder_` tokens,
//! for what libadwaita has no class for, take the same stock values in each style. Like
//! the Mac app, it is dark only for now; the gallery draws light too. Views style their
//! widgets only through the classes in `style.css`, never with colours of their own.

use gtk::gdk;

/// Each token's dark and light value. Dark is herder's one dark ramp (`Theme.swift`): neutral
/// greys, never blue-tinted; the accent stays the user's system accent.
const TOKENS: &[(&str, &str, &str)] = &[
    // The accent: the one interactive colour, the user's system accent.
    ("primary", "@accent_bg_color", "@accent_bg_color"),
    ("secondary", "@accent_color", "@accent_color"),
    // Status: a dot or glyph beside a word, never a tinted box. Needs you is the one coloured
    // state; working, waiting and done are secondary, idle, offline and connecting tertiary.
    ("attention", "#ff9f0a", "#9c6e03"),
    ("error", "#ff453a", "#c30000"),
    ("warning", "#ff9f0a", "#9c6e03"),
    ("success", "#30d158", "#007c3d"),
    ("info", "@accent_color", "@accent_color"),
    ("running", "#9a9a9a", "alpha(#000006, 0.6)"),
    ("idle", "#808080", "alpha(#000006, 0.45)"),
    // Danger: what removes, forgets or cannot be undone.
    ("danger", "#ff453a", "#c30000"),
    // Text, three levels: text, secondary, tertiary.
    ("text", "#f2f2f2", "alpha(#000006, 0.8)"),
    ("text_secondary", "#9a9a9a", "alpha(#000006, 0.6)"),
    ("text_muted", "#808080", "alpha(#000006, 0.45)"),
    // Surfaces, lowest first: canvas, pane, card, raised; then the fills of a hovered and a
    // selected row (grey, never the accent), and borders.
    ("canvas", "#161616", "#fafafb"),
    ("pane", "#1c1c1c", "#ebebed"),
    ("card", "#262626", "#ffffff"),
    ("sheet", "#1c1c1c", "#fafafb"),
    ("card_in_sheet", "#262626", "#ffffff"),
    ("raised", "#2e2e2e", "alpha(#000006, 0.07)"),
    ("hover", "alpha(#ffffff, 0.05)", "alpha(#000006, 0.04)"),
    ("selected", "alpha(#ffffff, 0.09)", "alpha(#000006, 0.07)"),
    ("stroke", "alpha(#ffffff, 0.08)", "alpha(#000006, 0.15)"),
    (
        "stroke_strong",
        "alpha(#ffffff, 0.14)",
        "alpha(#000006, 0.22)",
    ),
    ("bubble", "#262626", "alpha(#000006, 0.07)"),
    ("pr_open", "#30d158", "#007c3d"),
    ("pr_draft", "#808080", "alpha(#000006, 0.45)"),
    // A merged PR is neutral, as it needs no answer.
    ("pr_merged", "#9a9a9a", "alpha(#000006, 0.6)"),
    ("pr_closed", "#ff453a", "#c30000"),
    (
        "diff_added_bg",
        "alpha(#30d158, 0.12)",
        "alpha(#007c3d, 0.12)",
    ),
    (
        "diff_removed_bg",
        "alpha(#ff453a, 0.12)",
        "alpha(#c30000, 0.12)",
    ),
];

/// libadwaita's own surface, text and status colours, set so its widgets and herder's agree:
/// the same ramp as [`TOKENS`]. The accent is not among them: it stays the user's.
const STOCK: &[(&str, &str, &str)] = &[
    ("window_bg_color", "#161616", "#fafafb"),
    ("view_bg_color", "#161616", "#ffffff"),
    ("headerbar_bg_color", "#1c1c1c", "#ffffff"),
    ("sidebar_bg_color", "#1c1c1c", "#ebebed"),
    ("secondary_sidebar_bg_color", "#1c1c1c", "#f3f3f5"),
    ("card_bg_color", "#262626", "#ffffff"),
    ("dialog_bg_color", "#1c1c1c", "#fafafb"),
    ("popover_bg_color", "#2e2e2e", "#ffffff"),
    ("window_fg_color", "#f2f2f2", "alpha(#000006, 0.8)"),
    ("view_fg_color", "#f2f2f2", "alpha(#000006, 0.8)"),
    ("headerbar_fg_color", "#f2f2f2", "alpha(#000006, 0.8)"),
    ("sidebar_fg_color", "#f2f2f2", "alpha(#000006, 0.8)"),
    ("card_fg_color", "#f2f2f2", "alpha(#000006, 0.8)"),
    ("dialog_fg_color", "#f2f2f2", "alpha(#000006, 0.8)"),
    ("popover_fg_color", "#f2f2f2", "alpha(#000006, 0.8)"),
    ("error_color", "#ff453a", "#c30000"),
    ("destructive_color", "#ff453a", "#c30000"),
    ("warning_color", "#ff9f0a", "#9c6e03"),
    ("success_color", "#30d158", "#007c3d"),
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

/// The tokens of one style as CSS colours, then libadwaita's stock surfaces and text: as
/// named colours, which libadwaita before 1.6 reads, and, where GTK reads CSS variables
/// (4.16 on), as the variables libadwaita 1.6 on reads instead.
pub fn css(dark: bool) -> String {
    stock_css(dark, gtk::check_version(4, 16, 0).is_none())
}

fn stock_css(dark: bool, variables: bool) -> String {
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
    let mut css: String = tokens.chain(stock).collect();
    if variables {
        css.push_str(":root {\n");
        for (name, dark_value, light_value) in STOCK {
            css.push_str(&format!(
                "  --{}: {};\n",
                name.replace('_', "-"),
                pick(dark_value, light_value)
            ));
        }
        css.push_str("}\n");
    }
    css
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
        assert!(css(true).contains("herder_canvas #161616"));
        assert!(css(true).contains("herder_pane #1c1c1c"));
        assert!(css(true).contains("herder_card #262626"));
        assert!(css(true).contains("@define-color window_bg_color #161616;"));
        assert!(css(false).contains("herder_canvas #fafafb"));
        // libadwaita 1.6 on reads its variables, older the named colours alone.
        assert!(stock_css(true, true).contains("--window-bg-color: #161616;"));
        assert!(!stock_css(true, false).contains("--window-bg-color"));
        // No project or person gets a colour of its own.
        assert!(!css(true).contains(".tile-"));
        // Every token the rules use is defined.
        for word in RULES.split(|c: char| !(c.is_alphanumeric() || c == '_')) {
            if let Some(name) = word.strip_prefix("herder_") {
                assert!(TOKENS.iter().any(|(token, ..)| *token == name), "{word}");
            }
        }
    }
}
