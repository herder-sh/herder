//! Tailwind CSS for artifacts, generated offline by encre-css.
//!
//! encre-css implements Tailwind v4's utilities and default palette. A few v3 names that
//! models still write (`shadow`, `rounded`, `outline-none`, `size-*`, `flex-shrink-0`, ...)
//! are added here, and the shadcn/ui colour tokens (`bg-background`, `text-muted-foreground`,
//! `border-input`, `bg-primary/90`, ...) resolve to the CSS variables in `theme.css`.
//!
//! The stylesheet comes in cascade layers, as Tailwind v4's does, so a page's own unlayered
//! CSS overrides any of it.

use std::sync::LazyLock;

use encre_css::prelude::build_plugin::*;
use encre_css::{Config, Preflight};

const THEME: &str = include_str!("theme.css");
const THEME_DARK: &str = include_str!("theme-dark.css");
/// Rules after the preflight: the border colour and the body's colours, from the theme.
const BASE: &str = include_str!("base.css");

/// The shadcn/ui colour tokens, each a CSS variable of the same name.
const TOKENS: &[&str] = &[
    "background",
    "foreground",
    "card",
    "card-foreground",
    "popover",
    "popover-foreground",
    "primary",
    "primary-foreground",
    "secondary",
    "secondary-foreground",
    "muted",
    "muted-foreground",
    "accent",
    "accent-foreground",
    "destructive",
    "destructive-foreground",
    "border",
    "input",
    "ring",
    "chart-1",
    "chart-2",
    "chart-3",
    "chart-4",
    "chart-5",
];

const BOX_SHADOW: &str = "box-shadow: var(--en-inset-shadow, 0 0 #0000), var(--en-inset-ring-shadow, 0 0 #0000), var(--en-ring-offset-shadow, 0 0 #0000), var(--en-ring-shadow, 0 0 #0000), var(--en-shadow);";
const FILTER: &str = "filter: var(--en-blur) var(--en-brightness) var(--en-contrast) var(--en-grayscale) var(--en-hue-rotate) var(--en-invert) var(--en-saturate) var(--en-sepia) var(--en-drop-shadow);";

const BACKDROP_WEBKIT: &str = "-webkit-backdrop-filter: var(--en-backdrop-blur) var(--en-backdrop-brightness) var(--en-backdrop-contrast) var(--en-backdrop-grayscale) var(--en-backdrop-hue-rotate) var(--en-backdrop-invert) var(--en-backdrop-opacity) var(--en-backdrop-saturate) var(--en-backdrop-sepia);";
const BACKDROP: &str = "backdrop-filter: var(--en-backdrop-blur) var(--en-backdrop-brightness) var(--en-backdrop-contrast) var(--en-backdrop-grayscale) var(--en-backdrop-hue-rotate) var(--en-backdrop-invert) var(--en-backdrop-opacity) var(--en-backdrop-saturate) var(--en-backdrop-sepia);";

/// Tailwind v3 names encre-css leaves out, with v3's values.
const V3: StaticPlugin = Plugin::ListProperties(ListProperties {
    props: map! {
        "outline-none" => &["outline: 2px solid transparent;", "outline-offset: 2px;"],
        "rounded" => &["border-radius: 0.25rem;"],
        "shadow" => &[
            "--en-shadow: 0 1px 3px 0 var(--en-shadow-color, rgb(0 0 0 / 0.1)), 0 1px 2px -1px var(--en-shadow-color, rgb(0 0 0 / 0.1));",
            BOX_SHADOW,
        ],
        "shadow-inner" => &[
            "--en-shadow: inset 0 2px 4px 0 var(--en-shadow-color, rgb(0 0 0 / 0.05));",
            BOX_SHADOW,
        ],
        "blur" => &["--en-blur: blur(8px);", FILTER],
        "drop-shadow" => &[
            "--en-drop-shadow: drop-shadow(0 1px 2px rgb(0 0 0 / 0.1)) drop-shadow(0 1px 1px rgb(0 0 0 / 0.06));",
            FILTER,
        ],
        "backdrop-blur" => &[
            "--en-backdrop-blur: blur(8px);",
            BACKDROP_WEBKIT,
            BACKDROP,
        ],
        "antialiased" => &["-webkit-font-smoothing: antialiased;", "-moz-osx-font-smoothing: grayscale;"],
        "subpixel-antialiased" => &["-webkit-font-smoothing: auto;", "-moz-osx-font-smoothing: auto;"],
        "flex-shrink" => &["flex-shrink: 1;"],
        "flex-shrink-0" => &["flex-shrink: 0;"],
        "flex-grow" => &["flex-grow: 1;"],
        "flex-grow-0" => &["flex-grow: 0;"],
    },
    ..ListProperties::default()
});

/// `size-*`: width and height together, on the spacing scale.
const SIZE: StaticPlugin = Plugin::Spacing(Spacing {
    namespace: "size",
    prop: MultipleProps(&["width", "height"]),
    has_auto: Some(true),
    has_full: Some(true),
    ..Spacing::default()
});

const SIZE_ARBITRARY: StaticPlugin = Plugin::Arbitrary(Arbitrary {
    namespace: "size",
    prop: MultipleProps(&["width", "height"]),
    ..Arbitrary::default()
});

/// Generates utilities only; the preflight is kept apart, in its own layer.
static UTILITIES: LazyLock<Config> = LazyLock::new(|| {
    let mut config = Config::default();
    config.preflight = Preflight::None;
    for token in TOKENS {
        config.theme.colors.add(*token, format!("var(--{token})"));
    }
    config.register_plugin(&V3);
    config.register_plugin(&SIZE);
    config.register_plugin(&SIZE_ARBITRARY);
    config
});

static PREFLIGHT: LazyLock<String> = LazyLock::new(|| encre_css::generate([], &Config::default()));

/// Whether `class` is a Tailwind utility, on its own.
pub fn is_utility(class: &str) -> bool {
    !encre_css::generate([class], &UTILITIES).trim().is_empty()
}

/// The stylesheet for the Tailwind classes found anywhere in `sources`, with the preflight
/// and the theme. With `dark`, the theme's colours follow the system's dark appearance.
pub fn stylesheet<'a>(sources: impl IntoIterator<Item = &'a str>, dark: bool) -> String {
    let utilities = encre_css::generate(sources, &UTILITIES);
    let dark = if dark { THEME_DARK } else { "" };
    let css = format!(
        "@layer theme, base, utilities;\n@layer theme {{\n{THEME}{dark}}}\n@layer base {{\n{}\n{BASE}}}\n@layer utilities {{\n{utilities}\n}}\n",
        PREFLIGHT.as_str()
    );
    // A class name could hold `</style>`; `\/` is the same character to CSS.
    css.replace("</", "<\\/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_classes_models_write_most_all_generate() {
        let classes = "mx-auto max-w-5xl px-4 sm:px-6 lg:px-8 py-10 grid grid-cols-1 md:grid-cols-3 \
            gap-6 space-y-4 divide-y divide-slate-200 dark:divide-slate-800 bg-white \
            dark:bg-slate-900 text-slate-900 hover:bg-slate-50 focus:outline-none \
            focus-visible:ring-2 focus:ring-blue-500 ring-offset-2 shadow shadow-sm shadow-lg \
            shadow-inner rounded rounded-xl bg-gradient-to-r from-indigo-500 via-purple-500 \
            to-pink-500 w-[37rem] text-[13px] bg-[#0f172a] tracking-tight font-semibold \
            truncate line-clamp-2 bg-primary bg-primary/90 text-muted-foreground \
            border-input ring-ring bg-chart-1 bg-blue-500/10 tabular-nums transition-colors \
            animate-spin size-4 size-[18px] [&_svg]:size-4 inset-0 -translate-y-1/2 \
            group-hover:opacity-100 data-[state=active]:bg-background backdrop-blur \
            antialiased flex-shrink-0 flex-grow blur drop-shadow outline-none";
        let missing: Vec<_> = classes
            .split_whitespace()
            .filter(|class| !is_utility(class))
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
        for class in ["card", "stat-value", "group", "lucide", "x"] {
            assert!(!is_utility(class), "{class}");
        }
    }

    #[test]
    fn only_used_classes_are_generated_in_layers_with_the_theme() {
        let css = stylesheet(["<div class=\"p-4 bg-card text-sm\">"], false);
        assert!(css.starts_with("@layer theme, base, utilities;"));
        assert!(css.contains(".p-4 {\n  padding: 1rem;"));
        assert!(css.contains("background-color: var(--card);"));
        assert!(css.contains("--card: oklch(1 0 0);"));
        assert!(!css.contains(".p-6"));
        // The preflight resets borders to `0 solid`; the token colour must come after it.
        let reset = css.find("border: 0 solid").unwrap();
        assert!(reset < css.find("border-color: var(--border)").unwrap());
        assert!(!css.contains("prefers-color-scheme"));
        let dark = stylesheet(["dark:bg-black"], true);
        assert!(dark.contains("color-scheme: dark;"));
        assert!(dark.contains(".dark\\:bg-black"));
    }

    #[test]
    fn opacity_modifiers_mix_token_colours() {
        let css = stylesheet(["bg-primary/90"], false);
        assert!(css.contains("color-mix(in oklab, var(--primary) 90%, transparent)"));
    }

    #[test]
    fn generated_css_cannot_close_its_style_element() {
        let css = stylesheet(["content-['</style><script>']"], false);
        assert!(!css.to_ascii_lowercase().contains("</style"));
    }
}
