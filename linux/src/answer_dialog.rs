//! An alert dialog that stays open while its answer is checked or carried out.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

/// Keeps `dialog` open when a response is clicked, for its handler to show how that went and
/// close it with `force_close`. Its close response and Escape still close it, unless the close
/// response is disabled.
///
/// Stopping it in the response's handler is too late: libadwaita closes a dialog that can
/// close before it says which response was clicked.
pub fn stays_open(dialog: &adw::AlertDialog) {
    dialog.set_can_close(false);
    // Every click asks to close, then says its response; Escape only asks. Closing says the
    // close response too, with nothing asked, and must not close the dialog again.
    let asked = Rc::new(Cell::new(false));
    let asking = Rc::clone(&asked);
    dialog.connect_response(None, move |dialog, response| {
        if asking.take() && response == dialog.close_response() {
            dialog.force_close();
        }
    });
    dialog.connect_close_attempt(move |dialog| {
        asked.set(true);
        let (dialog, asked) = (dialog.clone(), Rc::clone(&asked));
        glib::idle_add_local_once(move || {
            if asked.take() && dialog.is_response_enabled(&dialog.close_response()) {
                dialog.force_close();
            }
        });
    });
}
