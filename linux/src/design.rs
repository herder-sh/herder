//! The design system's components for the GTK app, the same ones as the Apple apps'
//! (`apple/HerderKit/DESIGN.md`): buttons, badges and scope tags, section headers, callouts,
//! empty states, form fields, key/value lists, rows, and the destructive confirmation. Each
//! builds plain GTK widgets styled by the `ds-` classes in `style.css`, in the tokens of
//! `theme.rs`. `herder-gtk --design-gallery` opens [`gallery`], which draws them all.

use adw::prelude::*;
use gtk::pango;

/// A button's role: one `Primary` per view; `Danger` opens a removal and `DangerSolid`
/// carries it out, inside [`confirm_destructive`] only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Secondary,
    Ghost,
    Danger,
    DangerSolid,
}

/// A button's size: sm in rows, cards and section headers; md in headers, forms and dialogs;
/// lg for full-width buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Small,
    Medium,
    Large,
}

/// A button with a text label in the design system's style.
pub fn button(label: &str, kind: Kind, size: Size) -> gtk::Button {
    let button = gtk::Button::with_label(label);
    button.add_css_class("ds-button");
    button.add_css_class(match kind {
        Kind::Primary => "primary",
        Kind::Secondary => "secondary",
        Kind::Ghost => "ghost",
        Kind::Danger => "danger",
        Kind::DangerSolid => "danger-solid",
    });
    match size {
        Size::Small => button.add_css_class("ds-sm"),
        Size::Medium => {}
        Size::Large => button.add_css_class("ds-lg"),
    }
    button
}

/// A button that is only an icon; `tooltip` is its tooltip and its accessible name.
pub fn icon_button(icon: &str, tooltip: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.add_css_class("ds-icon");
    button.set_tooltip_text(Some(tooltip));
    button.update_property(&[gtk::accessible::Property::Label(tooltip)]);
    button
}

/// The meaning a badge or a callout carries.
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

/// A small label stating a fact, toned by meaning, with an optional icon.
pub fn badge(text: &str, icon: Option<&str>, tone: Tone) -> gtk::Box {
    let badge = row(4);
    badge.add_css_class("ds-badge");
    badge.add_css_class(tone.class());
    badge.set_valign(gtk::Align::Center);
    badge.set_halign(gtk::Align::Start);
    if let Some(icon) = icon {
        let image = gtk::Image::from_icon_name(icon);
        image.set_pixel_size(11);
        badge.append(&image);
    }
    badge.append(&gtk::Label::new(Some(text)));
    badge
}

/// A state: a dot in the tone's colour and neutral text ("● Connected").
pub fn status_chip(text: &str, tone: Tone) -> gtk::Box {
    let chip = row(4);
    chip.add_css_class("ds-badge");
    chip.set_valign(gtk::Align::Center);
    chip.set_halign(gtk::Align::Start);
    let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    dot.add_css_class("ds-dot");
    dot.add_css_class(tone.class());
    dot.set_valign(gtk::Align::Center);
    chip.append(&dot);
    chip.append(&gtk::Label::new(Some(text)));
    chip
}

/// Where something lives, and so what a change to it reaches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    /// On a hub, so on every machine connected to it; the hub's name, empty when not known.
    Hub(String),
    /// On each of the user's machines.
    AllMachines,
    /// On one machine.
    Machine(String),
    /// On this device only.
    Device,
    /// Held by one chat bot, such as a person it answers or a fact it remembers: the bot's
    /// name and its machine's.
    Bot(String, String),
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
            Scope::Device => "This device".to_owned(),
            Scope::Bot(name, machine) => format!("{name} on {machine}"),
        }
    }

    /// The place, after "from" or "on": "hub studio", "trash-can-01".
    pub fn place(&self) -> String {
        match self {
            Scope::Hub(name) if name.is_empty() => "the hub".to_owned(),
            Scope::Hub(name) => format!("hub {name}"),
            Scope::AllMachines => "all your machines".to_owned(),
            Scope::Machine(name) => name.clone(),
            Scope::Device => "this device".to_owned(),
            Scope::Bot(name, _) => format!("bot {name}"),
        }
    }

    /// What a change here reaches: "every machine on hub studio", "only trash-can-01".
    pub fn reach(&self) -> String {
        match self {
            Scope::Hub(_) => format!("every machine on {}", self.place()),
            Scope::AllMachines => "every machine you own".to_owned(),
            Scope::Machine(name) => format!("only {name}"),
            Scope::Device => "only this device".to_owned(),
            Scope::Bot(name, machine) => format!("only bot {name} on {machine}"),
        }
    }

    fn icon(&self) -> &'static str {
        match self {
            Scope::Hub(_) => "network-workgroup-symbolic",
            Scope::AllMachines => "network-server-symbolic",
            Scope::Machine(_) => "computer-symbolic",
            Scope::Device => "user-home-symbolic",
            Scope::Bot(..) => "user-available-symbolic",
        }
    }
}

/// A scope as a tag: fleet-wide scopes tinted, one machine or this device neutral, each with
/// its own icon, so a hub login and a machine login never look alike.
pub fn scope_tag(scope: &Scope) -> gtk::Box {
    let tone = if scope.is_fleet_wide() {
        Tone::Info
    } else {
        Tone::Neutral
    };
    let tag = badge(&scope.tag(), Some(scope.icon()), tone);
    tag.set_tooltip_text(Some(&format!(
        "On {}: reaches {}",
        scope.place(),
        scope.reach()
    )));
    tag
}

/// A section's title in sentence case, with the count of what it holds.
pub fn section_header(title: &str, count: Option<usize>) -> gtk::Box {
    let header = row(6);
    header.append(&label(title, &["ds-title"]));
    if let Some(count) = count {
        header.append(&label(&count.to_string(), &["ds-count"]));
    }
    header
}

/// A message inline in a page: the tone's icon, a title stating the fact, a line more, and
/// the actions that fix it.
pub fn callout(tone: Tone, title: &str, message: &str, actions: &[gtk::Button]) -> gtk::Box {
    let callout = row(12);
    callout.add_css_class("ds-callout");
    callout.add_css_class(tone.class());
    let icon = gtk::Image::from_icon_name(tone.icon());
    icon.add_css_class("ds-callout-icon");
    icon.set_valign(gtk::Align::Start);
    callout.append(&icon);
    let text = column(4);
    text.set_hexpand(true);
    text.append(&wrapped(title, &["ds-label"]));
    if !message.is_empty() {
        text.append(&wrapped(message, &["ds-body", "ds-secondary"]));
    }
    if !actions.is_empty() {
        let buttons = row(8);
        buttons.set_margin_top(4);
        for action in actions {
            buttons.append(action);
        }
        text.append(&buttons);
    }
    callout.append(&text);
    callout
}

/// What a list or page shows with nothing in it: what would be here, how it gets here, and
/// the one action that adds the first.
pub fn empty_state(
    icon: &str,
    title: &str,
    message: &str,
    action: Option<&gtk::Button>,
) -> gtk::Box {
    let empty = column(12);
    empty.set_halign(gtk::Align::Center);
    empty.set_margin_top(40);
    empty.set_margin_bottom(40);
    let image = gtk::Image::from_icon_name(icon);
    image.set_pixel_size(20);
    image.add_css_class("ds-empty-icon");
    image.set_halign(gtk::Align::Center);
    empty.append(&image);
    let heading = label(title, &["ds-heading"]);
    heading.set_xalign(0.5);
    empty.append(&heading);
    if !message.is_empty() {
        let line = wrapped(message, &["ds-body", "ds-secondary"]);
        line.set_xalign(0.5);
        line.set_justify(gtk::Justification::Center);
        line.set_max_width_chars(48);
        empty.append(&line);
    }
    if let Some(action) = action {
        action.set_halign(gtk::Align::Center);
        empty.append(action);
    }
    empty
}

/// A text input in the design system's style.
pub fn input(placeholder: &str, text: &str) -> gtk::Entry {
    let entry = gtk::Entry::new();
    entry.add_css_class("ds-input");
    entry.set_placeholder_text(Some(placeholder));
    entry.set_text(text);
    entry
}

/// A form's field: its label, the control, then the help, or the error in its place.
pub fn form_field(title: &str, help: &str, error: &str, control: &gtk::Entry) -> gtk::Box {
    let field = column(6);
    field.append(&label(title, &["ds-label"]));
    field.append(control);
    if error.is_empty() {
        control.remove_css_class("ds-invalid");
        if !help.is_empty() {
            field.append(&wrapped(help, &["ds-meta"]));
        }
    } else {
        control.add_css_class("ds-invalid");
        field.append(&wrapped(error, &["ds-field-error"]));
    }
    field
}

/// Read-only facts, a key per line: keys in secondary text, values selectable, ids in mono
/// and cut in the middle.
pub fn key_values(rows: &[(&str, &str, bool)]) -> gtk::Grid {
    let grid = gtk::Grid::new();
    grid.set_column_spacing(12);
    grid.set_row_spacing(8);
    for (index, (key, value, mono)) in rows.iter().enumerate() {
        let row = i32::try_from(index).unwrap_or(i32::MAX);
        let key = label(key, &["ds-body", "ds-secondary"]);
        key.set_width_chars(12);
        grid.attach(&key, 0, row, 1, 1);
        let shown = if value.is_empty() { "—" } else { value };
        let value = label(shown, &[if *mono { "ds-mono" } else { "ds-body" }]);
        value.set_selectable(true);
        // Selectable, but never where focus lands when a dialog opens.
        value.set_focusable(false);
        value.set_hexpand(true);
        value.set_ellipsize(if *mono {
            pango::EllipsizeMode::Middle
        } else {
            pango::EllipsizeMode::End
        });
        grid.attach(&value, 1, row, 1, 1);
    }
    grid
}

/// One object as a row: its title, a line of subtitle, then trailing accessories.
pub fn data_row(title: &str, subtitle: &str, accessories: &[gtk::Widget]) -> gtk::Box {
    let line = row(12);
    line.add_css_class("ds-row");
    let text = column(2);
    text.set_hexpand(true);
    let name = label(title, &["ds-label"]);
    name.set_ellipsize(pango::EllipsizeMode::Middle);
    text.append(&name);
    if !subtitle.is_empty() {
        let sub = label(subtitle, &["ds-meta"]);
        sub.set_ellipsize(pango::EllipsizeMode::End);
        text.append(&sub);
    }
    line.append(&text);
    for accessory in accessories {
        accessory.set_valign(gtk::Align::Center);
        line.append(accessory);
    }
    line
}

/// Rows in a bordered group, split by hairlines.
pub fn group(rows: &[gtk::Box]) -> gtk::Box {
    let group = column(0);
    group.add_css_class("ds-surface");
    group.set_overflow(gtk::Overflow::Hidden);
    for (index, row) in rows.iter().enumerate() {
        if index > 0 {
            group.append(&hairline());
        }
        group.append(row);
    }
    group
}

fn hairline() -> gtk::Box {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    line.add_css_class("ds-hairline");
    line
}

/// A removal stated in full: what goes, where from, what that reaches, what else is lost, and
/// whether it can be undone. Every removal asks through [`confirm_destructive`].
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
    /// What else goes with it, a sentence each.
    pub consequences: Vec<String>,
    /// How to get it back; `None` when it cannot be undone.
    pub recovery: Option<String>,
    /// What is lost for good, in the red callout when `recovery` is `None`; `None` says herder
    /// can't bring it back.
    pub irreversible: Option<String>,
}

impl DestructiveAction {
    /// Whether the user must type `identity`: when it cannot be undone or reaches more than
    /// one machine.
    pub fn needs_typing(&self) -> bool {
        self.recovery.is_none() || self.scope.is_fleet_wide()
    }

    /// The red callout's message when it cannot be undone.
    pub fn irreversible_message(&self) -> String {
        self.irreversible
            .clone()
            .unwrap_or_else(|| format!("herder can’t bring {} back once it’s gone.", self.identity))
    }

    /// "Remove Claude login ops@example.com from hub studio?"
    pub fn title(&self) -> String {
        format!(
            "{} {} {} {} {}?",
            self.verb,
            self.object,
            self.identity,
            self.preposition,
            self.scope.place()
        )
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

/// The confirmation's content and its two buttons, the confirm one disabled until the name
/// is typed where it must be.
pub struct Confirmation {
    pub root: gtk::Box,
    pub cancel: gtk::Button,
    pub confirm: gtk::Button,
    /// Where the name is typed, when it must be.
    pub entry: Option<gtk::Entry>,
}

/// Builds the confirmation for `action`, as [`confirm_destructive`] shows it.
pub fn confirmation(action: &DestructiveAction) -> Confirmation {
    let root = column(20);
    root.set_margin_top(24);
    root.set_margin_bottom(16);
    root.set_margin_start(24);
    root.set_margin_end(24);
    root.append(&wrapped(&action.title(), &["ds-heading"]));

    let subject = column(12);
    subject.add_css_class("ds-surface");
    subject.set_margin_top(0);
    let inner = column(12);
    inner.set_margin_top(16);
    inner.set_margin_bottom(16);
    inner.set_margin_start(16);
    inner.set_margin_end(16);
    let who = column(2);
    let identity = row(8);
    let name = label(&action.identity, &["ds-label"]);
    name.set_ellipsize(pango::EllipsizeMode::Middle);
    identity.append(&name);
    identity.append(&scope_tag(&action.scope));
    who.append(&identity);
    if !action.detail.is_empty() {
        who.append(&label(&action.detail, &["ds-meta"]));
    }
    inner.append(&who);
    let what = capitalized(&action.object);
    let place = action.scope.place();
    let mut facts: Vec<(&str, &str, bool)> = vec![("What", &what, false)];
    facts.push(("Where", &place, false));
    let grid = key_values(&facts);
    let reach_key = label("Reaches", &["ds-body", "ds-secondary"]);
    let reach = label(&action.scope.reach(), &["ds-body"]);
    if action.scope.is_fleet_wide() {
        reach.add_css_class("ds-reach-wide");
    }
    let next = i32::try_from(facts.len()).unwrap_or(i32::MAX);
    grid.attach(&reach_key, 0, next, 1, 1);
    grid.attach(&reach, 1, next, 1, 1);
    inner.append(&grid);
    subject.append(&inner);
    root.append(&subject);

    if !action.consequences.is_empty() {
        let lost = column(6);
        lost.append(&label("What happens", &["ds-label"]));
        for line in &action.consequences {
            lost.append(&wrapped(
                &format!("•  {line}"),
                &["ds-body", "ds-secondary"],
            ));
        }
        root.append(&lost);
    }
    root.append(&match &action.recovery {
        Some(recovery) => callout(Tone::Info, "Can be undone", recovery, &[]),
        None => callout(
            Tone::Danger,
            "This can’t be undone",
            &action.irreversible_message(),
            &[],
        ),
    });

    let confirm = button(&action.confirm_title(), Kind::DangerSolid, Size::Medium);
    let mut typed = None;
    if action.needs_typing() {
        let entry = input(&action.identity, "");
        entry.add_css_class("ds-mono");
        root.append(&form_field(
            &format!("Type {} to confirm", action.identity),
            "",
            "",
            &entry,
        ));
        confirm.set_sensitive(false);
        let action = action.clone();
        let target = confirm.clone();
        entry.connect_changed(move |entry| target.set_sensitive(action.confirms(&entry.text())));
        typed = Some(entry);
    }
    let cancel = button("Cancel", Kind::Secondary, Size::Medium);
    let footer = row(8);
    footer.set_halign(gtk::Align::End);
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
        .content_width(480)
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

/// Every token and component on one page, as `herder-gtk --design-gallery` shows it and its
/// screenshot test draws it.
pub fn gallery() -> gtk::Box {
    let page = column(32);
    page.add_css_class("ds-canvas");
    page.set_margin_top(0);
    let inner = column(32);
    inner.set_margin_top(40);
    inner.set_margin_bottom(40);
    inner.set_margin_start(40);
    inner.set_margin_end(40);

    let intro = column(8);
    let title = row(8);
    title.append(&label("herder design system", &["ds-page"]));
    title.append(&badge("DS.1 · Linux", None, Tone::Info));
    intro.append(&title);
    intro.append(&wrapped(
        "The same tokens and components as the Mac and iPhone apps, in GTK.",
        &["ds-body", "ds-secondary"],
    ));
    inner.append(&intro);

    inner.append(&section(
        "Colour",
        "Neutral surfaces a step apart, 1 px borders, three text levels; colour only for meaning.",
        &swatches(),
    ));

    let type_scale = column(10);
    for (name, class, text) in [
        ("page", "ds-page", "Providers"),
        ("heading", "ds-heading", "Remove Claude login?"),
        ("title", "ds-title", "Accounts"),
        ("label", "ds-label", "Endpoint"),
        (
            "body",
            "ds-body",
            "Rotates to another account when this one runs out.",
        ),
        ("meta", "ds-meta", "3 min. ago · 2 sessions"),
        ("caption", "ds-caption", "SESSION LEFT"),
        ("mono", "ds-mono", "claude-ops · 2.1.310"),
    ] {
        let line = row(16);
        let tag = label(name, &["ds-mono", "ds-meta"]);
        tag.set_width_chars(9);
        line.append(&tag);
        line.append(&label(text, &[class]));
        type_scale.append(&line);
    }
    inner.append(&section(
        "Type",
        "The system font; mono for ids, versions, paths and code.",
        &type_scale,
    ));

    let buttons = column(12);
    for size in [Size::Small, Size::Medium] {
        let line = row(8);
        for (text, kind) in [
            ("Add Account", Kind::Primary),
            ("Edit…", Kind::Secondary),
            ("Skip", Kind::Ghost),
            ("Remove…", Kind::Danger),
        ] {
            let sample = button(text, kind, size);
            if kind == Kind::Danger {
                // As every removal does: it opens the confirmation.
                sample.connect_clicked(|sample| {
                    confirm_destructive(sample, &machine_removal(), || {});
                });
            }
            line.append(&sample);
        }
        let wide = button("Allow", Kind::Primary, Size::Large);
        wide.set_size_request(160, -1);
        if size == Size::Medium {
            line.append(&wide);
        }
        let disabled = button("Disabled", Kind::Secondary, size);
        disabled.set_sensitive(false);
        line.append(&disabled);
        buttons.append(&line);
    }
    let icons = row(8);
    icons.append(&icon_button("view-refresh-symbolic", "Refresh"));
    icons.append(&icon_button("user-trash-symbolic", "Delete"));
    icons.append(&button(
        "Remove from trash-can-01",
        Kind::DangerSolid,
        Size::Medium,
    ));
    buttons.append(&icons);
    inner.append(&section(
        "Buttons",
        "One primary per view; sm in rows, md in headers and dialogs.",
        &buttons,
    ));

    let badges = column(16);
    let line = row(6);
    line.append(&badge("Fallback", None, Tone::Neutral));
    line.append(&badge("Owner", None, Tone::Success));
    line.append(&badge("Signed out", None, Tone::Warning));
    line.append(&badge("Offline", None, Tone::Danger));
    line.append(&status_chip("Connected · 38 ms", Tone::Success));
    line.append(&status_chip("Needs sign-in", Tone::Warning));
    badges.append(&line);
    badges.append(&group(&[
        data_row(
            "ops@example.com",
            "Claude · hub login",
            &[scope_tag(&Scope::Hub("studio".to_owned())).upcast()],
        ),
        data_row(
            "ops@example.com",
            "Claude · machine login",
            &[scope_tag(&Scope::Machine("trash-can-01".to_owned())).upcast()],
        ),
        data_row(
            "Passkey on this Mac",
            "Removing a person reaches every machine",
            &[
                scope_tag(&Scope::AllMachines).upcast(),
                scope_tag(&Scope::Device).upcast(),
            ],
        ),
        data_row(
            "sam@example.com",
            "A person a bot answers",
            &[scope_tag(&Scope::Bot("trash-can".to_owned(), "studio".to_owned())).upcast()],
        ),
    ]));
    inner.append(&section(
        "Badges and scope",
        "A scope tag tells apart things that look alike but live in different places.",
        &badges,
    ));

    let lists = column(16);
    lists.append(&section_header("Accounts", Some(3)));
    let facts = key_values(&[
        ("Host id", "h-3f9a2c7e-41d0-4b8e-9a7d-2f8c5e1b0a63", true),
        ("Version", "0.21.0", true),
        ("Owner", "", false),
    ]);
    let facts_box = column(0);
    facts_box.add_css_class("ds-surface");
    facts.set_margin_top(16);
    facts.set_margin_bottom(16);
    facts.set_margin_start(16);
    facts.set_margin_end(16);
    facts_box.append(&facts);
    lists.append(&facts_box);
    inner.append(&section(
        "Headers and key/value list",
        "Sentence case with counts; facts as keys and values.",
        &lists,
    ));

    let callouts = column(12);
    callouts.append(&callout(
        Tone::Info,
        "Sessions move to another login when this one runs out",
        "herder never switches accounts before a limit is hit.",
        &[],
    ));
    callouts.append(&callout(
        Tone::Warning,
        "ops@example.com is signed out on trash-can-01",
        "2 sessions are waiting.",
        &[button("Sign In Again", Kind::Primary, Size::Small)],
    ));
    callouts.append(&callout(
        Tone::Danger,
        "trash-can-01 can’t be reached",
        "Last seen 12 min. ago.",
        &[button("Retry", Kind::Secondary, Size::Small)],
    ));
    callouts.append(&callout(
        Tone::Success,
        "All 3 machines are up to date",
        "",
        &[],
    ));
    inner.append(&section(
        "Callouts",
        "Inline, above what they concern; warnings carry their fix.",
        &callouts,
    ));

    let forms = row(16);
    forms.set_homogeneous(true);
    forms.append(&form_field(
        "Name",
        "Shown on every device.",
        "",
        &input("trash-can-01", "trash-can-01"),
    ));
    forms.append(&form_field(
        "Endpoint",
        "",
        "Not a URL. Start with https://",
        &input("https://", "api.example"),
    ));
    inner.append(&section(
        "Form fields",
        "Label, control, then help or the error in its place.",
        &forms,
    ));

    let empty = column(0);
    empty.add_css_class("ds-surface");
    empty.append(&empty_state(
        "avatar-default-symbolic",
        "No accounts yet",
        "Add a Claude, Codex or Gemini login to run sessions on your machines.",
        Some(&button("Add Account", Kind::Primary, Size::Medium)),
    ));
    inner.append(&section(
        "Empty state",
        "What would be here, how it gets here, one action.",
        &empty,
    ));

    let confirmations = row(16);
    confirmations.set_homogeneous(true);
    for action in [
        DestructiveAction {
            verb: "Remove".to_owned(),
            object: "Claude login".to_owned(),
            identity: "ops@example.com".to_owned(),
            detail: String::new(),
            scope: Scope::Hub("studio".to_owned()),
            preposition: "from".to_owned(),
            consequences: vec!["Sessions using it move to the hub’s other logins.".to_owned()],
            recovery: None,
            irreversible: Some(
                "The sign-in is deleted. To use ops@example.com again, someone has to sign in \
                 to Claude again."
                    .to_owned(),
            ),
        },
        machine_removal(),
    ] {
        let frame = column(0);
        frame.add_css_class("ds-surface");
        frame.set_valign(gtk::Align::Start);
        frame.append(&confirmation(&action).root);
        confirmations.append(&frame);
    }
    inner.append(&section(
        "Destructive confirmation",
        "The object, where it goes from, what that reaches, what else is lost, whether it can be undone.",
        &confirmations,
    ));

    page.append(&inner);
    page
}

/// The gallery's machine-login removal: one machine, and it can be undone.
fn machine_removal() -> DestructiveAction {
    DestructiveAction {
        verb: "Remove".to_owned(),
        object: "Claude login".to_owned(),
        identity: "ops@example.com".to_owned(),
        detail: String::new(),
        scope: Scope::Machine("trash-can-01".to_owned()),
        preposition: "from".to_owned(),
        consequences: Vec::new(),
        recovery: Some(
            "Its sign-in stays on trash-can-01: add the login there again and it is signed in \
             at once."
                .to_owned(),
        ),
        irreversible: None,
    }
}

fn section(title: &str, note: &str, content: &impl IsA<gtk::Widget>) -> gtk::Box {
    let section = column(16);
    section.append(&hairline());
    let heading = column(4);
    heading.append(&label(title, &["ds-heading"]));
    heading.append(&wrapped(note, &["ds-meta"]));
    section.append(&heading);
    section.append(content);
    section
}

fn swatches() -> gtk::Box {
    let rows = column(16);
    for (title, names) in [
        (
            "Surfaces",
            &["canvas", "pane", "card", "sheet", "card_in_sheet", "raised"][..],
        ),
        (
            "Borders and text",
            &[
                "stroke",
                "stroke_strong",
                "text",
                "text_secondary",
                "text_muted",
            ][..],
        ),
        ("Accent", &["primary", "accent_subtle", "accent_border"][..]),
        (
            "Status",
            &[
                "attention",
                "success",
                "error",
                "running",
                "waiting",
                "idle",
                "merged",
                "limit",
                "child",
            ][..],
        ),
        (
            "Danger",
            &["danger", "danger_subtle", "danger_border", "danger_strong"][..],
        ),
    ] {
        let group = column(8);
        group.append(&label(title, &["ds-label", "ds-secondary"]));
        let line = gtk::FlowBox::new();
        line.set_selection_mode(gtk::SelectionMode::None);
        line.set_column_spacing(12);
        line.set_row_spacing(12);
        line.set_max_children_per_line(9);
        line.set_min_children_per_line(3);
        for name in names {
            let swatch = column(6);
            let chip = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            chip.set_size_request(96, 44);
            chip.add_css_class(&format!("ds-swatch-{name}"));
            swatch.append(&chip);
            swatch.append(&label(name, &["ds-mono", "ds-secondary"]));
            line.insert(&swatch, -1);
        }
        group.append(&line);
        rows.append(&group);
    }
    rows
}

/// A window of the gallery, scrolled, for `herder-gtk --design-gallery`.
pub fn gallery_window(app: &adw::Application) -> adw::ApplicationWindow {
    let scrolled = gtk::ScrolledWindow::new();
    scrolled.set_child(Some(&gallery()));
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
            verb: "Remove".to_owned(),
            object: "Claude login".to_owned(),
            identity: "ops@example.com".to_owned(),
            detail: String::new(),
            scope,
            preposition: "from".to_owned(),
            consequences: Vec::new(),
            recovery: recovery.map(str::to_owned),
            irreversible: None,
        }
    }

    #[test]
    fn a_fleet_wide_or_irreversible_removal_asks_for_the_name() {
        assert!(removal(Scope::Hub("studio".to_owned()), Some("Add it again.")).needs_typing());
        assert!(removal(Scope::AllMachines, Some("Add it again.")).needs_typing());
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
            "herder can’t bring ops@example.com back once it’s gone."
        );
        login.irreversible = Some("The sign-in is deleted.".to_owned());
        assert_eq!(login.irreversible_message(), "The sign-in is deleted.");
    }

    #[test]
    fn a_removal_names_the_object_and_its_scope_twice() {
        let hub = removal(Scope::Hub("studio".to_owned()), None);
        assert_eq!(
            hub.title(),
            "Remove Claude login ops@example.com from hub studio?"
        );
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
        assert_eq!(capitalized("claude login"), "Claude login");
    }
}
