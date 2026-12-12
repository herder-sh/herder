//! The design system's components for the GTK app (`apple/HerderKit/DESIGN.md`). The Mac
//! draws System Settings' look; here it is libadwaita's own: groups of rows in boxed lists
//! (`adw::PreferencesGroup`, `adw::ActionRow`), the system accent on the one suggested action,
//! `.destructive-action` for a removal, the stock sidebar and header bar. What libadwaita has
//! no widget for (a scope tag, a status dot, a usage meter) is built here and styled by the
//! `ds-` classes in `style.css`. `herder-gtk --design-gallery` opens [`gallery_window`], which
//! draws real screens with them: Providers, a hub login's removal, a session, Machines.

use adw::prelude::*;
use gtk::{glib, pango};

use crate::name_label::NameLabel;

/// A button's role: one `Primary` per view (libadwaita's suggested action); `Danger` opens a
/// removal ("Remove…"), a plain button with its label in libadwaita's `error` colour;
/// `DangerSolid` carries it out (`.destructive-action`), inside [`confirm_destructive`] only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Secondary,
    Ghost,
    Danger,
    DangerSolid,
}

/// A button with a text label.
pub fn button(label: &str, kind: Kind) -> gtk::Button {
    let button = gtk::Button::with_label(label);
    button.set_valign(gtk::Align::Center);
    match kind {
        Kind::Primary => button.add_css_class("suggested-action"),
        Kind::Secondary => {}
        Kind::Ghost => button.add_css_class("flat"),
        Kind::Danger => red_label(&button, true),
        Kind::DangerSolid => button.add_css_class("destructive-action"),
    }
    button
}

/// Puts a button's label, not the button, in the `error` colour: libadwaita fills a button
/// from its own colour, so a red button would be tinted.
fn red_label(button: &gtk::Button, red: bool) {
    if let Some(label) = button.child() {
        if red {
            label.add_css_class("error");
        } else {
            label.remove_css_class("error");
        }
    }
}

/// A flat button that is only an icon; `tooltip` is its tooltip and its accessible name.
pub fn icon_button(icon: &str, tooltip: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.add_css_class("flat");
    button.set_valign(gtk::Align::Center);
    button.set_tooltip_text(Some(tooltip));
    button.update_property(&[gtk::accessible::Property::Label(tooltip)]);
    button
}

/// The meaning a badge, a status or a callout carries: the colour of its dot or glyph only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Info,
    Success,
    Warning,
    Danger,
}

impl Tone {
    fn class(self) -> &'static str {
        match self {
            Tone::Neutral => "neutral",
            Tone::Info => "info",
            Tone::Success => "success",
            Tone::Warning => "warning",
            Tone::Danger => "danger",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Tone::Neutral | Tone::Info => "dialog-information-symbolic",
            Tone::Success => "object-select-symbolic",
            Tone::Warning => "dialog-warning-symbolic",
            Tone::Danger => "dialog-error-symbolic",
        }
    }
}

fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    for class in classes {
        label.add_css_class(class);
    }
    label
}

/// `text` as an identifier (an email, a host, a path): a line breaks only after its "@", "."
/// or "/" (in an email only after its "@", so its domain stays whole), never at a hyphen
/// inside it and never right after a leading "~/" or "/". A word
/// joiner goes on each side of every other character that is not a letter, a digit or a
/// space, and a zero-width space after each break point. Only for display, never for text a
/// user copies or types.
/// Where a name may be longer than a line, use [`NameLabel`](crate::name_label::NameLabel),
/// which falls back to [`breakable`].
pub fn unbroken(text: &str) -> String {
    joined(text, &['@', '.'], text.contains('@'))
}

/// `text` as an identifier too long to keep whole: a line may break after any "-", "_", "@",
/// "." or "/", never before one, so a part never starts with its separator.
pub fn breakable(text: &str) -> String {
    joined(text, &['-', '_', '@', '.'], false)
}

/// Joins every character that is not a letter, a digit or a space to its neighbours, and lets
/// a line break after `breaks` and after "/" (not after a leading "/" or "~/"); in an `email`
/// not after ".".
fn joined(text: &str, breaks: &[char], email: bool) -> String {
    let mut out = String::new();
    let mut previous: Option<char> = None;
    for character in text.chars() {
        if character.is_alphanumeric() || character.is_whitespace() {
            out.push(character);
        } else if (breaks.contains(&character) || character == '/')
            && !(character == '/' && matches!(previous, None | Some('~')))
            && !(character == '.' && email)
        {
            out.push('\u{2060}');
            out.push(character);
            out.push('\u{200B}');
        } else {
            out.push('\u{2060}');
            out.push(character);
            out.push('\u{2060}');
        }
        previous = Some(character);
    }
    out
}

fn wrapped(text: &str, classes: &[&str]) -> gtk::Label {
    let label = label(text, classes);
    label.set_wrap(true);
    label.set_wrap_mode(pango::WrapMode::WordChar);
    label
}

fn row(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, spacing)
}

fn column(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

/// A small fact in a quiet grey outline pill; `tone` colours only its icon.
pub fn badge(text: &str, icon: Option<&str>, tone: Tone) -> gtk::Box {
    let badge = row(4);
    badge.add_css_class("ds-badge");
    badge.set_valign(gtk::Align::Center);
    badge.set_halign(gtk::Align::Start);
    if let Some(icon) = icon {
        let image = gtk::Image::from_icon_name(icon);
        image.add_css_class(tone.class());
        badge.append(&image);
    }
    badge.append(&gtk::Label::new(Some(text)));
    badge
}

/// A state: a dot in the tone's colour and a word, no pill ("● Connected").
pub fn status(text: &str, tone: Tone) -> gtk::Box {
    let chip = row(6);
    chip.set_valign(gtk::Align::Center);
    let dot = row(0);
    dot.add_css_class("ds-dot");
    dot.add_css_class(tone.class());
    dot.set_valign(gtk::Align::Center);
    chip.append(&dot);
    chip.append(&label(text, &["ds-status"]));
    chip
}

/// Where something lives, and so what a change to it reaches: a hub (every machine on it), each
/// of the user's machines, one machine, one bot on a machine, or this device. A hub login and a
/// machine login with one email each carry a [`scope_tag`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    /// On a hub, so on every machine connected to it; its name, empty when not known.
    Hub(String),
    /// On each of the user's machines.
    AllMachines,
    /// On one machine; its name.
    Machine(String),
    /// On one bot: its name, then its machine's.
    Bot(String, String),
    /// On the device in hand only.
    Device,
}

impl Scope {
    /// Whether a change here reaches more than one machine.
    pub fn is_fleet_wide(&self) -> bool {
        matches!(self, Scope::Hub(_) | Scope::AllMachines)
    }

    /// The tag's text: "Hub · all machines", "trash-can-01".
    pub fn tag(&self) -> String {
        match self {
            Scope::Hub(_) => "Hub · all machines".to_owned(),
            Scope::AllMachines => "All your machines".to_owned(),
            Scope::Machine(name) => name.clone(),
            Scope::Bot(name, machine) => format!("{name} on {machine}"),
            Scope::Device => "This device".to_owned(),
        }
    }

    /// The place, after "from" or "on": "hub studio", "trash-can-01".
    pub fn place(&self) -> String {
        match self {
            Scope::Hub(name) if name.is_empty() => "the hub".to_owned(),
            Scope::Hub(name) => format!("hub {name}"),
            Scope::AllMachines => "all your machines".to_owned(),
            Scope::Machine(name) => name.clone(),
            Scope::Bot(name, _) => format!("bot {name}"),
            Scope::Device => "this device".to_owned(),
        }
    }

    /// What a change here reaches: "every machine on hub studio", "only trash-can-01".
    pub fn reach(&self) -> String {
        match self {
            Scope::Hub(_) => format!("every machine on {}", self.place()),
            Scope::AllMachines => "every machine you own".to_owned(),
            Scope::Machine(name) => format!("only {name}"),
            Scope::Bot(name, machine) => format!("only bot {name} on {machine}"),
            Scope::Device => "only this device".to_owned(),
        }
    }

    fn icon(&self) -> &'static str {
        match self {
            Scope::Hub(_) => "herder-hub-symbolic",
            Scope::AllMachines => "view-grid-symbolic",
            Scope::Machine(_) => "computer-symbolic",
            Scope::Bot(..) => "user-available-symbolic",
            Scope::Device => "video-display-symbolic",
        }
    }
}

/// A [`Scope`] as a tag: its own icon and words, so a hub login and a machine login never look
/// alike; the icon is grey for every scope, as colour is kept for state. Its tooltip spells
/// out the reach.
pub fn scope_tag(scope: &Scope) -> gtk::Box {
    let tag = badge(&unbroken(&scope.tag()), Some(scope.icon()), Tone::Neutral);
    tag.set_tooltip_text(Some(&format!(
        "On {}: reaches {}",
        scope.place(),
        scope.reach()
    )));
    tag
}

/// A thin usage meter and its percentage: neutral, amber from 70%, red from 90%.
pub fn usage(percent: u32) -> gtk::Box {
    let meter = row(6);
    meter.set_valign(gtk::Align::Center);
    let track = row(0);
    track.add_css_class("ds-track");
    track.set_size_request(44, 4);
    track.set_valign(gtk::Align::Center);
    let fill = row(0);
    fill.add_css_class("ds-fill");
    if percent >= 90 {
        fill.add_css_class("full");
    } else if percent >= 70 {
        fill.add_css_class("high");
    }
    let width = i32::try_from(44 * percent.min(100) / 100).unwrap_or(44);
    fill.set_size_request(width, 4);
    fill.set_halign(gtk::Align::Start);
    track.append(&fill);
    meter.append(&track);
    let figure = label(&format!("{percent}%"), &["ds-status", "numeric"]);
    figure.set_width_chars(4);
    figure.set_xalign(1.0);
    meter.append(&figure);
    meter
}

/// A row's leading mark: a glyph or an initial on a round neutral tile.
pub fn mark(icon: Option<&str>, initial: &str) -> gtk::Widget {
    let tile: gtk::Widget = match icon {
        Some(icon) => gtk::Image::from_icon_name(icon).upcast(),
        None => {
            let letter = label(initial, &["ds-initial"]);
            letter.set_xalign(0.5);
            letter.upcast()
        }
    };
    tile.add_css_class("ds-mark");
    tile.set_size_request(32, 32);
    tile.set_valign(gtk::Align::Center);
    tile
}

/// A provider's logo in its brand colour on a row's round tile, as the Mac's `ProviderMark`;
/// the provider's initial where herder has no logo.
pub fn provider_mark(provider: &str) -> gtk::Widget {
    let logo = crate::provider_logos::PATHS
        .iter()
        .find(|(name, _)| *name == provider)
        .zip(crate::theme::provider_colour(provider))
        .and_then(|((_, path), colour)| logo_texture(path, colour, 17));
    let Some(texture) = logo else {
        return mark(
            None,
            &provider
                .chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string(),
        );
    };
    let tile = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    tile.add_css_class("ds-mark");
    tile.set_size_request(32, 32);
    tile.set_valign(gtk::Align::Center);
    let image = gtk::Image::from_paintable(Some(&texture));
    image.set_pixel_size(17);
    image.set_hexpand(true);
    image.set_halign(gtk::Align::Center);
    tile.append(&image);
    // The image centres in the tile, which keeps to its size in the row.
    tile.set_hexpand(false);
    tile.upcast()
}

/// A 24×24 `path` filled with `colour`, drawn at twice `size` for a sharp mark on HiDPI.
fn logo_texture(path: &str, colour: &str, size: i32) -> Option<gtk::gdk::Texture> {
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><path fill=\"{colour}\" d=\"{path}\"/></svg>"
    );
    let loader = gtk::gdk_pixbuf::PixbufLoader::with_type("svg").ok()?;
    loader.set_size(size * 2, size * 2);
    loader.write(svg.as_bytes()).ok()?;
    loader.close().ok()?;
    loader
        .pixbuf()
        .map(|pixbuf| gtk::gdk::Texture::for_pixbuf(&pixbuf))
}

/// A row of a group: the title, a second line, a leading mark and trailing widgets, as
/// libadwaita's action row. `opens` adds the chevron of a row with a page of its own.
pub fn data_row(
    title: &str,
    subtitle: &str,
    prefix: &impl IsA<gtk::Widget>,
    suffixes: &[gtk::Widget],
    opens: bool,
) -> adw::ActionRow {
    let second = (!subtitle.is_empty()).then(|| {
        let second = label(subtitle, &["ds-row-subtitle"]);
        second.set_ellipsize(pango::EllipsizeMode::End);
        second.upcast()
    });
    row_of(title, second, Some(prefix.upcast_ref()), suffixes, opens)
}

/// A row whose second line is a state: a dot in `tone`'s colour, when it has one, then the
/// text, as [`status`] draws one; otherwise as [`data_row`], its mark optional.
pub fn status_row(
    title: &str,
    status: &str,
    tone: Option<Tone>,
    prefix: Option<&gtk::Widget>,
    suffixes: &[gtk::Widget],
    opens: bool,
) -> adw::ActionRow {
    let second = (!status.is_empty()).then(|| {
        let second = row(5);
        if let Some(tone) = tone {
            let dot = row(0);
            dot.add_css_class("ds-dot");
            dot.add_css_class(tone.class());
            dot.set_valign(gtk::Align::Center);
            second.append(&dot);
        }
        let text = label(status, &["ds-row-subtitle"]);
        text.set_ellipsize(pango::EllipsizeMode::End);
        second.append(&text);
        second.upcast()
    });
    row_of(title, second, prefix, suffixes, opens)
}

fn row_of(
    title: &str,
    second: Option<gtk::Widget>,
    prefix: Option<&gtk::Widget>,
    suffixes: &[gtk::Widget],
    opens: bool,
) -> adw::ActionRow {
    let row = adw::ActionRow::new();
    // The title and subtitle of the row's own, with the title a NameLabel: a name moves whole
    // to the next line, and breaks between its parts only when it is longer than a line.
    let text = column(2);
    text.set_hexpand(true);
    text.set_valign(gtk::Align::Center);
    text.set_margin_top(6);
    text.set_margin_bottom(6);
    text.append(&NameLabel::new(title, &["ds-row-title"]));
    if let Some(second) = second {
        text.append(&second);
    }
    // The row is read by its name, as one with a title of its own would be.
    row.upcast_ref::<gtk::Widget>()
        .update_property(&[gtk::accessible::Property::Label(title)]);
    // Each prefix goes before the last one added, so the mark comes after the text here.
    row.add_prefix(&text);
    if let Some(prefix) = prefix {
        row.add_prefix(prefix);
    }
    for suffix in suffixes {
        row.add_suffix(suffix);
    }
    if opens {
        row.set_activatable(true);
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    }
    row
}

/// What a row's ⋯ menu removes, and how it opens the removal.
pub type Removal<'a> = (&'a str, Box<dyn Fn(&gtk::Button)>);

/// The ⋯ menu of a row's other actions, the removal last, in red.
pub fn row_menu(items: &[&str], remove: Option<Removal>) -> gtk::MenuButton {
    let list = column(0);
    for item in items {
        let entry = button(item, Kind::Ghost);
        entry.set_halign(gtk::Align::Fill);
        list.append(&entry);
    }
    if let Some((title, open)) = remove {
        list.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let entry = button(title, Kind::Danger);
        entry.add_css_class("flat");
        entry.set_halign(gtk::Align::Fill);
        entry.connect_clicked(move |entry| open(entry));
        list.append(&entry);
    }
    let popover = gtk::Popover::new();
    popover.set_child(Some(&list));
    let menu = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .popover(&popover)
        .valign(gtk::Align::Center)
        .tooltip_text("More")
        .build();
    menu.add_css_class("flat");
    menu
}

/// A group of rows under its title, at most one small action in its header.
pub fn group(title: &str, action: Option<&gtk::Button>) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder().title(title).build();
    if let Some(action) = action {
        group.set_header_suffix(Some(action));
    }
    group
}

/// A message in the flow of a page, on a plain card with its tone only in its glyph; its
/// actions carry the fix.
pub fn callout(tone: Tone, title: &str, message: &str, actions: &[gtk::Button]) -> gtk::Box {
    let callout = row(12);
    callout.add_css_class("card");
    callout.add_css_class("ds-callout");
    let icon = gtk::Image::from_icon_name(tone.icon());
    icon.add_css_class(tone.class());
    icon.set_valign(gtk::Align::Start);
    callout.append(&icon);
    let text = column(4);
    text.set_hexpand(true);
    text.append(&wrapped(title, &["heading"]));
    if !message.is_empty() {
        text.append(&wrapped(message, &["dim-label"]));
    }
    if !actions.is_empty() {
        let buttons = row(8);
        buttons.set_margin_top(6);
        for action in actions {
            buttons.append(action);
        }
        text.append(&buttons);
    }
    callout.append(&text);
    callout
}

/// A removal stated in full: what goes, where from, what that reaches, what happens with it,
/// and whether it can be undone. Every removal asks through [`confirm_destructive`].
#[derive(Clone, Debug)]
pub struct DestructiveAction {
    /// "Remove", "Delete", "Forget".
    pub verb: String,
    /// What kind of thing, lowercase: "Claude login", "machine".
    pub object: String,
    /// The thing itself, as the user knows it; the name typed to confirm.
    pub identity: String,
    /// A second name that tells it from a namesake, as a quiet line under it: a label, when
    /// two logins share an email. Never a file name or an internal id; empty unless needed.
    pub detail: String,
    pub scope: Scope,
    /// "from" or "on".
    pub preposition: String,
    /// What happens with it, a sentence each, under the question.
    pub consequences: Vec<String>,
    /// How to get it back; `None` when it cannot be undone.
    pub recovery: Option<String>,
    /// What is lost for good, beside the red glyph when `recovery` is `None`; `None` says
    /// herder can't bring it back.
    pub irreversible: Option<String>,
}

impl DestructiveAction {
    /// Whether the user must type `identity`: when it cannot be undone or reaches more than
    /// one machine.
    pub fn needs_typing(&self) -> bool {
        self.recovery.is_none() || self.scope.is_fleet_wide()
    }

    /// What is lost for good, when it cannot be undone.
    pub fn irreversible_message(&self) -> String {
        self.irreversible
            .clone()
            .unwrap_or_else(|| "herder can’t bring it back once it’s gone.".to_owned())
    }

    /// The question, naming only what is removed: "Remove this Claude login?". The thing itself
    /// and where it goes from are each said once, in the facts under it.
    pub fn title(&self) -> String {
        format!("{} this {}?", self.verb, self.object)
    }

    /// The button that carries it out names the scope again: "Remove from trash-can-01".
    pub fn confirm_title(&self) -> String {
        format!("{} {} {}", self.verb, self.preposition, self.scope.place())
    }

    /// Whether `typed` confirms it: its identity, ignoring case and surrounding spaces.
    pub fn confirms(&self, typed: &str) -> bool {
        !self.needs_typing() || typed.trim().eq_ignore_ascii_case(&self.identity)
    }
}

/// The confirmation's content and its two buttons, the confirm one waiting until the name is
/// typed where it must be.
pub struct Confirmation {
    pub root: gtk::Box,
    pub cancel: gtk::Button,
    pub confirm: gtk::Button,
    /// Where the name is typed, when it must be.
    pub entry: Option<adw::EntryRow>,
}

/// Arms the removal's button once it can act: solid red (`.destructive-action`) then; until
/// then an insensitive plain button whose red label stays readable.
fn arm(confirm: &gtk::Button, ready: bool) {
    confirm.set_sensitive(ready);
    red_label(confirm, !ready);
    if ready {
        confirm.remove_css_class("ds-waiting");
        confirm.add_css_class("destructive-action");
    } else {
        confirm.remove_css_class("destructive-action");
        confirm.add_css_class("ds-waiting");
    }
}

/// A fact of the confirmation: its key and value as a row of a boxed list.
fn fact(key: &str, value: &impl IsA<gtk::Widget>) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(key)
        .use_markup(false)
        .build();
    row.add_suffix(value);
    row
}

/// Builds the confirmation for `action`, as [`confirm_destructive`] shows it.
pub fn confirmation(action: &DestructiveAction) -> Confirmation {
    let root = column(16);
    root.set_margin_top(20);
    root.set_margin_bottom(20);
    root.set_margin_start(20);
    root.set_margin_end(20);
    let head = column(4);
    let title = wrapped(&action.title(), &["title-4"]);
    title.set_max_width_chars(46);
    head.append(&title);
    for line in &action.consequences {
        head.append(&wrapped(line, &["dim-label"]));
    }
    root.append(&head);

    let facts = gtk::ListBox::new();
    facts.add_css_class("boxed-list");
    facts.set_selection_mode(gtk::SelectionMode::None);
    // What goes and where from, a fact each, each said once; every value drawn alike.
    let name = NameLabel::new(&action.identity, &[]);
    name.set_xalign(1.0);
    // As wide as the name, up to 28 characters, so a short one never wraps.
    let chars = i32::try_from(action.identity.chars().count())
        .unwrap_or(28)
        .min(28);
    for label in name.labels() {
        label.set_width_chars(chars);
        label.set_max_width_chars(28);
    }
    name.set_valign(gtk::Align::Center);
    let object = fact(&capitalized(&action.object), &name);
    if !action.detail.is_empty() {
        object.set_subtitle(&action.detail);
    }
    facts.append(&object);
    let place = row(6);
    place.set_valign(gtk::Align::Center);
    let glyph = gtk::Image::from_icon_name(action.scope.icon());
    glyph.add_css_class("dim-label");
    place.append(&glyph);
    let reach = NameLabel::new(&capitalized(&action.scope.reach()), &[]);
    reach.set_xalign(1.0);
    place.append(&reach);
    facts.append(&fact("Where", &place));
    root.append(&facts);

    let undo = row(8);
    let (icon, tone, lead, message) = match &action.recovery {
        Some(recovery) => (
            "edit-undo-symbolic",
            Tone::Neutral,
            "Can be undone.",
            recovery.clone(),
        ),
        None => (
            "dialog-warning-symbolic",
            Tone::Danger,
            "This can’t be undone.",
            action.irreversible_message(),
        ),
    };
    let glyph = gtk::Image::from_icon_name(icon);
    glyph.add_css_class(tone.class());
    glyph.set_valign(gtk::Align::Start);
    undo.append(&glyph);
    let text = wrapped("", &["ds-undo"]);
    text.set_markup(&format!(
        "<b>{}</b> {}",
        glib::markup_escape_text(lead),
        glib::markup_escape_text(&message)
    ));
    text.set_hexpand(true);
    undo.append(&text);
    root.append(&undo);

    let confirm = button(&action.confirm_title(), Kind::DangerSolid);
    let mut typed = None;
    if action.needs_typing() {
        let field = gtk::ListBox::new();
        field.add_css_class("boxed-list");
        field.set_selection_mode(gtk::SelectionMode::None);
        let entry = adw::EntryRow::builder()
            .title(format!("Type {} to confirm", action.identity))
            .use_markup(false)
            .build();
        entry.add_css_class("monospace");
        field.append(&entry);
        root.append(&field);
        arm(&confirm, false);
        let action = action.clone();
        let target = confirm.clone();
        entry.connect_changed(move |entry| arm(&target, action.confirms(&entry.text())));
        typed = Some(entry);
    }
    let cancel = button("Cancel", Kind::Secondary);
    let footer = row(8);
    footer.set_halign(gtk::Align::End);
    footer.set_margin_top(4);
    footer.append(&cancel);
    footer.append(&confirm);
    root.append(&footer);
    Confirmation {
        root,
        cancel,
        confirm,
        entry: typed,
    }
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// Asks before `action` is carried out, in a dialog over `parent`: Escape and Cancel close
/// it; `perform` runs only from the red button that names the scope.
pub fn confirm_destructive(
    parent: &impl IsA<gtk::Widget>,
    action: &DestructiveAction,
    perform: impl Fn() + 'static,
) {
    let view = confirmation(action);
    let dialog = adw::Dialog::builder()
        .title(action.title())
        .content_width(460)
        .child(&view.root)
        .build();
    let closing = dialog.clone();
    view.cancel.connect_clicked(move |_| {
        closing.close();
    });
    let closing = dialog.clone();
    view.confirm.connect_clicked(move |_| {
        perform();
        closing.close();
    });
    // Focus starts where it is safe: the name's field when it must be typed, else Cancel.
    match &view.entry {
        Some(entry) => dialog.set_focus(Some(entry)),
        None => dialog.set_focus(Some(&view.cancel)),
    }
    dialog.present(Some(parent));
}

// ---- The gallery: real screens built from the components. ----

const IRREVERSIBLE: &str =
    "The sign-in is deleted. Someone has to sign in to Claude again to use it.";

/// The removal of the gallery's hub login: every machine on the hub, and for good.
fn hub_removal() -> DestructiveAction {
    DestructiveAction {
        verb: "Remove".to_owned(),
        object: "Claude login".to_owned(),
        identity: "ops@example.com".to_owned(),
        detail: String::new(),
        scope: Scope::Hub("studio".to_owned()),
        preposition: "from".to_owned(),
        consequences: vec!["Sessions using it move to the hub’s other logins.".to_owned()],
        recovery: None,
        irreversible: Some(IRREVERSIBLE.to_owned()),
    }
}

/// A window of the gallery: the stock sidebar beside a page under its header bar.
fn window(
    title: &str,
    selected: i32,
    actions: &[gtk::Widget],
    content: &impl IsA<gtk::Widget>,
) -> adw::NavigationSplitView {
    let sections = gtk::ListBox::new();
    sections.add_css_class("navigation-sidebar");
    for (name, icon) in [
        ("Sessions", "utilities-terminal-symbolic"),
        ("Machines", "computer-symbolic"),
        ("Providers", "system-users-symbolic"),
        ("Hub", "herder-hub-symbolic"),
        ("Bots", "herder-bots-symbolic"),
    ] {
        let line = row(10);
        line.append(&gtk::Image::from_icon_name(icon));
        line.append(&label(name, &[]));
        sections.append(&line);
    }
    sections.select_row(sections.row_at_index(selected).as_ref());
    let sidebar = adw::ToolbarView::new();
    let sidebar_bar = adw::HeaderBar::new();
    sidebar_bar.set_title_widget(Some(&adw::WindowTitle::new("herder", "")));
    sidebar.add_top_bar(&sidebar_bar);
    sidebar.set_content(Some(&sections));

    let page = adw::ToolbarView::new();
    let bar = adw::HeaderBar::new();
    bar.set_title_widget(Some(&adw::WindowTitle::new(title, "")));
    for action in actions.iter().rev() {
        bar.pack_end(action);
    }
    page.add_top_bar(&bar);
    page.set_content(Some(content));

    let split = adw::NavigationSplitView::new();
    // Its content is see-through to the window; drawn on its own, it takes the window's ground.
    split.add_css_class("background");
    split.set_min_sidebar_width(200.0);
    split.set_max_sidebar_width(220.0);
    split.set_sidebar(Some(&adw::NavigationPage::new(&sidebar, "herder")));
    split.set_content(Some(&adw::NavigationPage::new(&page, title)));
    split
}

/// How an account stands: its usage, a word and its tone, or signed out.
enum Standing {
    Using(u32, &'static str, Tone),
    SignedOut,
}

/// A row of the gallery's Providers; `parent` wires its menu to open the real dialog.
fn account(
    (email, kind, provider): (&str, &str, &str),
    scope: Scope,
    standing: Standing,
    cli: &str,
    interactive: bool,
) -> adw::ActionRow {
    let mut suffixes: Vec<gtk::Widget> = vec![scope_tag(&scope).upcast()];
    let signed_out = matches!(standing, Standing::SignedOut);
    match standing {
        Standing::Using(percent, word, tone) => {
            suffixes.push(usage(percent).upcast());
            let state = status(word, tone);
            state.set_size_request(76, -1);
            suffixes.push(state.upcast());
        }
        // The state in the same last column as the other rows'; signing in again is in the
        // row's menu and the callout over the list, so the name keeps the row's width.
        Standing::SignedOut => {
            let state = status("Signed out", Tone::Warning);
            state.set_size_request(76, -1);
            suffixes.push(state.upcast());
        }
    }
    let remove = if scope.is_fleet_wide() {
        "Remove from hub…"
    } else {
        "Remove from this machine…"
    };
    let opener = interactive.then(|| {
        let open: Box<dyn Fn(&gtk::Button)> = Box::new(|from: &gtk::Button| {
            confirm_destructive(from, &hub_removal(), || {});
        });
        (remove, open)
    });
    let items: &[&str] = if signed_out {
        &["Sign in again…", "Rename…", "Copy email"]
    } else {
        &["Rename…", "Copy email"]
    };
    suffixes.push(row_menu(items, opener).upcast());
    data_row(
        email,
        &format!("{kind} · CLI {cli}"),
        &provider_mark(provider),
        &suffixes,
        false,
    )
}

fn providers(interactive: bool) -> gtk::Widget {
    let page = adw::PreferencesPage::new();
    let intro = adw::PreferencesGroup::builder()
        .description(
            "herder moves a session to the next account when one runs out. A hub login works \
             on every machine; a machine login only on its own.",
        )
        .build();
    page.add(&intro);
    let signed_out = adw::PreferencesGroup::new();
    signed_out.add(&callout(
        Tone::Warning,
        "sam@example.com is signed out",
        "Sessions skip it until someone signs in to Claude again.",
        &[button("Sign in again…", Kind::Secondary)],
    ));
    page.add(&signed_out);
    let claude = group("Claude", Some(&button("Add…", Kind::Secondary)));
    claude.add(&account(
        ("ops@example.com", "Hub login", "claude"),
        Scope::Hub("studio".to_owned()),
        Standing::Using(42, "In use", Tone::Success),
        "2.1.310",
        interactive,
    ));
    claude.add(&account(
        ("ops@example.com", "Machine login", "claude"),
        Scope::Machine("trash-can-01".to_owned()),
        Standing::Using(7, "Fallback", Tone::Neutral),
        "2.1.304",
        interactive,
    ));
    claude.add(&account(
        ("sam@example.com", "Hub login", "claude"),
        Scope::Hub("studio".to_owned()),
        Standing::SignedOut,
        "2.1.310",
        interactive,
    ));
    page.add(&claude);
    let codex = group("Codex", Some(&button("Add…", Kind::Secondary)));
    codex.add(&account(
        ("dev@example.com", "Machine login", "codex"),
        Scope::Machine("studio-mac".to_owned()),
        Standing::Using(86, "Ready", Tone::Success),
        "0.48.0",
        interactive,
    ));
    page.add(&codex);
    let gemini = group("Gemini", Some(&button("Add…", Kind::Secondary)));
    let none = adw::ActionRow::builder()
        .title("No Gemini accounts")
        .build();
    none.add_css_class("dim-label");
    gemini.add(&none);
    page.add(&gemini);
    window(
        "Providers",
        2,
        &[
            icon_button("view-refresh-symbolic", "Refresh usage").upcast(),
            button("Add account", Kind::Primary).upcast(),
        ],
        &page,
    )
    .upcast()
}

/// The hub login's removal over the Providers screen, drawn in place of its dialog.
fn removal_screen() -> gtk::Widget {
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&providers(false)));
    let scrim = column(0);
    scrim.add_css_class("ds-scrim");
    overlay.add_overlay(&scrim);
    let dialog = column(0);
    dialog.add_css_class("ds-dialog");
    dialog.append(&confirmation(&hub_removal()).root);
    let clamp = adw::Clamp::builder()
        .maximum_size(460)
        .tightening_threshold(460)
        .child(&dialog)
        .valign(gtk::Align::Start)
        .margin_top(64)
        .margin_start(220)
        .build();
    overlay.add_overlay(&clamp);
    overlay.upcast()
}

fn session() -> gtk::Widget {
    let content = column(16);
    content.set_margin_top(16);
    content.set_margin_bottom(16);
    content.set_margin_start(24);
    content.set_margin_end(24);
    let mine = wrapped(
        "The migration test fails about one run in five. Find out why and fix it.",
        &["ds-bubble"],
    );
    mine.set_halign(gtk::Align::End);
    mine.set_max_width_chars(48);
    content.append(&mine);
    content.append(&wrapped(
        "It races the index rebuild: the test reads before rebuild_index commits. I made it \
         wait for the rebuild’s event and ran it 200 times without a failure.",
        &[],
    ));
    let tool = row(8);
    tool.add_css_class("card");
    tool.add_css_class("ds-tool");
    tool.append(&gtk::Image::from_icon_name("utilities-terminal-symbolic"));
    let command = label(
        "cargo test -p herder-store migration",
        &["monospace", "dim-label"],
    );
    command.set_hexpand(true);
    tool.append(&command);
    tool.append(&status("Passed", Tone::Success));
    content.append(&tool);
    content.append(&callout(
        Tone::Warning,
        "Allow git push to origin?",
        "Pushes the branch fix-migration-race from ~/code/app on trash-can-01.",
        &[
            button("Allow", Kind::Primary),
            button("Deny", Kind::Secondary),
        ],
    ));
    let spacer = column(0);
    spacer.set_vexpand(true);
    content.append(&spacer);
    let composer = column(12);
    composer.add_css_class("card");
    composer.add_css_class("ds-composer");
    composer.append(&label("Reply to claude…", &["dim-label"]));
    let tools = row(6);
    tools.append(&badge("claude", None, Tone::Neutral));
    tools.append(&badge(
        "trash-can-01",
        Some("computer-symbolic"),
        Tone::Neutral,
    ));
    let gap = row(0);
    gap.set_hexpand(true);
    tools.append(&gap);
    let send = gtk::Button::from_icon_name("go-up-symbolic");
    send.add_css_class("circular");
    send.add_css_class("suggested-action");
    send.set_tooltip_text(Some("Send"));
    tools.append(&send);
    composer.append(&tools);
    content.append(&composer);
    let clamp = adw::Clamp::builder()
        .maximum_size(680)
        .child(&content)
        .build();
    window(
        "Fix the flaky migration test",
        0,
        &[
            status("Running", Tone::Info).upcast(),
            icon_button("view-more-symbolic", "More").upcast(),
        ],
        &clamp,
    )
    .upcast()
}

fn machines() -> gtk::Widget {
    let page = adw::PreferencesPage::new();
    let hub = group("Hub studio", None);
    for (name, detail, icon, word, tone) in [
        (
            "trash-can-01",
            "Linux · herder 0.21.0 · 4 sessions",
            "network-server-symbolic",
            "Connected",
            Tone::Success,
        ),
        (
            "studio-mac",
            "macOS · herder 0.21.0 · 2 sessions",
            "computer-symbolic",
            "Connected",
            Tone::Success,
        ),
        (
            "work-mbp",
            "macOS · last seen 12 min. ago",
            "computer-symbolic",
            "Offline",
            Tone::Danger,
        ),
    ] {
        hub.add(&data_row(
            name,
            detail,
            &mark(Some(icon), ""),
            &[status(word, tone).upcast()],
            true,
        ));
    }
    page.add(&hub);
    let here = group("This device", None);
    here.add(&data_row(
        "framework",
        "Linux · paired with hub studio",
        &mark(Some("video-display-symbolic"), ""),
        &[scope_tag(&Scope::Device).upcast()],
        false,
    ));
    page.add(&here);
    window(
        "Machines",
        1,
        &[button("Add machine", Kind::Primary).upcast()],
        &page,
    )
    .upcast()
}

/// The gallery's screens, each with its name and the height it is drawn at: Providers with
/// a hub login and a machine login of one email, the hub login's removal, a session and its
/// composer, Machines. `interactive` wires the rows' menus to open the real dialog.
pub fn screens(interactive: bool) -> Vec<(&'static str, gtk::Widget, i32, i32)> {
    vec![
        ("providers", providers(interactive), 1100, 640),
        ("removal", removal_screen(), 1100, 640),
        ("session", session(), 1100, 640),
        ("machines", machines(), 1100, 420),
        ("names", long_names(), 560, 360),
    ]
}

/// Names longer than a narrow window's line, beside a short one: each moves whole to the next
/// line when it fits there, and only one longer than a line breaks after a hyphen; none is cut.
fn long_names() -> gtk::Widget {
    let page = adw::PreferencesPage::new();
    let names = group("Long names", None);
    names.add(&data_row(
        "terminal-on-build-runner-eu-west-1-very-long-hostname-for-nightly-ci",
        "Linux · 1 session",
        &mark(Some("network-server-symbolic"), ""),
        &[status("Connected", Tone::Success).upcast()],
        true,
    ));
    names.add(&data_row(
        "platform-release-oncall-team@example.com",
        "Hub login · CLI 2.1.310",
        &provider_mark("claude"),
        &[scope_tag(&Scope::Hub("studio".to_owned())).upcast()],
        false,
    ));
    names.add(&data_row(
        "trash-can-01",
        "Linux · 4 sessions",
        &mark(Some("network-server-symbolic"), ""),
        &[status("Connected", Tone::Success).upcast()],
        true,
    ));
    page.add(&names);
    window("Machines", 1, &[], &page).upcast()
}

/// The screens one under another, as `herder-gtk --design-gallery` shows them.
pub fn gallery_window(app: &adw::Application) -> adw::ApplicationWindow {
    let all = column(24);
    for (_, screen, _, height) in screens(true) {
        screen.set_size_request(-1, height);
        all.append(&screen);
    }
    let scrolled = gtk::ScrolledWindow::new();
    scrolled.set_child(Some(&all));
    adw::ApplicationWindow::builder()
        .application(app)
        .title("herder design system")
        .default_width(1100)
        .default_height(900)
        .content(&scrolled)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn removal(scope: Scope, recovery: Option<&str>) -> DestructiveAction {
        DestructiveAction {
            recovery: recovery.map(str::to_owned),
            irreversible: None,
            consequences: Vec::new(),
            scope,
            ..hub_removal()
        }
    }

    #[test]
    fn a_fleet_wide_or_irreversible_removal_asks_for_the_name() {
        assert!(removal(Scope::Hub("studio".to_owned()), Some("Add it again.")).needs_typing());
        assert!(removal(Scope::Machine("a".to_owned()), None).needs_typing());
        assert!(!removal(Scope::Machine("a".to_owned()), Some("Add it again.")).needs_typing());
        let hub = removal(Scope::Hub("studio".to_owned()), None);
        assert!(!hub.confirms("") && !hub.confirms("ops") && hub.confirms(" OPS@example.com "));
    }

    #[test]
    fn an_irreversible_removal_says_what_is_lost() {
        let mut login = removal(Scope::Hub("studio".to_owned()), None);
        assert_eq!(
            login.irreversible_message(),
            "herder can’t bring it back once it’s gone."
        );
        login.irreversible = Some("The sign-in is deleted.".to_owned());
        assert_eq!(login.irreversible_message(), "The sign-in is deleted.");
    }

    #[test]
    fn a_removal_asks_about_the_object_and_its_button_names_the_scope() {
        let hub = removal(Scope::Hub("studio".to_owned()), None);
        assert_eq!(hub.title(), "Remove this Claude login?");
        assert_eq!(hub.confirm_title(), "Remove from hub studio");
        assert_eq!(
            Scope::Hub(String::new()).reach(),
            "every machine on the hub"
        );
        assert_eq!(
            Scope::Machine("trash-can-01".to_owned()).reach(),
            "only trash-can-01"
        );
        assert_eq!(Scope::Hub("studio".to_owned()).tag(), "Hub · all machines");
        assert_eq!(Scope::Device.reach(), "only this device");
        assert!(Scope::AllMachines.is_fleet_wide());
        assert_eq!(Scope::AllMachines.reach(), "every machine you own");
        assert!(!Scope::Device.is_fleet_wide());
        assert_eq!(capitalized("claude login"), "Claude login");
    }

    #[test]
    fn an_identifier_breaks_only_between_its_parts() {
        let path = format!("{} on {}", unbroken("~/code/app"), unbroken("trash-can-01"));
        let shown: String = path
            .chars()
            .filter(|c| !matches!(c, '\u{2060}' | '\u{200B}'))
            .collect();
        assert_eq!(shown, "~/code/app on trash-can-01");
        assert!(path.starts_with("\u{2060}~\u{2060}\u{2060}/\u{2060}code"));
        assert!(path.contains("code\u{2060}/\u{200B}app"));
        assert!(path.contains("trash\u{2060}-\u{2060}can"));
        let email = unbroken("platform-release-oncall-team@example.com");
        assert!(email.contains("team\u{2060}@\u{200B}example\u{2060}.\u{2060}com"));
        assert!(unbroken("build-01.tailnet.ts.net").contains("01\u{2060}.\u{200B}tailnet"));
        assert!(!email.contains("-\u{200B}"));
    }

    /// The removal's button waits with a readable red label, and turns solid red only once
    /// the name matches.
    /// A name too long to keep whole breaks after its separators, never before one.
    #[test]
    fn a_name_too_long_for_a_line_breaks_after_its_hyphens() {
        let name = breakable("build-runner_eu-west-1.example.com");
        let shown: String = name
            .chars()
            .filter(|c| !matches!(c, '\u{2060}' | '\u{200B}'))
            .collect();
        assert_eq!(shown, "build-runner_eu-west-1.example.com");
        assert!(name.contains("build\u{2060}-\u{200B}runner"));
        assert!(name.contains("runner\u{2060}_\u{200B}eu"));
        assert!(name.contains("1\u{2060}.\u{200B}example"));
        assert!(!name.contains("\u{200B}-"));
        assert!(unbroken("build-runner").contains("build\u{2060}-\u{2060}runner"));
    }

    /// A name that fits keeps whole; one wider than the label breaks between its parts.
    #[gtk::test]
    fn a_name_label_keeps_a_name_whole_until_it_cannot_fit() {
        adw::init().expect("libadwaita initializes");
        let long = NameLabel::new(
            "terminal-on-build-runner-eu-west-1-very-long-hostname-for-nightly-ci",
            &[],
        );
        let (_, tall, ..) = long.measure(gtk::Orientation::Vertical, 2000);
        long.size_allocate(&gtk::Allocation::new(0, 0, 2000, tall), -1);
        assert!(long.shows_whole());
        let (_, tall, ..) = long.measure(gtk::Orientation::Vertical, 120);
        long.size_allocate(&gtk::Allocation::new(0, 0, 120, tall), -1);
        assert!(!long.shows_whole());
        let (narrowest, ..) = long.measure(gtk::Orientation::Horizontal, -1);
        assert!(
            narrowest < 120,
            "it can go narrower than the name: {narrowest}"
        );
    }

    /// A provider herder has a logo of shows it, not its initial; the hub has a glyph of its
    /// own, not a machine's.
    #[gtk::test]
    fn a_provider_shows_its_logo_and_the_hub_its_own_glyph() {
        adw::init().expect("libadwaita initializes");
        crate::theme::load();
        let logo = provider_mark("claude");
        assert!(
            logo.first_child()
                .is_some_and(|child| child.is::<gtk::Image>())
        );
        assert!(provider_mark("unknown").is::<gtk::Label>());
        assert_eq!(
            Scope::Hub("studio".to_owned()).icon(),
            "herder-hub-symbolic"
        );
        let display = gtk::gdk::Display::default().expect("a display");
        assert!(gtk::IconTheme::for_display(&display).has_icon("herder-hub-symbolic"));
    }

    #[gtk::test]
    fn the_removal_turns_solid_once_its_name_is_typed() {
        adw::init().expect("libadwaita initializes");
        let view = confirmation(&hub_removal());
        let entry = view.entry.expect("a hub removal asks for the name");
        assert!(!view.confirm.is_sensitive());
        let label = view.confirm.child().expect("the button's label");
        assert!(label.has_css_class("error") && !view.confirm.has_css_class("error"));
        entry.set_text("ops@exam");
        assert!(!view.confirm.has_css_class("destructive-action"));
        entry.set_text("OPS@example.com");
        assert!(view.confirm.is_sensitive());
        assert!(view.confirm.has_css_class("destructive-action"));
        assert!(!label.has_css_class("error"));
    }

    #[test]
    fn a_bots_scope_names_the_bot_and_its_machine() {
        let bot = Scope::Bot("trash-can".to_owned(), "studio".to_owned());
        assert_eq!(bot.tag(), "trash-can on studio");
        assert_eq!(bot.place(), "bot trash-can");
        assert_eq!(bot.reach(), "only bot trash-can on studio");
        assert!(!bot.is_fleet_wide());
        let kim = DestructiveAction {
            scope: bot,
            ..removal(Scope::Machine("studio".to_owned()), Some("Add them again."))
        };
        assert_eq!(kim.confirm_title(), "Remove from bot trash-can");
        assert!(!kim.needs_typing());
    }
}
