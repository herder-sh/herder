//! Add › A device of yours, as the Mac app's: what is being added and what to do on it, and the
//! `herder://fleet` link of every machine this device has as a QR code to scan, beside a button
//! that copies it. A new device nearby asking for it is the Apple apps' only.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, glib};
use herder_client_core::FleetLink;
use herder_protocol::Timestamp;
use qrcode::{Color, QrCode};

use crate::machines::MachineOps;

pub const TITLE: &str = "Add a device";
pub const SUBTITLE: &str = "What are you adding?";
/// The QR code's side, in points.
const SIDE: i32 = 180;

/// What a person adds, each with what to do on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewDevice {
    Phone,
    Browser,
    Computer,
}

impl NewDevice {
    pub const ALL: [Self; 3] = [Self::Phone, Self::Browser, Self::Computer];

    pub fn label(self) -> &'static str {
        match self {
            Self::Phone => "A phone",
            Self::Browser => "A browser",
            Self::Computer => "Another computer",
        }
    }

    /// What to do on the new device with the link or its code.
    pub fn instruction(self) -> &'static str {
        match self {
            Self::Phone => "Open herder on it and scan this code with its camera.",
            Self::Browser => concat!("Open ", web_app!(), " on it and paste this link."),
            Self::Computer => {
                concat!(
                    "Open herder on it and paste this link. No app there? Open ",
                    web_app!(),
                    " instead."
                )
            }
        }
    }
}

/// What the link holds, under the button.
pub const NOTE: &str = "It holds your machines’ names and addresses, not keys. The new device still signs in with \
     your passkey.";

/// When `link` stops working, as the dialog says it: its hub sign-in pass's relay token's
/// expiry, the earliest when there are several. `None` when the link carries none: a pass of
/// a WireGuard peer only, or no pass, says nothing of when.
pub fn expiry(link: &FleetLink) -> Option<String> {
    let at: Timestamp = link
        .machines
        .iter()
        .filter_map(|machine| machine.pass.as_ref()?.relay.as_ref())
        .map(|relay| relay.expires_at)
        .min()?;
    let clock = at
        .to_zoned_datetime(jiff::tz::TimeZone::system())
        .strftime("%H:%M");
    Some(format!("Works until {clock}. Make a new one after that."))
}

/// Opens the dialog over `parent` and asks `ops` for the link to show.
// screen: add-device
pub fn add_device(parent: &impl IsA<gtk::Widget>, ops: &Rc<dyn MachineOps>) {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    let choices = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    choices.add_css_class("linked");
    choices.set_halign(gtk::Align::Center);
    let instruction = gtk::Label::builder()
        .label(NewDevice::Browser.instruction())
        .xalign(0.0)
        .wrap(true)
        .build();
    instruction.add_css_class("heading");
    let mut first: Option<gtk::ToggleButton> = None;
    for device in NewDevice::ALL {
        let button = gtk::ToggleButton::builder()
            .label(device.label())
            .active(device == NewDevice::Browser)
            .build();
        if let Some(first) = &first {
            button.set_group(Some(first));
        } else {
            first = Some(button.clone());
        }
        let instruction = instruction.clone();
        button.connect_toggled(move |button| {
            if button.is_active() {
                instruction.set_label(device.instruction());
            }
        });
        choices.append(&button);
    }
    content.append(&choices);
    content.append(&instruction);
    let spinner = gtk::Spinner::builder()
        .spinning(true)
        .height_request(SIDE)
        .build();
    content.append(&spinner);
    let dialog = adw::AlertDialog::builder()
        .heading(TITLE)
        .body(SUBTITLE)
        .extra_child(&content)
        .default_response("close")
        .close_response("close")
        .build();
    dialog.add_responses(&[("close", "Done")]);
    ops.share(Box::new(move |shared| {
        content.remove(&spinner);
        match shared {
            Ok(shared) => show(&content, &shared),
            Err(err) => {
                let heading = gtk::Label::builder()
                    .label("Couldn’t make the link")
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

/// The code on white, beside Copy link, when the link expires, and what it holds.
fn show(content: &gtk::Box, link: &FleetLink) {
    let text = link.to_string();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    if let Some(texture) = qr_texture(&text) {
        let code = gtk::Image::builder()
            .paintable(&texture)
            .pixel_size(SIDE)
            .valign(gtk::Align::Center)
            .build();
        code.update_property(&[gtk::accessible::Property::Label("QR code of the link")]);
        row.append(&code);
    }
    let side = gtk::Box::new(gtk::Orientation::Vertical, 8);
    side.set_valign(gtk::Align::Center);
    side.set_hexpand(true);
    let copy = gtk::Button::builder().label("Copy link").build();
    copy.add_css_class("suggested-action");
    copy.add_css_class("pill");
    copy.connect_clicked(move |copy| {
        copy.clipboard().set_text(&text);
        copy.set_label("Copied");
    });
    side.append(&copy);
    if let Some(until) = expiry(link) {
        let until = gtk::Label::builder()
            .label(until)
            .xalign(0.0)
            .wrap(true)
            .build();
        until.add_css_class("dim-label");
        side.append(&until);
    }
    let note = gtk::Label::builder()
        .label(NOTE)
        .xalign(0.0)
        .wrap(true)
        .max_width_chars(28)
        .build();
    note.add_css_class("caption");
    note.add_css_class("dim-label");
    side.append(&note);
    row.append(&side);
    content.append(&row);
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
