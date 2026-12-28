//! An alert dialog that stays open while its answer is checked or carried out.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

/// Keeps `dialog` open when a response is clicked, for its handler to show how that went. Its
/// close response and Escape still close it. Returns what closes it once the answer is carried
/// out, which does nothing when the person closed it meanwhile.
///
/// Stopping it in the response's handler is too late: libadwaita closes a dialog that can
/// close before it says which response was clicked.
pub fn stays_open(dialog: &adw::AlertDialog) -> Rc<dyn Fn()> {
    dialog.set_can_close(false);
    let closed = Rc::new(Cell::new(false));
    let told = Rc::clone(&closed);
    dialog.connect_closed(move |_| told.set(true));
    let weak = dialog.downgrade();
    let close: Rc<dyn Fn()> = Rc::new(move || {
        if let Some(dialog) = weak.upgrade()
            && !closed.get()
        {
            dialog.force_close();
        }
    });
    // Every click asks to close, then says its response; Escape only asks. Closing says the
    // close response too, by when `close` does nothing.
    let asked = Rc::new(Cell::new(false));
    let (asking, closing) = (Rc::clone(&asked), Rc::clone(&close));
    dialog.connect_response(None, move |dialog, response| {
        asking.set(false);
        if response == dialog.close_response() {
            closing();
        }
    });
    let closing = Rc::clone(&close);
    dialog.connect_close_attempt(move |_| {
        asked.set(true);
        let (asked, close) = (Rc::clone(&asked), Rc::clone(&closing));
        glib::idle_add_local_once(move || {
            if asked.take() {
                close();
            }
        });
    });
    close
}

/// Stops `task`, which carries out an answer of `dialog`, when the dialog closes. It is dropped
/// too, with the command it waits on, which would else be sent once its machine is back.
pub fn stop_on_close(dialog: &adw::AlertDialog, task: glib::JoinHandle<()>) {
    let task = Cell::new(Some(task));
    dialog.connect_closed(move |_| {
        if let Some(task) = task.take() {
            task.abort();
        }
    });
}
