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

use crate::asks::HubAsk;
use crate::personal_agent::{SCOPE, mark};
use crate::session_view::SessionView;
use crate::transcript::{hbox, vbox};

/// The chat's size, in pixels, where the window has the room.
const CHAT: (i32, i32) = (356, 580);
/// Its width at most where it is a sheet over a narrow window.
const SHEET: i32 = 560;
/// Room left around the chat.
const MARGIN: i32 = 8;

/// Where the chat floats over a wide window: how far it was moved from the bottom right, in
/// pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub right: i32,
    pub bottom: i32,
}

/// What is told where the chat was moved to.
type Moved = Rc<RefCell<Option<Rc<dyn Fn(Place)>>>>;

impl Place {
    /// This place, `left` and `up` from it, with the chat whole where it has `room` to move.
    fn moved(self, left: i32, up: i32, room: (i32, i32)) -> Self {
        Self {
            right: self.right.saturating_add(left).clamp(0, room.0.max(0)),
            bottom: self.bottom.saturating_add(up).clamp(0, room.1.max(0)),
        }
    }
}

/// The chat's size where it floats over `over`, and the room it has to move there.
fn floating(over: &gtk::Overlay) -> ((i32, i32), (i32, i32)) {
    let (width, height) = (over.width() - 2 * MARGIN, over.height() - 2 * MARGIN);
    let size = (CHAT.0.min(width).max(1), CHAT.1.min(height).max(1));
    (size, (width - size.0, height - size.1))
}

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
    drawn: Rc<RefCell<Option<Drawn>>>,
    act: Rc<dyn Fn(Act)>,
    /// Answers the ask from the hub's list the line names.
    asks: Rc<RefCell<crate::asks::Answers>>,
}

/// What the line drew last: the name, the line, the hub's ask it names and where its answer
/// stands, and whether the window is narrow.
type Drawn = (String, Line, Option<(HubAsk, crate::asks::Standing)>, bool);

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
            asks: Rc::default(),
        }
    }

    /// What answers the hub's asks the line names.
    pub fn set_answers(&self, answers: crate::asks::Answers) {
        self.asks.replace(answers);
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows `line` of the agent called `name`; no line for `None`. In a `narrow` window it is
    /// the mark and the text alone: the chat has the name and the answers.
    ///
    /// `ask` is the oldest ask on the hub's list, for a line that says nothing that needs the
    /// person of its own (`docs/specs/asks.md`): then the line names it, with its answer or
    /// Open.
    pub fn show(&self, name: &str, line: Option<&Line>, ask: Option<&HubAsk>, narrow: bool) {
        self.root.set_visible(line.is_some());
        let answers = self.asks.borrow().clone();
        let ask = ask
            .filter(|_| line.is_some_and(|line| line.badge.is_none()))
            .map(|ask| (ask.clone(), answers.standing(&ask.id())));
        let line = line.map(|line| match &ask {
            Some((ask, standing)) => Line {
                text: match &standing.error {
                    Some(error) => error.clone(),
                    None => format!("{}: {}", ask.title(), crate::asks::line(&ask.ask)),
                },
                tone: if standing.error.is_some() {
                    Tone::Error
                } else {
                    Tone::Attention
                },
                badge: Some(Badge::NeedsYou),
                answers: Answers::None,
            },
            None => line.clone(),
        });
        let line = line.as_ref();
        let drawn = line.map(|line| (name.to_owned(), line.clone(), ask.clone(), narrow));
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
        if let Some((ask, standing)) = &ask {
            self.ask_answers(ask, standing, &answers);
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

    /// The answers to a hub's ask: Deny and Allow, or two short choices, as the line has room
    /// for; else Open, which opens its session.
    fn ask_answers(
        &self,
        ask: &HubAsk,
        standing: &crate::asks::Standing,
        answers: &crate::asks::Answers,
    ) {
        use crate::asks::{Reply, Way};
        let fits = |choice: &String| choice.chars().count() <= 20;
        let buttons: Vec<(String, Option<Reply>)> = match crate::asks::way(&ask.ask) {
            // Deny, then Allow: the affirmative button last.
            Way::Decide => vec![
                (
                    "Deny".to_owned(),
                    Some(Reply::Decide(herder_protocol::ApprovalDecision::Deny)),
                ),
                (
                    "Allow".to_owned(),
                    Some(Reply::Decide(herder_protocol::ApprovalDecision::Allow)),
                ),
            ],
            Way::Choices(choices) if choices.len() <= 2 && choices.iter().all(fits) => (0u32..)
                .zip(choices)
                .map(|(index, choice)| (choice, Some(Reply::Choose(index))))
                .collect(),
            _ => vec![("Open".to_owned(), None)],
        };
        for (label, reply) in buttons {
            let button = gtk::Button::builder()
                .label(&label)
                .css_classes(["agent-line-answer"])
                .build();
            let (answers, ask) = (answers.clone(), ask.clone());
            button.connect_clicked(move |_| match &reply {
                Some(reply) => answers.answer(&ask, reply),
                None => answers.open(&ask),
            });
            self.answers.append(&button);
        }
        self.answers.set_sensitive(!standing.sending);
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
    /// Where the person left it; it shows as near to there as the window has room.
    place: Rc<Cell<Place>>,
    /// Told where it was moved to.
    moved: Moved,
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
        let place: Rc<Cell<Place>> = Rc::default();
        let (sheet_now, place_now) = (Rc::clone(&sheet), Rc::clone(&place));
        over.connect_get_child_position(move |over, child| {
            if child != chat.upcast_ref::<gtk::Widget>() {
                return None;
            }
            if sheet_now.get() {
                let width = SHEET.min(over.width() - 2 * MARGIN).max(1);
                let height = (over.height() - 2 * MARGIN).max(1);
                let left = (over.width() - width) / 2;
                return Some(gtk::gdk::Rectangle::new(left, MARGIN, width, height));
            }
            let ((width, height), room) = floating(over);
            let place = place_now.get().moved(0, 0, room);
            Some(gtk::gdk::Rectangle::new(
                over.width() - MARGIN - width - place.right,
                over.height() - MARGIN - height - place.bottom,
                width,
                height,
            ))
        });
        let moved = Moved::default();
        let headers = [view.header().clone(), header];
        move_by(over, headers, &sheet, &place, &moved);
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
            place,
            moved,
        }
    }

    /// Puts it where it was left, and has `moved` told where the person moves it to.
    pub fn set_place(&self, place: Place, moved: impl Fn(Place) + 'static) {
        self.place.set(place);
        self.moved.replace(Some(Rc::new(moved)));
        self.root.queue_resize();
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

/// Has a drag of one of `headers` move the chat over `over` to its `place`, and tells `moved`
/// at its end. The gesture is `over`'s, which stays where it is as the chat moves.
fn move_by(
    over: &gtk::Overlay,
    headers: [adw::HeaderBar; 2],
    sheet: &Rc<Cell<bool>>,
    place: &Rc<Cell<Place>>,
    moved: &Moved,
) {
    let drag = gtk::GestureDrag::new();
    // Ahead of the header bar itself, which would move the window.
    drag.set_propagation_phase(gtk::PropagationPhase::Capture);
    // Where the chat was as the drag began, while one moves it, and whether a button still has
    // the press: it does until the pointer went far enough to be a drag.
    let from: Rc<Cell<Option<(Place, bool)>>> = Rc::default();
    let (sheet, start, now) = (Rc::clone(sheet), Rc::clone(&from), Rc::clone(place));
    drag.connect_drag_begin(move |drag, x, y| {
        start.set(None);
        let Some(over) = drag.widget().and_downcast::<gtk::Overlay>() else {
            return;
        };
        // A press in a menu over the header is the menu's.
        let outside = drag
            .current_event()
            .is_some_and(|event| event.surface() != over.native().and_then(|n| n.surface()));
        let pressed: Vec<gtk::Widget> = std::iter::successors(
            over.pick(x, y, gtk::PickFlags::DEFAULT),
            gtk::Widget::parent,
        )
        .collect();
        let on_header = pressed
            .iter()
            .any(|w| headers.iter().any(|header| w == header));
        if sheet.get() || outside || !on_header {
            drag.set_state(gtk::EventSequenceState::Denied);
            return;
        }
        let on_button = pressed.iter().any(|w| w.is::<gtk::Button>());
        if !on_button {
            drag.set_state(gtk::EventSequenceState::Claimed);
        }
        start.set(Some((now.get().moved(0, 0, floating(&over).1), on_button)));
    });
    let (dragged, now) = (Rc::clone(&from), Rc::clone(place));
    drag.connect_drag_update(move |drag, x, y| {
        let over = drag.widget().and_downcast::<gtk::Overlay>();
        if let (Some(over), Some((from, on_button))) = (over, dragged.get()) {
            let (x, y) = (x.round() as i32, y.round() as i32);
            if on_button {
                if !over.drag_check_threshold(0, 0, x, y) {
                    return;
                }
                drag.set_state(gtk::EventSequenceState::Claimed);
                dragged.set(Some((from, false)));
            }
            now.set(from.moved(-x, -y, floating(&over).1));
            over.queue_allocate();
        }
    });
    let (now, moved) = (Rc::clone(place), Rc::clone(moved));
    drag.connect_drag_end(move |_, _, _| {
        let moved = moved.borrow().clone();
        if let (Some((_, false)), Some(moved)) = (from.take(), moved) {
            moved(now.get());
        }
    });
    over.add_controller(drag);
}

/// What this device keeps of the agent across launches: how far its person has seen it, the
/// unsent words written to it, and where its chat was left. Kept in `$XDG_CONFIG_HOME/herder-gtk/agent.ini`.
#[derive(Debug, Default)]
pub struct Kept {
    pub seen: Option<Seen>,
    pub words: String,
    pub place: Place,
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
            place: Place {
                right: keys.integer("agent", "right").unwrap_or_default(),
                bottom: keys.integer("agent", "bottom").unwrap_or_default(),
            },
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
        keys.set_integer("agent", "right", self.place.right);
        keys.set_integer("agent", "bottom", self.place.bottom);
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
        drawn
            .as_ref()
            .map(|(_, line, _, _)| (line.tone, line.badge))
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
        self.button(tooltip).emit_clicked();
    }

    /// The middle of its header's button `tooltip`, as a point of the chat.
    pub fn centre_of(&self, tooltip: &str) -> (f32, f32) {
        let place = self.button(tooltip).compute_bounds(&self.root);
        let centre = place.expect("its place").center();
        (centre.x(), centre.y())
    }

    fn button(&self, tooltip: &str) -> gtk::Button {
        let mut buttons: Vec<gtk::Button> = Vec::new();
        crate::window::find_all_for_test(&self.root.visible_child().expect("a page"), &mut buttons);
        buttons
            .into_iter()
            .find(|button| button.tooltip_text().as_deref() == Some(tooltip))
            .expect("the button")
    }

    pub fn widget(&self) -> &gtk::Stack {
        &self.root
    }

    /// Drags from `start`, a point of the chat, by `by`, as the pointer does.
    pub fn drag(&self, start: (f32, f32), by: (f64, f64)) {
        let over = self.root.parent().expect("the overlay");
        let start = gtk::graphene::Point::new(start.0, start.1);
        let start = self.root.compute_point(&over, &start).expect("a point");
        let (x, y) = (f64::from(start.x()), f64::from(start.y()));
        let controllers = over.observe_controllers();
        let drag = (0..controllers.n_items())
            .find_map(|at| {
                let item = controllers.item(at)?;
                item.downcast::<gtk::GestureDrag>().ok()
            })
            .expect("the overlay's drag");
        drag.emit_by_name::<()>("drag-begin", &[&x, &y]);
        for signal in ["drag-update", "drag-end"] {
            drag.emit_by_name::<()>(signal, &[&by.0, &by.1]);
        }
    }
}
