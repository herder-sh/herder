//! The personal agent's line at the foot of the window and the chat that rises from it
//! (`docs/specs/personal-agent.md`, Decided in P39.20). What the line says is decided by
//! [`herder_agent_line`]; the window ([`crate::window`]) gathers what that takes, and says
//! which page the chat is about.

use std::cell::{Cell, RefCell};
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{glib, pango};
use herder_agent_line::{Answers, Ask, Badge, Line, Seen, Tone};

use crate::personal_agent::{SCOPE, mark};
use crate::session_view::SessionView;
use crate::transcript::{hbox, vbox};

/// The chat's size, in pixels, where the window has the room.
const CHAT: (i32, i32) = (356, 580);
/// Its width at most where it is a sheet over a narrow window.
const SHEET: i32 = 560;
/// Room left around the chat.
const MARGIN: i32 = 8;

/// What a click in the line asks for.
#[derive(Clone, Debug)]
pub enum Act {
    /// Open the chat, or close it.
    Toggle,
    /// Open the chat.
    Open,
    /// Answer this question with this choice.
    Choose(Ask, u32),
}

/// The line. Cheap to clone.
// screen: personal-agent-row
#[derive(Clone)]
pub struct AgentLine {
    root: gtk::Box,
    open: gtk::Button,
    content: gtk::Box,
    answers: gtk::Box,
    drawn: Rc<RefCell<Option<(String, Line, bool)>>>,
    act: Rc<dyn Fn(Act)>,
}

impl AgentLine {
    pub fn new(act: Rc<dyn Fn(Act)>) -> Self {
        let content = hbox(8);
        let open = gtk::Button::builder()
            .child(&content)
            .hexpand(true)
            .css_classes(["flat", "agent-line-open"])
            .build();
        let toggle = Rc::clone(&act);
        open.connect_clicked(move |_| toggle(Act::Toggle));
        let answers = hbox(6);
        answers.set_valign(gtk::Align::Center);
        let root = hbox(6);
        root.add_css_class("agent-line");
        root.set_visible(false);
        root.append(&open);
        root.append(&answers);
        Self {
            root,
            open,
            content,
            answers,
            drawn: Rc::default(),
            act,
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows `line` of the agent called `name`; no line for `None`. In a `narrow` window it is
    /// the mark and the text alone: the chat has the name and the answers.
    pub fn show(&self, name: &str, line: Option<&Line>, narrow: bool) {
        self.root.set_visible(line.is_some());
        let drawn = line.map(|line| (name.to_owned(), line.clone(), narrow));
        // Unchanged, it keeps its buttons: one may be under the pointer.
        if *self.drawn.borrow() == drawn {
            return;
        }
        self.drawn.replace(drawn);
        for part in [&self.content, &self.answers] {
            while let Some(child) = part.first_child() {
                part.remove(&child);
            }
        }
        let Some(line) = line else { return };
        self.content
            .append(&mark(name, 22, line.badge.map(badge_look)));
        if !narrow {
            self.content.append(
                &gtk::Label::builder()
                    .label(name)
                    .css_classes(["agent-line-name"])
                    .build(),
            );
        }
        self.content.append(
            &gtk::Label::builder()
                .label(&line.text)
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(pango::EllipsizeMode::End)
                .single_line_mode(true)
                .css_classes([tone_class(line.tone)])
                .build(),
        );
        self.open
            .update_property(&[gtk::accessible::Property::Label(&format!(
                "{name}: {}",
                line.text
            ))]);
        if narrow {
            return;
        }
        match &line.answers {
            Answers::None => {}
            Answers::Chat(label) => self.answer(label, Act::Open),
            Answers::Choices(ask) => {
                for (index, choice) in (0u32..).zip(&ask.choices) {
                    self.answer(choice, Act::Choose(ask.clone(), index));
                }
            }
        }
    }

    fn answer(&self, label: &str, act: Act) {
        let button = gtk::Button::builder()
            .label(label)
            .css_classes(["agent-line-answer"])
            .build();
        let (acts, answers) = (Rc::clone(&self.act), self.answers.clone());
        button.connect_clicked(move |_| {
            // One answer is enough: the question goes once its machine has it.
            if matches!(act, Act::Choose(..)) {
                answers.set_sensitive(false);
            }
            acts(act.clone());
        });
        self.answers.append(&button);
        self.answers.set_sensitive(true);
    }

    /// Takes answers again, after one that did not arrive.
    pub fn refused(&self) {
        self.answers.set_sensitive(true);
    }

    pub fn grab_focus(&self) {
        self.open.grab_focus();
    }
}

/// A badge as [`mark`] draws it.
fn badge_look(badge: Badge) -> (&'static str, &'static str, &'static str) {
    match badge {
        Badge::NeedsYou => ("!", "Needs you", "agent-needs"),
        Badge::Error => ("×", "Error", "agent-failed"),
    }
}

fn tone_class(tone: Tone) -> &'static str {
    match tone {
        Tone::Attention => "agent-line-attention",
        Tone::Error => "agent-line-error",
        Tone::Primary => "agent-line-primary",
        Tone::Tertiary => "agent-line-tertiary",
    }
}

/// The agent's chat, over the page at the window's foot: its session's view, or while no agent
/// runs what the line says and a composer that keeps the words. Cheap to clone.
#[derive(Clone)]
// screen: personal-agent-chat
pub struct AgentChat {
    root: gtk::Stack,
    view: SessionView,
    mark: gtk::Box,
    title: adw::WindowTitle,
    says: gtk::Label,
    kept: gtk::Label,
    placeholder: gtk::Label,
    words: gtk::TextView,
    /// Whether it is a sheet over a narrow window.
    sheet: Rc<Cell<bool>>,
}

impl AgentChat {
    /// The chat, over what `over` holds. `full` opens the session in full, `close` closes it.
    pub fn new(over: &gtk::Overlay, full: &Rc<dyn Fn()>, close: &Rc<dyn Fn()>) -> Self {
        let button = |icon: &str, tooltip: &str, act: &Rc<dyn Fn()>| {
            let button = crate::design::icon_button(icon, tooltip);
            let act = Rc::clone(act);
            button.connect_clicked(move |_| act());
            button
        };
        let view = SessionView::new();
        view.set_in_chat(&[
            button("window-close-symbolic", "Close", close),
            button("view-fullscreen-symbolic", "Open in full", full),
        ]);

        // While no agent runs.
        let face = hbox(0);
        let title = adw::WindowTitle::new("", &format!("Your agent · {SCOPE}"));
        let header = adw::HeaderBar::builder()
            .title_widget(&title)
            .show_start_title_buttons(false)
            .show_end_title_buttons(false)
            .css_classes(["personal-agent-header"])
            .build();
        header.pack_start(&face);
        header.pack_end(&button("window-close-symbolic", "Close", close));
        let label = |class: &str| {
            gtk::Label::builder()
                .wrap(true)
                .wrap_mode(pango::WrapMode::WordChar)
                .justify(gtk::Justification::Center)
                .css_classes([class])
                .build()
        };
        let says = label("agent-line-tertiary");
        let kept = label("dim-label");
        let middle = vbox(8);
        middle.set_vexpand(true);
        middle.set_valign(gtk::Align::Center);
        middle.set_margin_start(24);
        middle.set_margin_end(24);
        middle.append(&says);
        middle.append(&kept);
        let words = gtk::TextView::builder()
            .wrap_mode(gtk::WrapMode::WordChar)
            .accepts_tab(false)
            .top_margin(6)
            .bottom_margin(6)
            .left_margin(8)
            .right_margin(8)
            .build();
        let placeholder = gtk::Label::builder()
            .xalign(0.0)
            .yalign(0.0)
            .can_target(false)
            .css_classes(["placeholder"])
            .build();
        let hint = placeholder.clone();
        words
            .buffer()
            .connect_changed(move |buffer| hint.set_visible(buffer.char_count() == 0));
        let editor = gtk::Overlay::builder()
            .child(
                &gtk::ScrolledWindow::builder()
                    .hscrollbar_policy(gtk::PolicyType::Never)
                    .propagate_natural_height(true)
                    .min_content_height(32)
                    .max_content_height(160)
                    .child(&words)
                    .build(),
            )
            .build();
        editor.add_overlay(&placeholder);
        let send = gtk::Button::builder()
            .icon_name("go-up-symbolic")
            .tooltip_text("Nothing can be sent while your agent does not run")
            .halign(gtk::Align::End)
            .sensitive(false)
            .css_classes(["circular", "suggested-action"])
            .build();
        let composer = vbox(4);
        for class in ["card", "ds-composer", "composer"] {
            composer.add_css_class(class);
        }
        composer.append(&editor);
        composer.append(&send);
        let bottom = vbox(0);
        bottom.add_css_class("bottom");
        bottom.append(&composer);
        let column = vbox(0);
        column.append(&middle);
        column.append(&bottom);
        let none = adw::ToolbarView::new();
        none.add_top_bar(&header);
        none.set_content(Some(&column));

        let root = gtk::Stack::builder()
            .visible(false)
            .overflow(gtk::Overflow::Hidden)
            .css_classes(["agent-chat"])
            .build();
        root.add_named(view.page(), Some("session"));
        root.add_named(&none, Some("none"));
        over.add_overlay(&root);
        let chat = root.clone();
        let sheet = Rc::new(Cell::new(false));
        let sheet_now = Rc::clone(&sheet);
        over.connect_get_child_position(move |over, child| {
            if child != chat.upcast_ref::<gtk::Widget>() {
                return None;
            }
            let (over_width, over_height) = (over.width() - 2 * MARGIN, over.height() - 2 * MARGIN);
            let (width, height) = if sheet_now.get() {
                (SHEET.min(over_width), over_height)
            } else {
                (CHAT.0.min(over_width), CHAT.1.min(over_height))
            };
            let (width, height) = (width.max(1), height.max(1));
            let left = if sheet_now.get() {
                (over.width() - width) / 2
            } else {
                MARGIN
            };
            Some(gtk::gdk::Rectangle::new(
                left,
                over.height() - MARGIN - height,
                width,
                height,
            ))
        });
        Self {
            root,
            view,
            mark: face,
            title,
            says,
            kept,
            placeholder,
            words,
            sheet,
        }
    }

    pub fn is_open(&self) -> bool {
        self.root.get_visible()
    }

    /// Makes it a sheet of nearly the window's height, as in a narrow one.
    pub fn set_sheet(&self, sheet: bool) {
        if self.sheet.replace(sheet) != sheet {
            self.root.queue_resize();
        }
    }

    pub fn set_open(&self, open: bool) {
        self.root.set_visible(open);
    }

    /// Whether the keyboard is in it.
    pub fn has_focus(&self) -> bool {
        let focus = self.root.root().and_then(|root| root.focus());
        focus.is_some_and(|focus| focus.is_ancestor(&self.root))
    }

    /// Takes the keyboard, in the composer or on what waits for an answer.
    pub fn focus(&self) {
        if self.shows_session() {
            self.view.focus();
        } else {
            self.words.grab_focus();
        }
    }

    pub fn view(&self) -> &SessionView {
        &self.view
    }

    fn shows_session(&self) -> bool {
        self.root.visible_child_name().as_deref() == Some("session")
    }

    /// Shows the session, once the view has it.
    pub fn show_session(&self) {
        self.root.set_visible_child_name("session");
    }

    /// Shows that no agent runs, as the line `says` it.
    pub fn show_none(&self, name: &str, line: &Line) {
        self.root.set_visible_child_name("none");
        while let Some(child) = self.mark.first_child() {
            self.mark.remove(&child);
        }
        self.mark.append(&mark(name, 30, None));
        self.title.set_title(name);
        self.says.set_label(&line.text);
        self.says.set_css_classes(&[tone_class(line.tone)]);
        self.kept.set_label(&herder_agent_line::kept_words(name));
        self.placeholder
            .set_label(&herder_agent_line::placeholder(name));
    }

    /// The words kept until an agent runs.
    pub fn words(&self) -> String {
        let buffer = self.words.buffer();
        buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), true)
            .into()
    }

    pub fn set_words(&self, words: &str) {
        self.words.buffer().set_text(words);
    }

    /// Has `changed` told each change of the words kept.
    pub fn connect_words(&self, changed: impl Fn() + 'static) {
        self.words.buffer().connect_changed(move |_| changed());
    }
}

/// What this device keeps of the agent across launches: how far its person has seen it, and
/// the unsent words written to it. Kept in `$XDG_CONFIG_HOME/herder-gtk/agent.ini`.
#[derive(Debug, Default)]
pub struct Kept {
    pub seen: Option<Seen>,
    pub words: String,
    /// `None` keeps it only while the app runs.
    file: Option<PathBuf>,
}

impl Kept {
    pub fn path() -> PathBuf {
        glib::user_config_dir().join("herder-gtk").join("agent.ini")
    }

    pub fn load(file: PathBuf) -> Self {
        let keys = glib::KeyFile::new();
        // None is kept yet, on the first launch.
        let _ = keys.load_from_file(&file, glib::KeyFileFlags::NONE);
        let read = |key: &str| keys.string("agent", key).ok();
        Self {
            seen: read("seen").and_then(|seen| Seen::read(&seen)),
            words: read("words").map(Into::into).unwrap_or_default(),
            file: Some(file),
        }
    }

    /// Keeps it, for this user's eyes only; a failure only forgets it.
    pub fn save(&self) {
        let Some(file) = &self.file else { return };
        let keys = glib::KeyFile::new();
        if let Some(seen) = &self.seen {
            keys.set_string("agent", "seen", &seen.kept());
        }
        keys.set_string("agent", "words", &self.words);
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(file)
            .and_then(|mut file| file.write_all(keys.to_data().as_bytes()));
    }
}

#[cfg(test)]
impl AgentLine {
    /// The line's texts: the mark's, the name, what it says, then its answers; none without
    /// a line.
    pub fn texts(&self) -> Vec<String> {
        if !self.root.get_visible() {
            return Vec::new();
        }
        crate::transcript::texts(self.root.upcast_ref())
    }

    /// The colour of what it says, and what its mark's badge means.
    pub fn looks(&self) -> Option<(Tone, Option<Badge>)> {
        let drawn = self.drawn.borrow();
        drawn.as_ref().map(|(_, line, _)| (line.tone, line.badge))
    }

    /// Clicks the line, or its answer labelled `label`.
    pub fn click(&self, label: Option<&str>) {
        let mut buttons: Vec<gtk::Button> = Vec::new();
        crate::window::find_all_for_test(self.root.upcast_ref(), &mut buttons);
        buttons
            .into_iter()
            .find(|button| match label {
                None => *button == self.open,
                Some(label) => button.label().as_deref() == Some(label),
            })
            .expect("the button")
            .emit_clicked();
    }
}

#[cfg(test)]
impl AgentChat {
    /// Every text the chat shows.
    pub fn texts(&self) -> Vec<String> {
        let child = self.root.visible_child().expect("a page");
        crate::transcript::texts(&child)
    }

    /// Clicks its header's button `tooltip`.
    pub fn click(&self, tooltip: &str) {
        let mut buttons: Vec<gtk::Button> = Vec::new();
        crate::window::find_all_for_test(&self.root.visible_child().expect("a page"), &mut buttons);
        buttons
            .into_iter()
            .find(|button| button.tooltip_text().as_deref() == Some(tooltip))
            .expect("the button")
            .emit_clicked();
    }

    pub fn widget(&self) -> &gtk::Stack {
        &self.root
    }
}
