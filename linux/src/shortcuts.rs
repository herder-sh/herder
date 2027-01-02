//! Keyboard shortcuts, as the Mac app's (`Shortcuts.swift`): every shortcut the window has, by
//! group, each with its key as bound now; the cheat sheet that shows them all (Ctrl+/), and
//! Settings → Shortcuts (Ctrl+,), where each is rebound, cleared or reset to its default. The
//! keys bound are kept in `$XDG_CONFIG_HOME/herder-gtk/shortcuts.json`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, glib};

/// Every shortcut over the window that can be rebound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shortcut {
    NewSession,
    Reconnect,
    CheatSheet,
    Sidebar,
    Agent,
    Board,
    Chats,
    Hub,
    Integrations,
}

/// The groups Settings and the cheat sheet show them in, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    General,
    View,
    Go,
}

impl Group {
    pub const ALL: [Group; 3] = [Group::General, Group::View, Group::Go];

    pub fn title(self) -> &'static str {
        match self {
            Group::General => "General",
            Group::View => "View",
            Group::Go => "Go",
        }
    }

    pub fn shortcuts(self) -> impl Iterator<Item = Shortcut> {
        Shortcut::ALL
            .into_iter()
            .filter(move |shortcut| shortcut.group() == self)
    }
}

impl Shortcut {
    pub const ALL: [Shortcut; 9] = [
        Shortcut::NewSession,
        Shortcut::Reconnect,
        Shortcut::CheatSheet,
        Shortcut::Sidebar,
        Shortcut::Agent,
        Shortcut::Board,
        Shortcut::Chats,
        Shortcut::Hub,
        Shortcut::Integrations,
    ];

    pub fn group(self) -> Group {
        match self {
            Shortcut::NewSession | Shortcut::Reconnect | Shortcut::CheatSheet => Group::General,
            Shortcut::Sidebar | Shortcut::Agent => Group::View,
            Shortcut::Board | Shortcut::Chats | Shortcut::Hub | Shortcut::Integrations => Group::Go,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Shortcut::NewSession => "New session",
            Shortcut::Reconnect => "Reconnect",
            Shortcut::CheatSheet => "Keyboard shortcuts",
            Shortcut::Sidebar => "Collapse or expand the sidebar",
            Shortcut::Agent => "Chat with your agent",
            Shortcut::Board => "Sessions",
            Shortcut::Chats => "Chats",
            Shortcut::Hub => "Hub",
            Shortcut::Integrations => "Integrations",
        }
    }

    /// Its name in the saved file: the Mac's.
    fn id(self) -> &'static str {
        match self {
            Shortcut::NewSession => "newSession",
            Shortcut::Reconnect => "reconnect",
            Shortcut::CheatSheet => "cheatSheet",
            Shortcut::Sidebar => "sidebar",
            Shortcut::Agent => "agentChat",
            Shortcut::Board => "board",
            Shortcut::Chats => "chats",
            Shortcut::Hub => "hub",
            Shortcut::Integrations => "integrations",
        }
    }

    /// The action it activates.
    pub fn action(self) -> &'static str {
        match self {
            Shortcut::NewSession => "win.new-session",
            Shortcut::Reconnect => "app.reconnect",
            Shortcut::CheatSheet => "win.cheat-sheet",
            Shortcut::Sidebar => "win.toggle-sidebar",
            Shortcut::Agent => "win.agent-chat",
            Shortcut::Board => "win.go-board",
            Shortcut::Chats => "win.go-chats",
            Shortcut::Hub => "win.go-hub",
            Shortcut::Integrations => "win.go-integrations",
        }
    }

    /// Its key until rebound, as GTK names accelerators.
    pub fn default_key(self) -> &'static str {
        match self {
            Shortcut::NewSession => "<Control>n",
            Shortcut::Reconnect => "<Control>r",
            Shortcut::CheatSheet => "<Control>slash",
            Shortcut::Sidebar => "<Shift><Control>backslash",
            Shortcut::Agent => "<Control>j",
            Shortcut::Board => "<Control>1",
            Shortcut::Chats => "<Control>2",
            Shortcut::Hub => "<Control>3",
            Shortcut::Integrations => "<Control>4",
        }
    }
}

/// Settings' own key, which is not rebound.
pub const SETTINGS_KEY: &str = "<Control>comma";

/// Keys that are not commands and stay as they are: typing in the composer. Settings and the
/// cheat sheet list them with the rest.
pub const COMPOSER: [(&str, &str); 2] = [("Send", "Return"), ("New line", "<Shift>Return")];

/// "Ctrl+Shift+\\": a key as the desktop writes it.
pub fn label(key: &str) -> String {
    gtk::accelerator_parse(key)
        .map(|(key, modifiers)| gtk::accelerator_get_label(key, modifiers).to_string())
        .unwrap_or_default()
}

/// The keys every shortcut has now: the person's own, else the defaults. One cleared has none.
pub struct Keymap {
    keys: HashMap<Shortcut, Option<String>>,
    /// Where they are kept; `None` keeps them only while the app runs.
    path: Option<PathBuf>,
}

impl Keymap {
    /// The keys kept at `path`, the defaults for any not kept there.
    pub fn load(path: Option<PathBuf>) -> Self {
        let saved: HashMap<String, String> = path
            .as_ref()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let keys = Shortcut::ALL
            .into_iter()
            .map(|shortcut| {
                let key = match saved.get(shortcut.id()) {
                    Some(key) if key.is_empty() => None,
                    Some(key) if gtk::accelerator_parse(key).is_some() => Some(key.clone()),
                    _ => Some(shortcut.default_key().to_owned()),
                };
                (shortcut, key)
            })
            .collect();
        Self { keys, path }
    }

    /// Where the app keeps them.
    pub fn path() -> PathBuf {
        glib::user_config_dir()
            .join("herder-gtk")
            .join("shortcuts.json")
    }

    pub fn key(&self, shortcut: Shortcut) -> Option<&str> {
        self.keys.get(&shortcut).and_then(|key| key.as_deref())
    }

    /// "Ctrl+N", or `None` when it has no key.
    pub fn label(&self, shortcut: Shortcut) -> Option<String> {
        self.key(shortcut).map(label)
    }

    pub fn is_default(&self, shortcut: Shortcut) -> bool {
        self.key(shortcut).map(gtk::accelerator_parse)
            == Some(gtk::accelerator_parse(shortcut.default_key()))
    }

    pub fn all_default(&self) -> bool {
        Shortcut::ALL
            .into_iter()
            .all(|shortcut| self.is_default(shortcut))
    }

    /// Binds `key` to `shortcut`, or clears it with `None`. A key another shortcut has is
    /// refused, saying which.
    pub fn set(&mut self, shortcut: Shortcut, key: Option<String>) -> Result<(), String> {
        if let Some(key) = &key {
            let parsed = gtk::accelerator_parse(key);
            let other = Shortcut::ALL.into_iter().find(|&other| {
                other != shortcut && self.key(other).map(gtk::accelerator_parse) == Some(parsed)
            });
            if let Some(other) = other {
                return Err(format!(
                    "{} is {}’s. Change that one first.",
                    label(key),
                    other.title()
                ));
            }
        }
        self.keys.insert(shortcut, key);
        self.save();
        Ok(())
    }

    /// Back to its default key; refused while another shortcut has that key.
    pub fn reset(&mut self, shortcut: Shortcut) -> Result<(), String> {
        self.set(shortcut, Some(shortcut.default_key().to_owned()))
    }

    /// Every shortcut back to its default key.
    pub fn restore_defaults(&mut self) {
        for shortcut in Shortcut::ALL {
            self.keys
                .insert(shortcut, Some(shortcut.default_key().to_owned()));
        }
        self.save();
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        let saved: HashMap<&str, &str> = Shortcut::ALL
            .into_iter()
            .map(|shortcut| (shortcut.id(), self.key(shortcut).unwrap_or("")))
            .collect();
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| {
                let json = serde_json::to_vec_pretty(&saved).map_err(std::io::Error::other)?;
                std::fs::write(path, json)
            });
        if let Err(err) = written {
            eprintln!(
                "herder: could not keep the shortcuts in {}: {err}",
                path.display()
            );
        }
    }

    /// Gives `app`'s actions their keys; none while `recording`, so the key pressed in
    /// Settings is recorded rather than done.
    pub fn apply(&self, app: &gtk::Application, recording: bool) {
        for shortcut in Shortcut::ALL {
            let keys: Vec<&str> = match self.key(shortcut) {
                Some(key) if !recording => vec![key],
                _ => Vec::new(),
            };
            app.set_accels_for_action(shortcut.action(), &keys);
        }
        let settings: &[&str] = if recording { &[] } else { &[SETTINGS_KEY] };
        app.set_accels_for_action("win.settings", settings);
    }
}

/// A titled group of keys as the cheat sheet shows it: each row a name and its key.
type KeyGroup<'a> = (&'a str, Vec<(String, Option<String>)>);

/// A key in a quiet cap, or a dash when it has none.
fn caps(key: Option<&str>) -> gtk::ShortcutLabel {
    let caps = gtk::ShortcutLabel::new(key.unwrap_or(""));
    caps.set_disabled_text("—");
    caps.set_valign(gtk::Align::Center);
    caps
}

/// Every shortcut over the window, by group, with its key as bound now. Read-only: Settings
/// rebinds them. Esc closes it.
// screen: cheat-sheet
pub fn cheat_sheet(keymap: &Keymap) -> adw::Dialog {
    let column = |groups: Vec<KeyGroup>| {
        let column = gtk::Box::new(gtk::Orientation::Vertical, 16);
        column.set_hexpand(true);
        for (title, rows) in groups {
            let group = gtk::Box::new(gtk::Orientation::Vertical, 6);
            let heading = gtk::Label::builder().label(title).xalign(0.0).build();
            heading.add_css_class("heading");
            group.append(&heading);
            for (title, key) in rows {
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
                let name = gtk::Label::builder()
                    .label(title)
                    .xalign(0.0)
                    .hexpand(true)
                    .wrap(true)
                    .build();
                row.append(&name);
                row.append(&caps(key.as_deref()));
                group.append(&row);
            }
            column.append(&group);
        }
        column
    };
    let bound = |group: Group| {
        (
            group.title(),
            group
                .shortcuts()
                .map(|shortcut| {
                    (
                        shortcut.title().to_owned(),
                        keymap.key(shortcut).map(str::to_owned),
                    )
                })
                .collect(),
        )
    };
    let composer = (
        "Composer",
        COMPOSER
            .iter()
            .map(|(title, key)| ((*title).to_owned(), Some((*key).to_owned())))
            .collect(),
    );
    let columns = gtk::Box::new(gtk::Orientation::Horizontal, 36);
    columns.set_homogeneous(true);
    columns.append(&column(Group::ALL.into_iter().map(bound).collect()));
    columns.append(&column(vec![composer]));
    columns.set_margin_top(12);
    columns.set_margin_bottom(24);
    columns.set_margin_start(24);
    columns.set_margin_end(24);
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .child(&columns)
        .build();
    let header = adw::HeaderBar::builder()
        .title_widget(&adw::WindowTitle::new(
            "Keyboard shortcuts",
            &format!("Change them in Settings ({})", label(SETTINGS_KEY)),
        ))
        .build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&scroll));
    adw::Dialog::builder()
        .title("Keyboard shortcuts")
        .content_width(720)
        .child(&view)
        .build()
}

/// herder's settings (Ctrl+,): the pages `first` adds, then its Shortcuts page.
pub fn settings(
    keymap: Rc<RefCell<Keymap>>,
    app: Option<gtk::Application>,
    first: impl FnOnce(&adw::PreferencesDialog),
) -> adw::PreferencesDialog {
    let dialog = adw::PreferencesDialog::builder().title("Settings").build();
    first(&dialog);
    let page = ShortcutsSettings::new(keymap, app, dialog.clone());
    dialog.add(&page.page);
    dialog
}

/// Every shortcut by group, each with a recorder, a clear and a reset to its default. A key
/// another shortcut has is refused, saying which.
// screen: shortcut-settings
#[derive(Clone)]
pub struct ShortcutsSettings {
    page: adw::PreferencesPage,
    keymap: Rc<RefCell<Keymap>>,
    app: Option<gtk::Application>,
    dialog: adw::PreferencesDialog,
    rows: Rc<Vec<(Shortcut, Recorder)>>,
    restore: gtk::Button,
    /// The shortcut whose key is being recorded.
    recording: Rc<Cell<Option<Shortcut>>>,
}

/// A shortcut's row's controls.
#[derive(Clone)]
struct Recorder {
    record: gtk::Button,
    clear: gtk::Button,
    reset: gtk::Button,
}

impl ShortcutsSettings {
    fn new(
        keymap: Rc<RefCell<Keymap>>,
        app: Option<gtk::Application>,
        dialog: adw::PreferencesDialog,
    ) -> Self {
        let page = adw::PreferencesPage::builder()
            .title("Shortcuts")
            .icon_name("input-keyboard-symbolic")
            .build();
        let mut rows = Vec::new();
        for group in Group::ALL {
            let section = adw::PreferencesGroup::builder()
                .title(group.title())
                .build();
            for shortcut in group.shortcuts() {
                let record = gtk::Button::builder().valign(gtk::Align::Center).build();
                let clear = gtk::Button::builder()
                    .icon_name("edit-clear-symbolic")
                    .tooltip_text("Clear")
                    .valign(gtk::Align::Center)
                    .build();
                clear.add_css_class("flat");
                let reset = gtk::Button::builder()
                    .icon_name("edit-undo-symbolic")
                    .tooltip_text(format!("Back to {}", label(shortcut.default_key())))
                    .valign(gtk::Align::Center)
                    .build();
                reset.add_css_class("flat");
                let row = adw::ActionRow::builder().title(shortcut.title()).build();
                row.add_suffix(&record);
                row.add_suffix(&clear);
                row.add_suffix(&reset);
                section.add(&row);
                rows.push((
                    shortcut,
                    Recorder {
                        record,
                        clear,
                        reset,
                    },
                ));
            }
            page.add(&section);
        }
        let composer = adw::PreferencesGroup::builder()
            .title("Composer")
            .description("Typing and list keys stay as they are.")
            .build();
        for (title, key) in COMPOSER {
            let row = adw::ActionRow::builder().title(title).build();
            row.add_suffix(&caps(Some(key)));
            composer.add(&row);
        }
        page.add(&composer);
        let restore = gtk::Button::builder()
            .label("Restore defaults")
            .halign(gtk::Align::End)
            .build();
        let footer = adw::PreferencesGroup::new();
        footer.add(&restore);
        page.add(&footer);

        let this = Self {
            page,
            keymap,
            app,
            dialog,
            rows: Rc::new(rows),
            restore,
            recording: Rc::default(),
        };
        for (shortcut, recorder) in this.rows.iter() {
            let shortcut = *shortcut;
            let settings = this.clone();
            recorder
                .record
                .connect_clicked(move |_| settings.record(shortcut));
            let settings = this.clone();
            recorder.clear.connect_clicked(move |_| {
                settings.change(|keymap| keymap.set(shortcut, None));
            });
            let settings = this.clone();
            recorder.reset.connect_clicked(move |_| {
                settings.change(|keymap| keymap.reset(shortcut));
            });
        }
        let settings = this.clone();
        this.restore.connect_clicked(move |_| {
            settings.change(|keymap| {
                keymap.restore_defaults();
                Ok(())
            });
        });
        // The key pressed while a recorder waits, ahead of everything else in the dialog.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let settings = this.clone();
        keys.connect_key_pressed(move |_, key, _, modifiers| settings.pressed(key, modifiers));
        this.dialog.add_controller(keys);
        let settings = this.clone();
        this.dialog.connect_closed(move |_| settings.stop());
        this.redraw();
        this
    }

    /// Waits for `shortcut`'s new key; its recorder says so until one is pressed.
    fn record(&self, shortcut: Shortcut) {
        self.recording.set(Some(shortcut));
        self.redraw();
        self.apply();
    }

    fn stop(&self) {
        self.recording.set(None);
        self.redraw();
        self.apply();
    }

    /// Takes the key pressed for the shortcut being recorded: Esc stops; a key with Ctrl, Alt
    /// or Super is bound, unless another shortcut has it.
    fn pressed(&self, key: gdk::Key, modifiers: gdk::ModifierType) -> glib::Propagation {
        let Some(shortcut) = self.recording.get() else {
            return glib::Propagation::Proceed;
        };
        let modifiers = modifiers & gtk::accelerator_get_default_mod_mask();
        if key == gdk::Key::Escape && modifiers.is_empty() {
            self.stop();
            return glib::Propagation::Stop;
        }
        let key = key.to_lower();
        // Ctrl alone, while the rest of the shortcut is still being held.
        if !gtk::accelerator_valid(key, modifiers) {
            return glib::Propagation::Stop;
        }
        if !modifiers.intersects(
            gdk::ModifierType::CONTROL_MASK
                | gdk::ModifierType::ALT_MASK
                | gdk::ModifierType::SUPER_MASK,
        ) {
            self.toast("Hold Ctrl or Alt with the key.");
            return glib::Propagation::Stop;
        }
        let name = gtk::accelerator_name(key, modifiers).to_string();
        self.recording.set(None);
        self.change(|keymap| keymap.set(shortcut, Some(name)));
        glib::Propagation::Stop
    }

    /// Makes a change to the keys, then shows and applies them; a refusal shows as a toast.
    fn change(&self, change: impl FnOnce(&mut Keymap) -> Result<(), String>) {
        let refused = change(&mut self.keymap.borrow_mut()).err();
        if let Some(message) = refused {
            self.toast(&message);
        }
        self.redraw();
        self.apply();
    }

    fn toast(&self, message: &str) {
        self.dialog
            .add_toast(adw::Toast::new(&glib::markup_escape_text(message)));
    }

    fn apply(&self) {
        if let Some(app) = &self.app {
            self.keymap
                .borrow()
                .apply(app, self.recording.get().is_some());
        }
    }

    fn redraw(&self) {
        let keymap = self.keymap.borrow();
        let recording = self.recording.get();
        for (shortcut, recorder) in self.rows.iter() {
            let key = keymap.key(*shortcut);
            if recording == Some(*shortcut) {
                recorder.record.set_child(None::<&gtk::Widget>);
                recorder.record.set_label("Press shortcut");
                recorder.record.add_css_class("suggested-action");
            } else {
                recorder.record.remove_css_class("suggested-action");
                match key {
                    Some(key) => recorder.record.set_child(Some(&caps(Some(key)))),
                    None => recorder.record.set_label("Record shortcut"),
                }
            }
            recorder
                .record
                .update_property(&[gtk::accessible::Property::Label(&format!(
                    "{}: {}",
                    shortcut.title(),
                    keymap.label(*shortcut).unwrap_or_else(|| "none".to_owned())
                ))]);
            recorder.clear.set_sensitive(key.is_some());
            recorder.reset.set_sensitive(!keymap.is_default(*shortcut));
        }
        self.restore.set_sensitive(!keymap.all_default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gtk::test]
    fn keys_bound_are_kept_and_a_key_another_has_is_refused() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = dir.path().join("herder-gtk").join("shortcuts.json");
        let mut keymap = Keymap::load(Some(path.clone()));
        assert!(keymap.all_default());
        assert_eq!(
            keymap.label(Shortcut::NewSession).as_deref(),
            Some("Ctrl+N")
        );

        assert_eq!(
            keymap.set(Shortcut::Reconnect, Some("<Control>n".to_owned())),
            Err("Ctrl+N is New session’s. Change that one first.".to_owned())
        );
        keymap
            .set(Shortcut::Reconnect, Some("<Shift><Control>r".to_owned()))
            .expect("a free key");
        keymap.set(Shortcut::Hub, None).expect("cleared");
        assert!(!keymap.is_default(Shortcut::Reconnect));

        let kept = Keymap::load(Some(path.clone()));
        assert_eq!(kept.key(Shortcut::Reconnect), Some("<Shift><Control>r"));
        assert_eq!(kept.key(Shortcut::Hub), None);
        assert_eq!(kept.key(Shortcut::Board), Some("<Control>1"));

        keymap.restore_defaults();
        assert!(Keymap::load(Some(path)).all_default());
    }

    #[gtk::test]
    fn a_reset_is_refused_while_another_has_the_default() {
        let mut keymap = Keymap::load(None);
        keymap.set(Shortcut::Reconnect, None).expect("cleared");
        keymap
            .set(Shortcut::Hub, Some("<Control>r".to_owned()))
            .expect("a free key");
        assert_eq!(
            keymap.reset(Shortcut::Reconnect),
            Err("Ctrl+R is Hub’s. Change that one first.".to_owned())
        );
    }
}
