//! Colours: every one the TUI draws is a token of the [`Theme`].
//!
//! Token names and the theme file format are OpenCode's, so its themes port as they are,
//! plus herder's own tokens for states, usage and PRs:
//!
//! ```json
//! { "defs": { "blue": "#7aa2f7" },
//!   "theme": { "primary": { "dark": "blue", "light": "#2f5bb7" }, "info": "primary",
//!              "textMuted": 8, "background": "none" } }
//! ```
//!
//! A value is a `#rrggbb` colour, a name from `defs`, another token, an ANSI index (0–255),
//! `none` (the terminal's own colour), or an object with a value per [`Mode`]. A token a file
//! leaves out takes the token [`FALLBACKS`] names; only the core tokens are required.
//!
//! Two themes are built in: `herder` (dark and light) and `ansi`, the 16 named colours.
//! `herder` takes the colour roles of the apps' design system (`apple/HerderKit/DESIGN.md`):
//! one dark ramp of neutral greys, one interactive blue (`primary`), attention amber for needs
//! you (`attention`, `warning`), red for a failed state (`error`) and for what removes
//! (`danger`). Every other state (working, waiting, done, idle) and every usage bar is
//! neutral: the glyph and the words tell them apart, so the one colour left means a person
//! is needed. Meta text (`textMuted`) is a step stronger than the apps'
//! tertiary, so it stays readable on a selected row's fill in a terminal. [`super::Ui`] names them as roles and [`super::Tone`] as
//! meanings; views use those, not tokens.
//!
//! The terminal's [`Depth`] picks how they are drawn: `herder` as it is on a 24-bit terminal,
//! each colour the nearest of the 256 on a 256-colour one, `ansi` on a 16-colour one, and no
//! colour where `NO_COLOR` is set. User themes are `<config_dir>/themes/<name>.json`.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, bail};
use ratatui::style::Color;
use serde_json::Value;

use super::state::State;

/// The built-in `herder` theme.
const HERDER: &str = include_str!("../../themes/herder.json");
/// The built-in `ansi` theme.
const ANSI: &str = include_str!("../../themes/ansi.json");

/// The names of the built-in themes.
pub const BUILT_IN: [&str; 2] = ["herder", "ansi"];

/// How many colours the terminal draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    /// 24-bit: `COLORTERM` is `truecolor` or `24bit`.
    True,
    /// The 256 indexed colours: `TERM` ends in `256color`, as under tmux and mosh.
    Indexed,
    /// The 16 named colours.
    Ansi,
    /// None: `NO_COLOR` is set (no-color.org). Glyphs, bold and reverse carry every state.
    None,
}

impl Depth {
    /// The depth of a terminal with these environment variables.
    pub fn detect(no_color: Option<&str>, colorterm: Option<&str>, term: Option<&str>) -> Self {
        if no_color.is_some_and(|value| !value.is_empty()) {
            Self::None
        } else if matches!(colorterm, Some("truecolor" | "24bit")) {
            Self::True
        } else if term.is_some_and(|term| term.ends_with("256color")) {
            Self::Indexed
        } else {
            Self::Ansi
        }
    }
}

/// Dark or light: which value of a token with one per mode a theme uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Dark,
    Light,
}

impl Mode {
    /// The mode `name` names; `auto` is `None`.
    pub fn parse(name: &str) -> Option<Option<Self>> {
        match name {
            "dark" => Some(Some(Self::Dark)),
            "light" => Some(Some(Self::Light)),
            "auto" => Some(None),
            _ => None,
        }
    }

    /// The mode's name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    /// The mode for a terminal whose `COLORFGBG` is `colorfgbg`: light on a white or
    /// light-grey background, else dark.
    pub fn detect(colorfgbg: Option<&str>) -> Self {
        match colorfgbg.and_then(|value| value.rsplit(';').next()) {
            Some("7" | "15") => Self::Light,
            _ => Self::Dark,
        }
    }
}

macro_rules! tokens {
    ($($field:ident = $name:literal $(=> $fallback:literal)?,)*) => {
        /// A resolved theme: one colour per token. Field docs give the token's name in theme
        /// files.
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct Theme {
            $(#[doc = concat!("`", $name, "`")] pub $field: Color,)*
        }

        impl Default for Theme {
            /// Every token the terminal's own colour.
            fn default() -> Self {
                Self { $($field: Color::Reset,)* }
            }
        }

        /// Each token's name in a theme file.
        const NAMES: &[&str] = &[$($name),*];

        /// The token each optional token takes when a theme leaves it out.
        pub const FALLBACKS: &[(&str, &str)] = &[$($(($name, $fallback),)?)*];

        impl Theme {
            /// The slot of the token `name`.
            fn slot(&mut self, name: &str) -> Option<&mut Color> {
                match name {
                    $($name => Some(&mut self.$field),)*
                    _ => None,
                }
            }
        }
    };
}

tokens! {
    primary = "primary",
    secondary = "secondary",
    accent = "accent",
    error = "error",
    warning = "warning",
    success = "success",
    info = "info",
    text = "text",
    text_secondary = "textSecondary" => "text",
    text_muted = "textMuted",
    selected_list_item_text = "selectedListItemText" => "background",
    background = "background",
    background_panel = "backgroundPanel",
    background_element = "backgroundElement",
    background_menu = "backgroundMenu" => "backgroundElement",
    border = "border",
    border_active = "borderActive" => "primary",
    border_subtle = "borderSubtle" => "border",

    diff_added = "diffAdded" => "success",
    diff_removed = "diffRemoved" => "error",
    diff_context = "diffContext" => "textMuted",
    diff_hunk_header = "diffHunkHeader" => "secondary",
    diff_highlight_added = "diffHighlightAdded" => "diffAdded",
    diff_highlight_removed = "diffHighlightRemoved" => "diffRemoved",
    diff_added_bg = "diffAddedBg" => "backgroundPanel",
    diff_removed_bg = "diffRemovedBg" => "backgroundPanel",
    diff_context_bg = "diffContextBg" => "backgroundPanel",
    diff_line_number = "diffLineNumber" => "textMuted",
    diff_added_line_number_bg = "diffAddedLineNumberBg" => "diffAddedBg",
    diff_removed_line_number_bg = "diffRemovedLineNumberBg" => "diffRemovedBg",

    markdown_text = "markdownText" => "text",
    markdown_heading = "markdownHeading" => "primary",
    markdown_link = "markdownLink" => "info",
    markdown_link_text = "markdownLinkText" => "primary",
    markdown_code = "markdownCode" => "accent",
    markdown_block_quote = "markdownBlockQuote" => "textMuted",
    markdown_emph = "markdownEmph" => "text",
    markdown_strong = "markdownStrong" => "text",
    markdown_horizontal_rule = "markdownHorizontalRule" => "border",
    markdown_list_item = "markdownListItem" => "primary",
    markdown_list_enumeration = "markdownListEnumeration" => "info",
    markdown_code_block = "markdownCodeBlock" => "text",

    syntax_comment = "syntaxComment" => "textMuted",
    syntax_keyword = "syntaxKeyword" => "accent",
    syntax_function = "syntaxFunction" => "primary",
    syntax_variable = "syntaxVariable" => "text",
    syntax_string = "syntaxString" => "success",
    syntax_number = "syntaxNumber" => "warning",
    syntax_type = "syntaxType" => "info",
    syntax_operator = "syntaxOperator" => "secondary",
    syntax_punctuation = "syntaxPunctuation" => "text",

    danger = "danger" => "error",
    attention = "attention" => "accent",
    state_running = "stateRunning" => "warning",
    state_done = "stateDone" => "info",
    state_waiting = "stateWaiting" => "secondary",
    state_idle = "stateIdle" => "textMuted",
    state_error = "stateError" => "error",
    usage_low = "usageLow" => "primary",
    usage_high = "usageHigh" => "warning",
    usage_full = "usageFull" => "error",
    pr_open = "prOpen" => "success",
    pr_merged = "prMerged" => "accent",
    pr_draft = "prDraft" => "textMuted",
    pr_closed = "prClosed" => "error",
}

/// How deep references may chain before a theme counts as cyclic.
const MAX_DEPTH: usize = 16;

impl Theme {
    /// The built-in `herder` theme in `mode`.
    pub fn herder(mode: Mode) -> Self {
        // Parses: `built_in_themes_parse` checks it.
        Self::parse(HERDER, mode).unwrap_or_default()
    }

    /// The built-in `ansi` theme: the 16 named colours and the terminal's own background.
    pub fn ansi() -> Self {
        // Parses: `built_in_themes_parse` checks it.
        Self::parse(ANSI, Mode::Dark).unwrap_or_default()
    }

    /// The theme a theme file holds, in `mode`.
    pub fn parse(json: &str, mode: Mode) -> Result<Self> {
        let file: Value = serde_json::from_str(json).context("not JSON")?;
        let map = |key| match file.get(key) {
            None => Ok(HashMap::new()),
            Some(Value::Object(map)) => Ok(map.iter().map(|(k, v)| (k.as_str(), v)).collect()),
            Some(_) => bail!("`{key}` is not an object"),
        };
        let resolver = Resolver {
            defs: map("defs")?,
            tokens: map("theme")?,
            mode,
        };
        let mut theme = Self::default();
        for name in NAMES {
            let color = resolver.token(name, 0)?;
            if let Some(slot) = theme.slot(name) {
                *slot = color;
            }
        }
        Ok(theme)
    }

    /// The theme `name`: built in, or `<config_dir>/themes/<name>.json`.
    pub fn load(name: &str, mode: Mode, config_dir: &Path) -> Result<Self> {
        match name {
            "herder" => Ok(Self::herder(mode)),
            "ansi" => Ok(Self::ansi()),
            name => {
                let path = config_dir.join("themes").join(format!("{name}.json"));
                let json = std::fs::read_to_string(&path)
                    .with_context(|| format!("reading {}", path.display()))?;
                Self::parse(&json, mode).with_context(|| format!("theme {name}"))
            }
        }
    }

    /// The theme to draw with: `chosen`, else `herder` where the terminal draws 256 colours or
    /// more and `ansi` where it draws 16.
    pub fn choose(chosen: Option<&str>, depth: Depth) -> &str {
        chosen.unwrap_or(match depth {
            Depth::True | Depth::Indexed => "herder",
            Depth::Ansi | Depth::None => "ansi",
        })
    }

    /// The theme as a terminal of `depth` can draw it: every `#rrggbb` colour the nearest of
    /// the 256 on a 256-colour terminal, and none at all where `NO_COLOR` asks for none.
    pub fn at(mut self, depth: Depth) -> Self {
        match depth {
            Depth::True | Depth::Ansi => self,
            Depth::Indexed => {
                for name in NAMES {
                    if let Some(slot) = self.slot(name) {
                        *slot = indexed(*slot);
                    }
                }
                self
            }
            Depth::None => Self::default(),
        }
    }

    /// The colour of `state`.
    pub fn state(&self, state: State) -> Color {
        match state {
            State::NeedsYou => self.attention,
            State::Error => self.state_error,
            State::Done => self.state_done,
            State::Running => self.state_running,
            State::Waiting | State::Moved => self.state_waiting,
            State::Idle | State::Archived | State::Unknown => self.state_idle,
        }
    }

    /// The colour of a usage bar `percent` full.
    pub fn usage(&self, percent: u8) -> Color {
        match percent {
            90.. => self.usage_full,
            70.. => self.usage_high,
            _ => self.usage_low,
        }
    }
}

/// Resolves token values against a theme file's `defs` and `theme`.
struct Resolver<'a> {
    defs: HashMap<&'a str, &'a Value>,
    tokens: HashMap<&'a str, &'a Value>,
    mode: Mode,
}

impl Resolver<'_> {
    /// The colour of the token `name`, or of its fallback when the file leaves it out.
    fn token(&self, name: &str, depth: usize) -> Result<Color> {
        if depth > MAX_DEPTH {
            bail!("`{name}` refers to itself");
        }
        if let Some(value) = self.tokens.get(name) {
            return self
                .value(value, depth + 1)
                .with_context(|| format!("token `{name}`"));
        }
        match FALLBACKS.iter().find(|(token, _)| *token == name) {
            Some((_, fallback)) => self.token(fallback, depth + 1),
            None => bail!("the theme has no `{name}`"),
        }
    }

    fn value(&self, value: &Value, depth: usize) -> Result<Color> {
        if depth > MAX_DEPTH {
            bail!("a reference refers to itself");
        }
        match value {
            Value::String(text) if text == "none" => Ok(Color::Reset),
            Value::String(text) if text.starts_with('#') => hex(text),
            Value::String(text) => match self.defs.get(text.as_str()) {
                Some(def) => self.value(def, depth + 1),
                None if NAMES.contains(&text.as_str()) => self.token(text, depth + 1),
                None => bail!("`{text}` is neither a colour, a def nor a token"),
            },
            Value::Number(number) => number
                .as_u64()
                .and_then(|index| u8::try_from(index).ok())
                .map(ansi)
                .with_context(|| format!("{number} is not an ANSI index (0-255)")),
            Value::Object(modes) => {
                let value = modes
                    .get(self.mode.name())
                    .with_context(|| format!("no `{}` value", self.mode.name()))?;
                self.value(value, depth + 1)
            }
            other => bail!("{other} is not a colour"),
        }
    }
}

/// The colour `#rrggbb` names.
fn hex(text: &str) -> Result<Color> {
    let digits = text.trim_start_matches('#');
    let channel = |at: usize| {
        digits
            .get(at..at + 2)
            .and_then(|pair| u8::from_str_radix(pair, 16).ok())
    };
    match (digits.len(), channel(0), channel(2), channel(4)) {
        (6, Some(r), Some(g), Some(b)) => Ok(Color::Rgb(r, g, b)),
        _ => bail!("`{text}` is not a #rrggbb colour"),
    }
}

/// `color` as the nearest of the 240 fixed colours of a 256-colour terminal (the 6×6×6 cube
/// and the grey ramp), which, unlike the first 16, every terminal draws the same.
fn indexed(color: Color) -> Color {
    let Color::Rgb(r, g, b) = color else {
        return color;
    };
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let level = |c: u8| {
        (0..6)
            .min_by_key(|&i| LEVELS[i].abs_diff(c))
            .unwrap_or_default()
    };
    let distance = |(x, y, z): (u8, u8, u8)| {
        let d = |a: u8, b: u8| u32::from(a.abs_diff(b)).pow(2);
        d(x, r) + d(y, g) + d(z, b)
    };
    let (ri, gi, bi) = (level(r), level(g), level(b));
    let cube = (LEVELS[ri], LEVELS[gi], LEVELS[bi]);
    // Greys 232-255 run 8, 18, … 238.
    let mean = (u16::from(r) + u16::from(g) + u16::from(b)) / 3;
    let step = u8::try_from((mean.saturating_sub(3) / 10).min(23)).unwrap_or(23);
    let grey = 8 + 10 * step;
    if distance((grey, grey, grey)) < distance(cube) {
        Color::Indexed(232 + step)
    } else {
        // At most 16 + 36·5 + 6·5 + 5 = 231.
        let index = 16 + 36 * ri + 6 * gi + bi;
        Color::Indexed(u8::try_from(index).unwrap_or(231))
    }
}

/// ANSI colour `index`, by name for the 16 named ones.
fn ansi(index: u8) -> Color {
    match index {
        0 => Color::Black,
        1 => Color::Red,
        2 => Color::Green,
        3 => Color::Yellow,
        4 => Color::Blue,
        5 => Color::Magenta,
        6 => Color::Cyan,
        7 => Color::Gray,
        8 => Color::DarkGray,
        9 => Color::LightRed,
        10 => Color::LightGreen,
        11 => Color::LightYellow,
        12 => Color::LightBlue,
        13 => Color::LightMagenta,
        14 => Color::LightCyan,
        15 => Color::White,
        index => Color::Indexed(index),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_themes_parse() {
        for mode in [Mode::Dark, Mode::Light] {
            Theme::parse(HERDER, mode).unwrap();
        }
        Theme::parse(ANSI, Mode::Dark).unwrap();
        assert_ne!(Theme::herder(Mode::Dark), Theme::default());
        assert_ne!(Theme::herder(Mode::Dark), Theme::herder(Mode::Light));
    }

    #[test]
    fn herder_takes_the_apps_roles() {
        // The values of apple/HerderKit's Theme.swift, so the TUI and the apps read alike.
        let dark = Theme::herder(Mode::Dark);
        assert_eq!(dark.background, Color::Rgb(0x16, 0x16, 0x16));
        assert_eq!(dark.background_panel, Color::Rgb(0x26, 0x26, 0x26));
        assert_eq!(dark.background_element, Color::Rgb(0x2e, 0x2e, 0x2e));
        assert_eq!(dark.text, Color::Rgb(0xf2, 0xf2, 0xf2));
        assert_eq!(dark.text_secondary, Color::Rgb(0x9a, 0x9a, 0x9a));
        assert_eq!(dark.text_muted, Color::Rgb(0x80, 0x80, 0x80));
        assert_eq!(dark.primary, Color::Rgb(0x0a, 0x84, 0xff));
        assert_eq!(dark.attention, Color::Rgb(0xff, 0x9f, 0x0a));
        assert_eq!(dark.danger, Color::Rgb(0xff, 0x45, 0x3a));
        let light = Theme::herder(Mode::Light);
        assert_eq!(light.background, Color::Rgb(0xff, 0xff, 0xff));
        assert_eq!(light.primary, Color::Rgb(0x00, 0x7a, 0xff));
        for theme in [&dark, &light] {
            // Needs you is the one coloured state; a failed state and a destructive action
            // alike red; working, waiting and done secondary, idle tertiary.
            assert_eq!(theme.state(State::NeedsYou), theme.warning);
            for state in [State::Running, State::Waiting, State::Done] {
                assert_eq!(theme.state(state), theme.text_secondary, "{state:?}");
            }
            assert_eq!(theme.state(State::Idle), theme.text_muted);
            assert_eq!(theme.state(State::Error), theme.error);
            assert_eq!(theme.danger, theme.error);
            assert_eq!(theme.info, theme.primary);
            assert_eq!(theme.markdown_text, theme.text);
            // Merged, a limit running low or reached: neutral, as none needs an answer.
            assert_eq!(theme.pr_merged, theme.text_secondary);
            assert_eq!(theme.usage_high, theme.text_secondary);
            assert_eq!(theme.usage(100), theme.text_secondary);
        }
    }

    #[test]
    fn ansi_maps_the_roles_to_the_16_colours() {
        let ansi = Theme::ansi();
        assert_eq!(ansi.primary, Color::LightBlue);
        assert_eq!(ansi.attention, Color::Yellow);
        assert_eq!(ansi.state(State::Running), Color::Reset);
        assert_eq!(ansi.state(State::Done), Color::Reset);
        assert_eq!(ansi.usage(100), Color::Reset);
        assert_eq!(ansi.state(State::Waiting), Color::DarkGray);
        assert_eq!(ansi.state(State::Error), Color::Red);
        assert_eq!(ansi.danger, Color::Red);
        assert_eq!(ansi.text_muted, Color::DarkGray);
        assert_eq!(ansi.background, Color::Reset);
        assert_eq!(ansi.background_element, Color::Reset);
    }

    #[test]
    fn depth_follows_the_environment() {
        let detect = Depth::detect;
        assert_eq!(detect(None, Some("truecolor"), None), Depth::True);
        assert_eq!(detect(None, Some("24bit"), Some("xterm")), Depth::True);
        assert_eq!(detect(None, None, Some("xterm-256color")), Depth::Indexed);
        assert_eq!(detect(None, None, Some("tmux-256color")), Depth::Indexed);
        assert_eq!(detect(None, None, Some("xterm")), Depth::Ansi);
        assert_eq!(detect(None, None, None), Depth::Ansi);
        // NO_COLOR wins when set to anything but empty.
        assert_eq!(detect(Some("1"), Some("truecolor"), None), Depth::None);
        assert_eq!(detect(Some(""), Some("truecolor"), None), Depth::True);
        assert_eq!(Theme::choose(None, Depth::True), "herder");
        assert_eq!(Theme::choose(None, Depth::Indexed), "herder");
        assert_eq!(Theme::choose(None, Depth::Ansi), "ansi");
        assert_eq!(Theme::choose(Some("herder"), Depth::Ansi), "herder");
    }

    #[test]
    fn indexed_takes_the_nearest_of_the_256() {
        assert_eq!(indexed(Color::Rgb(0, 0, 0)), Color::Indexed(16));
        assert_eq!(indexed(Color::Rgb(255, 255, 255)), Color::Indexed(231));
        assert_eq!(indexed(Color::Rgb(0x11, 0x11, 0x11)), Color::Indexed(233));
        assert_eq!(indexed(Color::Rgb(0xed, 0xed, 0xed)), Color::Indexed(255));
        assert_eq!(indexed(Color::Rgb(255, 0, 0)), Color::Indexed(196));
        assert_eq!(indexed(Color::Reset), Color::Reset);
        assert_eq!(indexed(Color::Red), Color::Red);
        let theme = Theme::herder(Mode::Dark).at(Depth::Indexed);
        assert_eq!(theme.background, Color::Indexed(233));
        // Roles that differ stay apart.
        assert_ne!(theme.primary, theme.success);
        assert_ne!(theme.attention, theme.error);
        assert_ne!(theme.text, theme.text_muted);
        assert_eq!(Theme::herder(Mode::Dark).at(Depth::None), Theme::default());
        assert_eq!(Theme::ansi().at(Depth::Indexed), Theme::ansi());
    }

    /// WCAG relative luminance of an sRGB colour.
    fn luminance(color: Color) -> f64 {
        let Color::Rgb(r, g, b) = color else {
            panic!("{color:?} is not RGB");
        };
        let linear = |c: u8| {
            let c = f64::from(c) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    }

    fn contrast(a: Color, b: Color) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn herder_is_readable() {
        for mode in [Mode::Dark, Mode::Light] {
            let theme = Theme::herder(mode);
            for bg in [
                theme.background,
                theme.background_panel,
                theme.background_element,
            ] {
                let text = contrast(theme.text, bg);
                assert!(text >= 4.5, "{mode:?} text on {bg:?}: {text:.2}");
                for (name, fg) in [
                    ("primary", theme.primary),
                    ("attention", theme.attention),
                    ("error", theme.error),
                    ("warning", theme.warning),
                    ("success", theme.success),
                    ("info", theme.info),
                    ("textSecondary", theme.text_secondary),
                    ("textMuted", theme.text_muted),
                ] {
                    let ratio = contrast(fg, bg);
                    assert!(ratio >= 3.0, "{mode:?} {name} on {bg:?}: {ratio:.2}");
                }
            }
            // A solid badge: white on the system blue, bold, as the Mac's default button
            // draws it; WCAG's bar for bold text.
            let badge = contrast(theme.selected_list_item_text, theme.primary);
            assert!(badge >= 3.0, "{mode:?} badge: {badge:.2}");
        }
    }

    #[test]
    fn values_resolve_through_defs_tokens_modes_and_indexes() {
        let json = r##"{
            "defs": { "blue": "#0000ff" },
            "theme": {
                "primary": { "dark": "blue", "light": "#ffffff" },
                "secondary": "primary", "accent": 13, "error": 1, "warning": 3,
                "success": 2, "info": 200, "text": "none", "textMuted": 8,
                "background": "none", "backgroundPanel": "none",
                "backgroundElement": "none", "border": 8
            }
        }"##;
        let dark = Theme::parse(json, Mode::Dark).unwrap();
        assert_eq!(dark.primary, Color::Rgb(0, 0, 255));
        assert_eq!(dark.secondary, Color::Rgb(0, 0, 255));
        assert_eq!(dark.accent, Color::LightMagenta);
        assert_eq!(dark.info, Color::Indexed(200));
        // Left out: the fallbacks.
        assert_eq!(dark.attention, Color::LightMagenta);
        assert_eq!(dark.border_active, dark.primary);
        let light = Theme::parse(json, Mode::Light).unwrap();
        assert_eq!(light.primary, Color::Rgb(255, 255, 255));
    }

    #[test]
    fn broken_themes_say_why() {
        let error = |json: &str| format!("{:#}", Theme::parse(json, Mode::Dark).unwrap_err());
        assert!(error("{").contains("not JSON"));
        assert!(error(r#"{"theme": {}}"#).contains("no `primary`"));
        let cyclic = r#"{"theme": {"primary": "secondary", "secondary": "primary"}}"#;
        assert!(
            error(cyclic).contains("refers to itself"),
            "{}",
            error(cyclic)
        );
        let bad = r##"{"theme": {"primary": "#12"}}"##;
        assert!(error(bad).contains("not a #rrggbb"), "{}", error(bad));
    }

    #[test]
    fn user_themes_load_from_the_config_dir() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("themes")).unwrap();
        std::fs::write(dir.path().join("themes/mine.json"), ANSI).unwrap();
        assert_eq!(
            Theme::load("mine", Mode::Dark, dir.path()).unwrap(),
            Theme::ansi()
        );
        assert!(Theme::load("missing", Mode::Dark, dir.path()).is_err());
        assert_eq!(
            Theme::load("herder", Mode::Light, dir.path()).unwrap(),
            Theme::herder(Mode::Light)
        );
    }

    #[test]
    fn modes_parse_and_detect() {
        assert_eq!(Mode::detect(Some("0;15")), Mode::Light);
        assert_eq!(Mode::detect(Some("15;0")), Mode::Dark);
        assert_eq!(Mode::detect(None), Mode::Dark);
        assert_eq!(Mode::parse("auto"), Some(None));
        assert_eq!(Mode::parse("light"), Some(Some(Mode::Light)));
    }
}
