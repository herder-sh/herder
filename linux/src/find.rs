//! Find in a transcript, as the Mac's `FindBar`: the query, where the find is among the
//! blocks it matches, and the buttons to step through them. Every matching block is marked,
//! the one the find is on more strongly, and scrolled into view.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, glib, graphene};

use crate::transcript::hbox;

/// The blocks of the transcript, in order.
pub type Blocks = Rc<dyn Fn() -> Vec<gtk::Widget>>;

/// Every label's text under `widget`, folded or not: what a find looks in.
pub fn search_text(widget: &gtk::Widget) -> String {
    let mut out = String::new();
    if let Some(label) = widget.downcast_ref::<gtk::Label>() {
        out.push_str(&label.text());
        out.push('\n');
    }
    let mut child = widget.first_child();
    while let Some(next) = child {
        out.push_str(&search_text(&next));
        child = next.next_sibling();
    }
    out
}

/// The indices of `texts` that hold `query`, ignoring case.
pub fn matches(texts: &[String], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    texts
        .iter()
        .enumerate()
        .filter(|(_, text)| text.to_lowercase().contains(&query))
        .map(|(at, _)| at)
        .collect()
}

/// The match after `current`, or before it with `by` -1, wrapping around; with none current,
/// the last, the one nearest the end where a session is read.
pub fn step(current: Option<usize>, by: isize, matches: &[usize]) -> Option<usize> {
    let at = current.and_then(|current| matches.iter().position(|m| *m == current));
    match at {
        None => matches.last().copied(),
        Some(at) => {
            let count = matches.len() as isize;
            let next = (at as isize + by).rem_euclid(count);
            matches.get(next as usize).copied()
        }
    }
}

#[derive(Default)]
struct State {
    /// The block the find is on.
    current: Option<usize>,
    matches: Vec<usize>,
    /// The blocks marked, to unmark.
    marked: Vec<gtk::Widget>,
}

/// The bar, over the transcript. Cheap to clone.
// screen: find
#[derive(Clone)]
pub struct FindBar {
    revealer: gtk::Revealer,
    entry: gtk::Text,
    position: gtk::Label,
    previous: gtk::Button,
    next: gtk::Button,
    blocks: Blocks,
    scroller: gtk::ScrolledWindow,
    state: Rc<RefCell<State>>,
}

impl FindBar {
    /// A find over `blocks`, scrolling `scroller` to the match.
    pub fn new(blocks: Blocks, scroller: &gtk::ScrolledWindow) -> Self {
        let entry = gtk::Text::builder()
            .placeholder_text("Find in transcript")
            .hexpand(false)
            .width_chars(10)
            .max_width_chars(26)
            .build();
        let position = gtk::Label::builder()
            .css_classes(["dim-label", "caption", "numeric"])
            .build();
        let previous = gtk::Button::builder()
            .icon_name("go-up-symbolic")
            .tooltip_text("Previous match (Shift+Ctrl+G)")
            .css_classes(["flat", "circular"])
            .build();
        let next = gtk::Button::builder()
            .icon_name("go-down-symbolic")
            .tooltip_text("Next match (Ctrl+G)")
            .css_classes(["flat", "circular"])
            .build();
        let done = gtk::Button::builder()
            .label("Done")
            .css_classes(["flat", "heading"])
            .build();
        let bar = hbox(8);
        bar.add_css_class("find-bar");
        let icon = gtk::Image::from_icon_name("system-search-symbolic");
        icon.add_css_class("dim-label");
        bar.append(&icon);
        bar.append(&entry);
        bar.append(&position);
        bar.append(&previous);
        bar.append(&next);
        bar.append(&done);
        let revealer = gtk::Revealer::builder()
            .child(&bar)
            .halign(gtk::Align::End)
            .valign(gtk::Align::Start)
            .margin_top(8)
            .margin_end(12)
            .transition_type(gtk::RevealerTransitionType::Crossfade)
            .build();
        let this = Self {
            revealer,
            entry,
            position,
            previous,
            next,
            blocks,
            scroller: scroller.clone(),
            state: Rc::default(),
        };
        let find = this.clone();
        this.entry.connect_changed(move |_| find.search());
        let find = this.clone();
        this.previous.connect_clicked(move |_| find.step(-1));
        let find = this.clone();
        this.next.connect_clicked(move |_| find.step(1));
        let find = this.clone();
        done.connect_clicked(move |_| find.close());
        // Return walks up to older matches, as the find starts at the newest; with Shift,
        // back down. Escape closes.
        let keys = gtk::EventControllerKey::new();
        let find = this.clone();
        keys.connect_key_pressed(move |_, key, _, modifiers| match key {
            gdk::Key::Return | gdk::Key::KP_Enter => {
                find.step(if modifiers.contains(gdk::ModifierType::SHIFT_MASK) {
                    1
                } else {
                    -1
                });
                glib::Propagation::Stop
            }
            gdk::Key::Escape => {
                find.close();
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
        this.entry.add_controller(keys);
        this
    }

    pub fn widget(&self) -> &gtk::Revealer {
        &self.revealer
    }

    /// Opens the bar with the focus in its field.
    pub fn open(&self) {
        self.revealer.set_reveal_child(true);
        self.entry.grab_focus();
        self.search();
    }

    pub fn is_open(&self) -> bool {
        self.revealer.reveals_child()
    }

    /// Steps to the next match, or the previous with `by` -1.
    pub fn step(&self, by: isize) {
        if !self.is_open() {
            return;
        }
        {
            let mut state = self.state.borrow_mut();
            state.current = step(state.current, by, &state.matches);
        }
        self.mark(true);
    }

    pub fn close(&self) {
        self.revealer.set_reveal_child(false);
        self.unmark();
        self.state.borrow_mut().current = None;
    }

    /// Finds again, as the query or the transcript changed: the find stays on its block while
    /// the query still matches it, else lands on the newest.
    pub fn search(&self) {
        if !self.is_open() {
            return;
        }
        let blocks = (self.blocks)();
        let texts: Vec<String> = blocks.iter().map(search_text).collect();
        let found = matches(&texts, &self.entry.text());
        let moved = {
            let mut state = self.state.borrow_mut();
            let stays = state.current.is_some_and(|c| found.contains(&c));
            state.matches = found;
            if !stays {
                state.current = step(None, -1, &state.matches);
            }
            !stays
        };
        self.mark(moved);
    }

    fn unmark(&self) {
        for widget in std::mem::take(&mut self.state.borrow_mut().marked) {
            widget.remove_css_class("find-match");
            widget.remove_css_class("find-current");
        }
    }

    /// Marks the matches and says where the find is; `scroll` brings the current into view.
    fn mark(&self, scroll: bool) {
        self.unmark();
        let blocks = (self.blocks)();
        let (current, matches) = {
            let state = self.state.borrow();
            (state.current, state.matches.clone())
        };
        let mut marked = Vec::new();
        for at in &matches {
            if let Some(widget) = blocks.get(*at) {
                widget.add_css_class(if Some(*at) == current {
                    "find-current"
                } else {
                    "find-match"
                });
                marked.push(widget.clone());
            }
        }
        self.state.borrow_mut().marked = marked;
        let query = self.entry.text();
        self.position.set_visible(!query.is_empty());
        self.position.set_label(
            &match current.and_then(|c| matches.iter().position(|m| *m == c)) {
                Some(at) => format!("{} of {}", at + 1, matches.len()),
                None => "No matches".to_owned(),
            },
        );
        self.previous.set_sensitive(!matches.is_empty());
        self.next.set_sensitive(!matches.is_empty());
        if scroll && let Some(widget) = current.and_then(|c| blocks.get(c)).cloned() {
            let scroller = self.scroller.clone();
            glib::idle_add_local_once(move || scroll_to(&scroller, &widget));
        }
    }

    /// Types `query` in the field.
    #[cfg(test)]
    pub fn type_query(&self, query: &str) {
        self.entry.set_text(query);
    }

    /// Where the find is, as the bar says it.
    #[cfg(test)]
    pub fn position(&self) -> String {
        self.position.label().to_string()
    }

    /// The block the find is on.
    #[cfg(test)]
    pub fn current(&self) -> Option<usize> {
        self.state.borrow().current
    }
}

/// Scrolls `scroller` so `widget`, inside it, shows near its top.
pub fn scroll_to(scroller: &gtk::ScrolledWindow, widget: &gtk::Widget) {
    let Some(content) = scroller.child() else {
        return;
    };
    if let Some(point) = widget.compute_point(&content, &graphene::Point::new(0.0, 0.0)) {
        let adjustment = scroller.vadjustment();
        adjustment.set_value(f64::from(point.y()) - 48.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_find_starts_at_the_newest_match_and_wraps() {
        let texts = ["Add a Health check", "ok", "health is fine"].map(str::to_owned);
        let found = matches(&texts, "HEALTH");
        assert_eq!(found, [0, 2]);
        assert_eq!(step(None, -1, &found), Some(2));
        assert_eq!(step(Some(2), -1, &found), Some(0));
        assert_eq!(step(Some(0), -1, &found), Some(2));
        assert_eq!(step(Some(2), 1, &found), Some(0));
        assert!(matches(&texts, " ").is_empty());
        assert_eq!(step(None, 1, &[]), None);
    }
}
