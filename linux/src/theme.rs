//! The app's theme: the design system's tokens (`apple/HerderKit/DESIGN.md`, `Theme.swift`)
//! carried over to libadwaita, with the same light and dark values. Like the Mac app, it is
//! dark only for now; the light values are defined and drawn in the design gallery.
//!
//! The accent blue (`primary`, the Mac's `Theme.accent`) is libadwaita's accent, so suggested
//! buttons, focus rings and links take it; amber (`attention`) is spent on what needs the user. The
//! surfaces are the Mac's elevation scale: the canvas under a session, a pane for the sidebar
//! and the list, a card on either. Views style their widgets only through the classes in
//! `style.css`, never with colours of their own.

use gtk::gdk;

/// A token's dark and light values, from `Theme.swift`.
const TOKENS: &[(&str, &str, &str)] = &[
    // The accent: the one interactive colour (`Theme.accent`).
    ("primary", "#0a84ff", "#0068d6"),
    ("secondary", "#52a8ff", "#0068d6"),
    ("accent_subtle", "#0f2236", "#ebf3fe"),
    ("accent_border", "#1e426b", "#b9d4f6"),
    // Status: needs you, failure, success, running (`Theme.attention` and the rest).
    ("attention", "#f5a524", "#a35200"),
    ("attention_subtle", "#271d0b", "#fff6e5"),
    ("attention_border", "#5a4112", "#f3d9a6"),
    ("error", "#ff6166", "#cb2a2f"),
    ("warning", "#f5a524", "#a35200"),
    ("success", "#3fb950", "#1a7f37"),
    ("success_subtle", "#0e2216", "#eaf6ee"),
    ("success_border", "#1e4a2c", "#bce3c8"),
    ("info", "#52a8ff", "#0068d6"),
    ("running", "#0a84ff", "#0068d6"),
    ("waiting", "#8f8f8f", "#8f8f8f"),
    ("idle", "#5c5c5c", "#bdbdbd"),
    ("merged", "#bf7af0", "#8445bc"),
    ("limit", "#e57bb8", "#b4467f"),
    ("child", "#9d8cf0", "#6e56cf"),
    // Danger: what removes, forgets or cannot be undone (`Theme.danger…`).
    ("danger", "#ff6166", "#cb2a2f"),
    ("danger_subtle", "#2a1314", "#fff0f0"),
    ("danger_border", "#5a1f23", "#f6c6c8"),
    ("danger_strong", "#e5484d", "#d93036"),
    // Text, three levels.
    ("text", "#ededed", "#171717"),
    ("text_secondary", "#a1a1a1", "#525252"),
    ("text_muted", "#7e7e7e", "#737373"),
    // Surfaces, lowest first, and borders.
    ("canvas", "#111111", "#fafafa"),
    ("pane", "#161616", "#f4f4f4"),
    ("card", "#1a1a1a", "#ffffff"),
    ("sheet", "#1c1c1c", "#f7f7f7"),
    ("card_in_sheet", "#242424", "#ffffff"),
    ("raised", "#272727", "#efefef"),
    ("stroke", "#2b2b2b", "#e5e5e5"),
    ("stroke_strong", "#3d3d3d", "#d0d0d0"),
    ("bubble", "#262626", "#ebebeb"),
    ("pr_open", "#3fb950", "#1a7f37"),
    ("pr_draft", "#7e7e7e", "#737373"),
    ("pr_merged", "#bf7af0", "#8445bc"),
    ("pr_closed", "#ff6166", "#cb2a2f"),
    ("diff_added_bg", "#14291f", "#dcf2e1"),
    ("diff_removed_bg", "#33201a", "#f8dde1"),
];

/// The project tiles' fills, white initials on each (`Theme.avatars`).
pub const TILES: &[&str] = &[
    "#6a5acd", "#2f8f83", "#b5653a", "#3d7fc1", "#a8508f", "#7a8a35",
];

/// Text on the accent: white on either blue.
const ON_PRIMARY: (&str, &str) = ("#ffffff", "#ffffff");

/// The rules, in the tokens' names.
const RULES: &str = include_str!("style.css");

/// Loads the theme for the display's lifetime, following the light or dark scheme.
pub fn load() {
    let Some(display) = gdk::Display::default() else {
        return;
    };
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

/// The tokens of one scheme as CSS colours, with the accent set to `primary`.
pub fn css(dark: bool) -> String {
    let pick = |(dark_value, light_value): (&'static str, &'static str)| {
        if dark { dark_value } else { light_value }
    };
    let mut css = String::new();
    for (name, dark_value, light_value) in TOKENS {
        css.push_str(&format!(
            "@define-color herder_{name} {};\n",
            pick((dark_value, light_value))
        ));
    }
    // libadwaita's surfaces and text, from the palette.
    let token = |name: &str| {
        TOKENS
            .iter()
            .find(|(token, ..)| *token == name)
            .map_or("", |(_, dark_value, light_value)| {
                pick((dark_value, light_value))
            })
    };
    for (adw_name, name) in [
        ("window_bg_color", "canvas"),
        ("view_bg_color", "canvas"),
        ("headerbar_bg_color", "canvas"),
        ("sidebar_bg_color", "pane"),
        ("secondary_sidebar_bg_color", "pane"),
        ("card_bg_color", "card"),
        ("popover_bg_color", "sheet"),
        ("dialog_bg_color", "sheet"),
        ("window_fg_color", "text"),
        ("view_fg_color", "text"),
        ("headerbar_fg_color", "text"),
        ("sidebar_fg_color", "text"),
        ("card_fg_color", "text"),
        ("popover_fg_color", "text"),
        ("dialog_fg_color", "text"),
        ("warning_color", "attention"),
        ("error_color", "error"),
        ("destructive_color", "danger"),
        ("destructive_bg_color", "danger_strong"),
        ("success_color", "success"),
    ] {
        let value = token(name);
        css.push_str(&format!("@define-color {adw_name} {value};\n"));
    }
    let primary = pick((TOKENS[0].1, TOKENS[0].2));
    let on_primary = pick(ON_PRIMARY);
    css.push_str(&format!(
        "@define-color accent_color {primary};\n\
         @define-color accent_bg_color {primary};\n\
         @define-color accent_fg_color {on_primary};\n"
    ));
    // libadwaita 1.6 reads the accent from CSS variables, which GTK parses from 4.16 on.
    if gtk::check_version(4, 16, 0).is_none() {
        css.push_str(&format!(
            ":root {{ --accent-color: {primary}; --accent-bg-color: {primary}; \
             --accent-fg-color: {on_primary}; }}\n"
        ));
    }
    css
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_scheme_defines_every_token_and_the_accent() {
        for dark in [true, false] {
            let css = css(dark);
            for (name, ..) in TOKENS {
                assert!(
                    css.contains(&format!("@define-color herder_{name} #")),
                    "{name}"
                );
            }
            assert!(css.contains("@define-color accent_bg_color"));
        }
        assert!(css(true).contains("herder_primary #0a84ff"));
        assert!(css(true).contains("@define-color window_bg_color #111111"));
        assert!(css(false).contains("herder_primary #0068d6"));
        // Every token the rules use is defined.
        for word in RULES.split(|c: char| !(c.is_alphanumeric() || c == '_')) {
            if let Some(name) = word.strip_prefix("herder_") {
                assert!(TOKENS.iter().any(|(token, ..)| *token == name), "{word}");
            }
        }
    }
}
