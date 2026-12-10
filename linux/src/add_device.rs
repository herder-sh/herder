//! Add › A device of yours, as the Mac app's: it waits for the new device and says what to do
//! there, and shows the `herder://fleet` link of every machine this device has as a QR code to
//! scan, or a link to copy. A new device nearby asking for it is the Apple apps' only.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, glib};
use qrcode::{Color, QrCode};

use crate::machines::MachineOps;

pub const TITLE: &str = "Waiting for your new device…";
pub const SUBTITLE: &str = "On the new device, open herder and choose Set up from my other device.";
/// The QR code's side, in points.
const SIDE: i32 = 180;

/// What to do with the code, and what it holds.
pub fn note(machines: usize) -> String {
    let yours = if machines == 1 {
        "your machine’s name and address".to_owned()
    } else {
        format!("the names and addresses of your {machines} machines")
    };
    format!(
        "Scan it with the new device’s camera, or copy the link and paste it in herder there. \
         It holds {yours}, not keys: each machine still asks the new device for your passkey."
    )
}

/// Opens the dialog over `parent` and asks `ops` for the link to show.
// screen: add-device
pub fn add_device(parent: &impl IsA<gtk::Widget>, ops: &Rc<dyn MachineOps>) {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 10);
    let spinner = gtk::Spinner::builder()
        .spinning(true)
        .height_request(SIDE)
        .build();
    content.append(&spinner);
    let dialog = adw::AlertDialog::builder()
        .heading(TITLE)
        .body(SUBTITLE)
        .extra_child(&content)
        .default_response("copy")
        .close_response("close")
        .build();
    dialog.add_responses(&[("close", "Close"), ("copy", "Copy Link")]);
    dialog.set_response_appearance("copy", adw::ResponseAppearance::Suggested);
    dialog.set_response_enabled("copy", false);
    let link = Rc::new(std::cell::RefCell::new(None::<String>));
    let copied = Rc::clone(&link);
    dialog.connect_response(Some("copy"), move |dialog, _| {
        // The code stays up to scan after the link is copied.
        dialog.set_can_close(false);
        if let Some(link) = copied.borrow().as_deref() {
            dialog.clipboard().set_text(link);
            dialog.set_response_label("copy", "Copied");
        }
    });
    let closing = dialog.clone();
    dialog.connect_response(Some("close"), move |_, _| {
        closing.set_can_close(true);
        closing.force_close();
    });
    let shown = dialog.clone();
    ops.share(Box::new(move |shared| {
        content.remove(&spinner);
        match shared {
            Ok(shared) => {
                let text = shared.to_string();
                show(&content, &text, shared.machines.len());
                *link.borrow_mut() = Some(text);
                shown.set_response_enabled("copy", true);
            }
            Err(err) => {
                let heading = gtk::Label::builder()
                    .label("Couldn’t make the code")
                    .xalign(0.0)
                    .build();
                heading.add_css_class("heading");
                let message = gtk::Label::builder()
                    .label(err)
                    .xalign(0.0)
                    .wrap(true)
                    .selectable(true)
                    .build();
                message.add_css_class("error");
                content.append(&heading);
                content.append(&message);
            }
        }
    }));
    dialog.present(Some(parent));
}

/// "Or scan this code", the code on white, and what it holds.
fn show(content: &gtk::Box, link: &str, machines: usize) {
    let heading = gtk::Label::builder()
        .label("Or scan this code")
        .xalign(0.0)
        .build();
    heading.add_css_class("heading");
    content.append(&heading);
    if let Some(texture) = qr_texture(link) {
        let code = gtk::Image::builder()
            .paintable(&texture)
            .pixel_size(SIDE)
            .halign(gtk::Align::Center)
            .build();
        code.update_property(&[gtk::accessible::Property::Label("QR code of the link")]);
        content.append(&code);
    }
    let note = gtk::Label::builder()
        .label(note(machines))
        .xalign(0.0)
        .wrap(true)
        .build();
    note.add_css_class("caption");
    note.add_css_class("dim-label");
    content.append(&note);
}

/// Each module as a square of pixels, with a quiet zone of white: scaled down sharp.
const MODULE: usize = 8;
const QUIET: usize = 4;

/// `link` as a QR code, black on white; `None` for one too long to encode.
pub fn qr_texture(link: &str) -> Option<gdk::MemoryTexture> {
    let code = QrCode::new(link.as_bytes()).ok()?;
    let width = code.width();
    let colors = code.to_colors();
    let side = (width + 2 * QUIET) * MODULE;
    let mut pixels = vec![0xff_u8; side * side * 3];
    for (index, color) in colors.iter().enumerate() {
        if *color != Color::Dark {
            continue;
        }
        let (column, row) = (index % width + QUIET, index / width + QUIET);
        for y in row * MODULE..(row + 1) * MODULE {
            let start = (y * side + column * MODULE) * 3;
            pixels[start..start + MODULE * 3].fill(0);
        }
    }
    let side = i32::try_from(side).ok()?;
    Some(gdk::MemoryTexture::new(
        side,
        side,
        gdk::MemoryFormat::R8g8b8,
        &glib::Bytes::from_owned(pixels),
        usize::try_from(side).ok()? * 3,
    ))
}
