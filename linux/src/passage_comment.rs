//! Selected assistant passages become ordinary quoted prompt text, shared with the composer.
use adw::prelude::*;
use gtk::gio;

pub fn prompt(quote: &str, comment: &str, code: bool) -> Option<String> {
    let raw = quote.replace("\r\n", "\n").replace('\r', "\n");
    if raw.trim().is_empty() {
        return None;
    }
    let mut lines: Vec<String> = raw
        .lines()
        .map(|line| line.trim_end_matches([' ', '\t']).to_owned())
        .collect();
    while lines.first().is_some_and(String::is_empty) {
        lines.remove(0);
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    if code {
        let mut run = 0;
        let mut longest = 0;
        for ch in raw.chars() {
            run = if ch == '`' { run + 1 } else { 0 };
            longest = longest.max(run);
        }
        let fence = "`".repeat(3.max(longest + 1));
        lines.insert(0, fence.clone());
        lines.push(fence);
    } else {
        for line in &mut lines {
            if line.trim_start_matches([' ', '\t']).starts_with('>') {
                line.insert(
                    line.len() - line.trim_start_matches([' ', '\t']).len(),
                    '\\',
                );
            }
        }
    }
    let mut text = lines
        .iter()
        .map(|line| {
            if line.is_empty() {
                ">".to_owned()
            } else {
                format!("> {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    if !comment.trim().is_empty() {
        text.push_str("\n\n");
        text.push_str(
            &comment
                .trim()
                .split('\n')
                .map(|line| {
                    let trimmed = line.trim_start_matches([' ', '\t']);
                    if trimmed.starts_with('>') {
                        format!("{}\\{trimmed}", &line[..line.len() - trimmed.len()])
                    } else {
                        line.to_owned()
                    }
                })
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
    Some(text)
}

fn selected(label: &gtk::Label) -> Option<String> {
    let (start, end) = label.selection_bounds()?;
    let length = usize::try_from((end - start).abs()).ok()?;
    let start = usize::try_from(start.min(end)).ok()?;
    let quote: String = label.text().chars().skip(start).take(length).collect();
    (!quote.trim().is_empty()).then_some(quote)
}

/// Add a selection-only context action to each assistant label, including fenced code.
pub fn attach(widget: &gtk::Widget, bottom: &gtk::Stack) {
    if let Some(label) = widget
        .downcast_ref::<gtk::Label>()
        .filter(|label| label.is_selectable())
    {
        let group = gio::SimpleActionGroup::new();
        let action = gio::SimpleAction::new("comment", None);
        action.set_enabled(false);
        let weak_label = label.downgrade();
        let weak_action = action.downgrade();
        let handler = bottom.connect_visible_child_name_notify(move |bottom| {
            if let (Some(label), Some(action)) = (weak_label.upgrade(), weak_action.upgrade()) {
                action.set_enabled(
                    bottom.visible_child_name().as_deref() == Some("composer")
                        && selected(&label).is_some(),
                );
            }
        });
        let stack = bottom.downgrade();
        label.add_weak_ref_notify_local(move || {
            if let Some(stack) = stack.upgrade() {
                stack.disconnect(handler);
            }
        });
        let weak = label.downgrade();
        action.connect_activate(move |_, _| {
            let Some(label) = weak.upgrade() else { return };
            let Some(quote) = selected(&label) else {
                return;
            };
            show_editor(&label, quote);
        });
        // GtkLabel has no selection-change property. Refresh at the context-menu gesture,
        // before GTK opens the menu, for both the pointer and the keyboard.
        let click = gtk::GestureClick::new();
        click.set_button(3);
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = label.downgrade();
        let enabled = action.clone();
        let bottom = bottom.clone();
        let pointer_bottom = bottom.clone();
        click.connect_pressed(move |_, _, _, _| {
            enabled.set_enabled(
                pointer_bottom.visible_child_name().as_deref() == Some("composer")
                    && weak.upgrade().and_then(|label| selected(&label)).is_some(),
            );
        });
        label.add_controller(click);
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = label.downgrade();
        let enabled = action.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk::gdk::Key::Menu || key == gtk::gdk::Key::F10 {
                enabled.set_enabled(
                    bottom.visible_child_name().as_deref() == Some("composer")
                        && weak.upgrade().and_then(|label| selected(&label)).is_some(),
                );
            }
            gtk::glib::Propagation::Proceed
        });
        label.add_controller(keys);
        group.add_action(&action);
        label.insert_action_group("passage", Some(&group));
        let menu = gio::Menu::new();
        menu.append(Some("Comment on Selection"), Some("passage.comment"));
        label.set_extra_menu(Some(&menu));
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        attach(&current, bottom);
        child = current.next_sibling();
    }
}

/// The selected passage's comment field, submitted to the enclosing session.
// screen: passage-comment
fn show_editor(label: &gtk::Label, quote: String) {
    let parent = label.clone();
    let label = label.clone();
    let dialog = adw::AlertDialog::builder()
        .heading("Comment on Selection")
        .build();
    let entry = gtk::Entry::builder()
        .placeholder_text("Add a comment…")
        .activates_default(true)
        .build();
    dialog.set_extra_child(Some(&entry));
    dialog.set_focus(Some(&entry));
    dialog.add_responses(&[("cancel", "Cancel"), ("add", "Add Comment")]);
    dialog.set_default_response(Some("add"));
    dialog.set_close_response("cancel");
    let editor = dialog.downgrade();
    entry.connect_activate(move |entry| {
        // Return belongs to this editor, even if another window owns the default action.
        entry.stop_signal_emission_by_name("activate");
        if let Some(editor) = editor.upgrade() {
            editor.emit_by_name::<()>("response", &[&"add"]);
            editor.close();
        }
    });
    let responded = std::cell::Cell::new(false);
    dialog.connect_response(None, move |_, response| {
        if responded.replace(true) {
            return;
        }
        if response == "add"
            && let Some(text) = prompt(&quote, &entry.text(), label.has_css_class("code"))
        {
            let _ = label.activate_action("session.comment", Some(&text.to_variant()));
        }
    });
    dialog.present(Some(&parent));
}

#[cfg(test)]
pub fn open_selection_menu(label: &gtk::Label) {
    let controllers = label.observe_controllers();
    for index in 0..controllers.n_items() {
        if let Some(click) = controllers.item(index).and_downcast::<gtk::GestureClick>()
            && click.button() == 3
        {
            click.emit_by_name::<()>("pressed", &[&1i32, &0.0f64, &0.0f64]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escapes_comment_markers_and_preserves_nonbreaking_space() {
        assert_eq!(
            prompt("one\u{00a0} \t\ntwo\t", "> Why?\n  > Again", false).as_deref(),
            Some("> one\u{00a0}\n> two\n\n\\> Why?\n  \\> Again")
        );
    }
    #[test]
    fn quotes_do_not_swallow_comments() {
        assert_eq!(
            prompt("first  \n\n> second\t", "Explain", false).as_deref(),
            Some("> first\n>\n> \\> second\n\nExplain")
        );
        assert_eq!(prompt(" \n\t", "Explain", false), None);
    }
    #[test]
    fn code_keeps_indentation_and_cannot_close_its_fence() {
        assert_eq!(
            prompt("  x\n```\n> y", "Why?", true).as_deref(),
            Some("> ````\n>   x\n> ```\n> > y\n> ````\n\nWhy?")
        );
    }
    #[gtk::test]
    fn removing_a_streamed_label_disconnects_its_stack_observer() {
        let bottom = gtk::Stack::new();
        let notify = gtk::glib::subclass::SignalId::lookup("notify", gtk::Stack::static_type())
            .expect("notify signal");
        let detail = Some(gtk::glib::Quark::from_str("visible-child-name"));
        let observed =
            || gtk::glib::signal::signal_has_handler_pending(&bottom, notify, detail, true);
        assert!(!observed());
        let label = gtk::Label::new(Some("Streaming"));
        label.set_selectable(true);
        attach(label.upcast_ref(), &bottom);
        assert!(observed());
        drop(label);
        assert!(!observed());
    }

    #[gtk::test]
    fn selection_action_opens_editor_and_emits_quoted_prompt() {
        use std::cell::RefCell;
        use std::rc::Rc;
        adw::init().expect("adwaita initializes");
        let window = adw::Window::new();
        let column = crate::transcript::assistant("first **😀second** third", false);
        let bottom = gtk::Stack::new();
        bottom.add_named(
            &gtk::Box::new(gtk::Orientation::Vertical, 0),
            Some("composer"),
        );
        bottom.add_named(
            &gtk::Box::new(gtk::Orientation::Vertical, 0),
            Some("question"),
        );
        attach(column.upcast_ref(), &bottom);
        let label = column
            .first_child()
            .and_downcast::<gtk::Label>()
            .expect("paragraph");
        let output = Rc::new(RefCell::new(String::new()));
        let captured = output.clone();
        let count = Rc::new(std::cell::Cell::new(0));
        let calls = count.clone();
        let actions = gio::SimpleActionGroup::new();
        let action = gio::SimpleAction::new("comment", Some(gtk::glib::VariantTy::STRING));
        action.connect_activate(move |_, value| {
            calls.set(calls.get() + 1);
            *captured.borrow_mut() = value.and_then(|v| v.str()).expect("prompt").to_owned();
        });
        actions.add_action(&action);
        window.insert_action_group("session", Some(&actions));
        window.set_content(Some(&column));
        window.set_default_size(600, 300);
        window.present();
        crate::screenshots::settle(std::time::Duration::from_millis(100));
        label.select_region(5, 6);
        assert_eq!(selected(&label), None);
        label.select_region(6, 13);
        assert_eq!(selected(&label).as_deref(), Some("😀second"));
        open_selection_menu(&label);
        label
            .activate_action("passage.comment", None)
            .expect("comment action");
        crate::screenshots::settle(std::time::Duration::from_millis(100));
        let dialog = window
            .visible_dialog()
            .and_downcast::<adw::AlertDialog>()
            .expect("comment editor");
        let entry = dialog
            .extra_child()
            .and_downcast::<gtk::Entry>()
            .expect("comment field");
        entry.set_text("Explain this");
        assert!(entry.activates_default());
        assert_eq!(dialog.default_response().as_deref(), Some("add"));
        assert!(
            dialog
                .focus()
                .is_some_and(|focus| focus == entry || focus.is_ancestor(&entry))
        );
        // Return is handled by the entry's GtkText child, which activates the dialog default.
        entry
            .first_child()
            .and_downcast::<gtk::Text>()
            .expect("entry text")
            .emit_activate();
        crate::screenshots::settle(std::time::Duration::from_millis(100));
        assert_eq!(&*output.borrow(), "> 😀second\n\nExplain this");
        assert_eq!(count.get(), 1);
        // A repeated activation while dismissal finishes cannot add the same quote twice.
        entry.emit_activate();
        crate::screenshots::settle(std::time::Duration::from_millis(100));
        assert_eq!(count.get(), 1);
        bottom.set_visible_child_name("question");
        open_selection_menu(&label);
        label
            .activate_action("passage.comment", None)
            .expect("action exists");
        assert!(window.visible_dialog().is_none());
        window.close();
    }
}
