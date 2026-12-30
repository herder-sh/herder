//! Hub › Add, as the Mac app's: **Add to herder** asks what is being added, then shows the one
//! step to take on it. **Your iPhone or iPad** scans the `herder://fleet` link of every machine
//! this device has, as a QR code. **A web browser** opens app.herder.sh and signs in there, which
//! a Mac or iPhone approves (Linux has no passkey); the line under it names the computers whose
//! browsers reach the hub. **A computer to run agents** runs herder's install, before which it
//! says whether the hub is reached from any network. Linux has no nearby pairing, so the QR code
//! is the phone's step.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, glib};

use crate::WEB_APP;
use crate::remote::{self, Scope};
use herder_client_core::{FleetLink, Machine};
use herder_protocol::{HostId, RemoteAccess, RouteState, RouteStatus, Timestamp};
use qrcode::{Color, QrCode};

use crate::machines::MachineOps;

pub const TITLE: &str = "Add to herder";
pub const QUESTION: &str = "What are you adding?";
/// The QR code's side, in points.
const SIDE: i32 = 168;

/// What a person adds, each with the one step to take on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Phone,
    Browser,
    Computer,
}

impl Choice {
    pub const ALL: [Self; 3] = [Self::Phone, Self::Browser, Self::Computer];

    pub fn title(self) -> &'static str {
        match self {
            Self::Phone => "Your iPhone or iPad",
            Self::Browser => "A web browser",
            Self::Computer => "A computer to run agents",
        }
    }

    pub fn subtitle(self) -> String {
        match self {
            Self::Phone => "Use herder on your phone".to_owned(),
            Self::Browser => format!("Use herder at {WEB_APP} on any computer"),
            Self::Computer => "A Mac or Linux computer".to_owned(),
        }
    }

    /// Its step's title.
    pub fn heading(self) -> &'static str {
        match self {
            Self::Phone => "Add your iPhone or iPad",
            Self::Browser => "Add a web browser",
            Self::Computer => "Add a computer to run agents",
        }
    }
}

/// The phone's step, beside the code.
pub const PHONE_STEP: &str =
    "On your phone, open herder, tap <b>Use a QR code or link instead</b>, then <b>Scan</b>.";

/// The browser's step. Linux has no passkey, so a Mac or iPhone approves.
pub fn browser_step() -> String {
    format!(
        "On that computer, open <b>{WEB_APP}</b> and click <b>Sign in</b>. Approve the code it \
         shows in herder on your Mac or iPhone."
    )
}

/// What runs herder's install and prints the `herder://own` link of the new computer.
pub const INSTALL: &str = "curl -fsSL https://herder.sh/install | sh\nherder service install";
/// What runs a hub in a Kubernetes cluster and prints its link.
pub const KUBERNETES: &str = "kubectl apply -n herder -f https://raw.githubusercontent.com/herder-sh/herder/main/deploy/hub.yaml\nkubectl exec -it -n herder herder-hub-0 -- /herder claim";
/// What prints the link of a computer that runs herder already.
pub const CLAIM: &str = "herder claim";
/// What to do with the link the install prints: Linux has no passkey to own it with.
pub const OWN_STEP: &str = "It prints a link. Open it in herder on your Mac or iPhone, which makes \
     the computer yours with your passkey.";

/// What Add knows of the fleet, for its reachability lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fleet {
    /// The hub's name; `None` with no hub.
    pub hub: Option<String>,
    /// The computers that run herder, whose browsers reach the hub: "this computer" first
    /// when herder runs here.
    pub runs_herder: Vec<String>,
    /// Whether a computer on any network reaches the hub.
    pub remote: bool,
    /// Whether a browser anywhere reaches the hub, at a public `wss://` address.
    pub browser: bool,
    /// Whether this device is signed in as a person, with machines to share with a new device.
    pub can_share: bool,
}

impl Fleet {
    /// The fleet of `machines`, whose hub said `said` of its remote access; `here` is the
    /// machine whose herder runs on this computer.
    pub fn new(machines: &[Machine], said: Option<&RemoteAccess>, here: Option<&HostId>) -> Self {
        let hub = remote::hub_among(machines);
        let public = |hub: &Machine, browser: bool| {
            hub.addresses.iter().any(|address| {
                Scope::of(address) == Scope::Anywhere && (!browser || address.starts_with("wss://"))
            })
        };
        // A browser reaches the hub through herder on its own computer, so only on the
        // computers that sync to that hub.
        let syncs = |host_id: &HostId| {
            hub.is_none_or(|hub| hub.hosts.iter().any(|host| &host.host_id == host_id))
        };
        let mut runs_herder: Vec<String> = Vec::new();
        if here.is_some_and(syncs) {
            runs_herder.push("this computer".to_owned());
        }
        for machine in machines {
            let is_hub = hub.is_some_and(|hub| hub.host_id == machine.host_id);
            if is_hub
                || !syncs(&machine.host_id)
                || Some(&machine.host_id) == here
                || runs_herder.contains(&machine.name)
            {
                continue;
            }
            runs_herder.push(machine.name.clone());
        }
        let up = |route: &Option<RouteStatus>| {
            route
                .as_ref()
                .is_some_and(|route| route.state == RouteState::Up)
        };
        let opened = said
            .is_some_and(|said| said.wireguard.is_some() || up(&said.relay) || up(&said.tunnel));
        Self {
            hub: hub.map(|hub| hub.name.clone()),
            runs_herder,
            remote: hub.is_some_and(|hub| public(hub, false)) || opened,
            browser: hub.is_some_and(|hub| public(hub, true)),
            can_share: machines.iter().any(|m| m.person_id.is_some()),
        }
    }

    fn hub_name(&self) -> &str {
        self.hub.as_deref().unwrap_or("your hub")
    }

    /// The line under the browser's step: the computers whose browsers reach the hub today.
    pub fn reach_line(&self) -> String {
        let hub = self.hub_name();
        match self.runs_herder.as_slice() {
            [] => format!(
                "A browser reaches {hub} only on a computer that runs herder. Install herder \
                 there first."
            ),
            names => format!(
                "Browsers on {} reach {hub}: {} herder. On any other computer, install herder \
                 first.",
                remote::joined(names),
                if names.len() == 1 {
                    "it runs"
                } else {
                    "they run"
                }
            ),
        }
    }

    /// The note before a computer's install, and whether it warns: whether that computer will
    /// reach the hub. `None` with no hub.
    pub fn computer_note(&self) -> Option<(String, bool)> {
        let hub = self.hub.as_deref()?;
        Some(if self.remote {
            (
                format!("{hub} has Remote access on, so a computer on any network reaches it."),
                false,
            )
        } else {
            (
                format!(
                    "{hub} is on your home network only. Put that computer on the same network, \
                     or turn on Remote access for {hub}."
                ),
                true,
            )
        })
    }

    /// Why a browser without herder on its computer can't reach the hub, and what to do.
    pub fn no_herder(&self) -> Vec<String> {
        let hub = self.hub_name();
        if self.browser {
            return vec![
                "Open this link in the browser on that computer. It signs in with your passkey; \
                 nothing to paste."
                    .to_owned(),
            ];
        }
        vec![
            format!(
                "{hub} is on your home network only, so a browser reaches it only through \
                 herder on its own computer."
            ),
            format!(
                "Install herder on that computer and sign it in, then open <b>{WEB_APP}</b> there."
            ),
            format!("Or turn on Remote access for {hub}, then send that browser a sign-in link."),
        ]
    }
}

/// The sign-in link a browser opens without pasting: the web app with `link` in its fragment,
/// which never reaches the web app's server.
pub fn join_link(link: &FleetLink) -> String {
    let link = link.to_string();
    format!(
        "{}#join={}",
        crate::WEB_APP_URL,
        glib::Uri::escape_string(&link, None, false)
    )
}

/// How long `link` works from `now`, as the steps say it: its hub sign-in pass's relay token's
/// expiry, the earliest when there are several. `None` when the link carries none: a pass of
/// a WireGuard peer only, or no pass, says nothing of when.
pub fn lasts(link: &FleetLink, now: Timestamp) -> Option<String> {
    let at: Timestamp = link
        .machines
        .iter()
        .filter_map(|machine| machine.pass.as_ref()?.relay.as_ref())
        .map(|relay| relay.expires_at)
        .min()?;
    let minutes = u64::try_from(at.as_second() - now.as_second())
        .unwrap_or(0)
        .div_ceil(60);
    Some(match minutes {
        0 => "It has expired. Go back and open this again for a new one.".to_owned(),
        1 => "Works for the next minute.".to_owned(),
        n => format!("Works for the next {n} minutes."),
    })
}

/// Opens **Add to herder** over `parent`, on `start`'s step when given, else on what is being
/// added. `ops` makes the link to share; `paste` opens Add machine, which signs this computer
/// in to the machines of a pasted link.
// screen: add
// screen: add-device
pub fn add_device(
    parent: &impl IsA<gtk::Widget>,
    ops: &Rc<dyn MachineOps>,
    fleet: Fleet,
    paste: Option<Rc<dyn Fn()>>,
    start: Option<Choice>,
) -> adw::Dialog {
    let nav = adw::NavigationView::new();
    let dialog = adw::Dialog::builder()
        .title(TITLE)
        .content_width(480)
        .child(&nav)
        .build();
    let fleet = Rc::new(fleet);
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .build();
    list.add_css_class("boxed-list");
    for choice in Choice::ALL {
        let row = adw::ActionRow::builder()
            .title(choice.title())
            .subtitle(choice.subtitle())
            .activatable(true)
            .build();
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        // A new phone or browser signs in from the machines this device shares.
        row.set_sensitive(choice == Choice::Computer || fleet.can_share);
        // Weak, as the row is the dialog's: a strong one would keep it alive once closed.
        let (nav, ops, fleet, paste, dialog) = (
            nav.downgrade(),
            Rc::clone(ops),
            Rc::clone(&fleet),
            paste.clone(),
            dialog.downgrade(),
        );
        row.connect_activated(move |_| {
            if let (Some(nav), Some(dialog)) = (nav.upgrade(), dialog.upgrade()) {
                nav.push(&step(choice, &ops, &fleet, paste.clone(), &dialog));
            }
        });
        list.append(&row);
    }
    let question = label(QUESTION);
    question.add_css_class("dim-label");
    let body = column();
    body.append(&question);
    body.append(&list);
    let cancel = gtk::Button::with_label("Cancel");
    {
        let dialog = dialog.downgrade();
        cancel.connect_clicked(move |_| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
        });
    }
    let header = adw::HeaderBar::builder()
        .show_start_title_buttons(false)
        .show_end_title_buttons(false)
        .build();
    header.pack_start(&cancel);
    let choices = page(TITLE, &header, &body);
    choices.set_tag(Some("choices"));
    nav.add(&choices);
    if let Some(choice) = start {
        nav.push(&step(choice, ops, &fleet, paste, &dialog));
    }
    dialog.present(Some(parent));
    dialog
}

/// A step's page: its body under a header with Back and Done.
fn step(
    choice: Choice,
    ops: &Rc<dyn MachineOps>,
    fleet: &Rc<Fleet>,
    paste: Option<Rc<dyn Fn()>>,
    dialog: &adw::Dialog,
) -> adw::NavigationPage {
    let body = match choice {
        Choice::Phone => phone(ops),
        Choice::Browser => browser(ops, fleet),
        Choice::Computer => computer(fleet, paste, dialog),
    };
    page(choice.heading(), &done_header(dialog), &body)
}

fn done_header(dialog: &adw::Dialog) -> adw::HeaderBar {
    let header = adw::HeaderBar::builder()
        .show_start_title_buttons(false)
        .show_end_title_buttons(false)
        .build();
    let done = gtk::Button::with_label("Done");
    let dialog = dialog.downgrade();
    done.connect_clicked(move |_| {
        if let Some(dialog) = dialog.upgrade() {
            dialog.close();
        }
    });
    header.pack_end(&done);
    header
}

fn page(title: &str, header: &adw::HeaderBar, body: &gtk::Box) -> adw::NavigationPage {
    let view = adw::ToolbarView::new();
    view.add_top_bar(header);
    view.set_content(Some(body));
    adw::NavigationPage::builder()
        .title(title)
        .child(&view)
        .build()
}

fn column() -> gtk::Box {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.set_margin_top(12);
    body.set_margin_bottom(24);
    body.set_margin_start(24);
    body.set_margin_end(24);
    body
}

fn label(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .build()
}

/// A line of `markup`, with **bold** names.
fn marked(markup: &str) -> gtk::Label {
    let label = label("");
    label.set_markup(markup);
    label
}

fn note(text: &str) -> gtk::Label {
    let note = label(text);
    note.add_css_class("dim-label");
    note
}

/// The phone's step: the QR code of the link, its one instruction, and Copy link.
fn phone(ops: &Rc<dyn MachineOps>) -> gtk::Box {
    let body = column();
    let spinner = gtk::Spinner::builder()
        .spinning(true)
        .height_request(SIDE)
        .build();
    body.append(&spinner);
    let shown = body.clone();
    ops.share(Box::new(move |shared| {
        shown.remove(&spinner);
        match shared {
            Ok(link) => show_code(&shown, &link),
            Err(err) => failed(&shown, &err),
        }
    }));
    body
}

/// Couldn't make the link, and why.
fn failed(body: &gtk::Box, err: &str) {
    let heading = label("Couldn’t make the link");
    heading.add_css_class("heading");
    let message = label(err);
    message.set_selectable(true);
    message.add_css_class("error");
    body.append(&heading);
    body.append(&message);
}

/// The code on white beside its instruction, how long it works, and Copy link.
fn show_code(body: &gtk::Box, link: &FleetLink) {
    let text = link.to_string();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    if let Some(texture) = qr_texture(&text) {
        let code = gtk::Image::builder()
            .paintable(&texture)
            .pixel_size(SIDE)
            .valign(gtk::Align::Start)
            .build();
        code.update_property(&[gtk::accessible::Property::Label("QR code of the link")]);
        row.append(&code);
    }
    let side = gtk::Box::new(gtk::Orientation::Vertical, 8);
    side.set_hexpand(true);
    side.append(&marked(PHONE_STEP));
    if let Some(lasts) = lasts(link, Timestamp::now()) {
        side.append(&note(&lasts));
    }
    let copy = copy_button("Copy link", text);
    copy.set_halign(gtk::Align::Start);
    copy.set_margin_top(4);
    side.append(&copy);
    row.append(&side);
    body.append(&row);
}

/// A button that copies `text` and says so.
fn copy_button(title: &str, text: String) -> gtk::Button {
    let copy = gtk::Button::with_label(title);
    copy.add_css_class("pill");
    copy.connect_clicked(move |copy| {
        copy.clipboard().set_text(&text);
        copy.set_label("Copied");
    });
    copy
}

/// The browser's step, the computers whose browsers reach the hub, and No herder on that
/// computer?
// screen: add-browser
fn browser(ops: &Rc<dyn MachineOps>, fleet: &Rc<Fleet>) -> gtk::Box {
    let body = column();
    body.append(&marked(&browser_step()));
    body.append(&note(&fleet.reach_line()));
    let why = gtk::Button::with_label("No herder on that computer?");
    why.add_css_class("flat");
    why.set_halign(gtk::Align::Center);
    why.set_margin_top(6);
    let (ops, fleet) = (Rc::clone(ops), Rc::clone(fleet));
    why.connect_clicked(move |why| {
        let Some(nav) = why
            .ancestor(adw::NavigationView::static_type())
            .and_downcast::<adw::NavigationView>()
        else {
            return;
        };
        let Some(dialog) = why
            .ancestor(adw::Dialog::static_type())
            .and_downcast::<adw::Dialog>()
        else {
            return;
        };
        let body = no_herder(&ops, &fleet);
        nav.push(&page(
            "No herder on that computer",
            &done_header(&dialog),
            &body,
        ));
    });
    body.append(&why);
    body
}

/// Why a browser without herder on its computer can't reach the hub and what to do; Copy link
/// of a sign-in link when a browser anywhere reaches it.
fn no_herder(ops: &Rc<dyn MachineOps>, fleet: &Fleet) -> gtk::Box {
    let body = column();
    for line in fleet.no_herder() {
        body.append(&marked(&line));
    }
    if fleet.browser {
        let spinner = gtk::Spinner::builder().spinning(true).build();
        body.append(&spinner);
        let shown = body.clone();
        ops.share(Box::new(move |shared| {
            shown.remove(&spinner);
            match shared {
                Ok(link) => {
                    let copy = copy_button("Copy link", join_link(&link));
                    copy.add_css_class("suggested-action");
                    copy.set_halign(gtk::Align::Start);
                    shown.append(&copy);
                    if let Some(lasts) = lasts(&link, Timestamp::now()) {
                        shown.append(&note(&lasts));
                    }
                }
                Err(err) => failed(&shown, &err),
            }
        }));
    }
    body
}

/// `command` in a box to select, with a button that copies it.
fn command_box(command: &str) -> gtk::Box {
    let text = gtk::Label::builder()
        .label(command)
        .selectable(true)
        .xalign(0.0)
        .hexpand(true)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::Char)
        .build();
    text.add_css_class("monospace");
    // Selectable by the pointer, but not focused, so it opens unselected.
    text.set_can_focus(false);
    let copy = gtk::Button::from_icon_name("edit-copy-symbolic");
    copy.add_css_class("flat");
    copy.set_valign(gtk::Align::Center);
    copy.set_tooltip_text(Some("Copy"));
    let command = command.to_owned();
    copy.connect_clicked(move |copy| {
        copy.clipboard().set_text(&command);
        copy.set_icon_name("object-select-symbolic");
    });
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.add_css_class("card");
    for side in [text.upcast_ref::<gtk::Widget>(), copy.upcast_ref()] {
        side.set_margin_top(8);
        side.set_margin_bottom(8);
    }
    text.set_margin_start(12);
    copy.set_margin_end(6);
    row.append(&text);
    row.append(&copy);
    row
}

/// The computer's step: the install, what to do with the link it prints, whether that
/// computer will reach the hub, and Other ways.
fn computer(fleet: &Fleet, paste: Option<Rc<dyn Fn()>>, dialog: &adw::Dialog) -> gtk::Box {
    let body = column();
    body.append(&label("On that computer, in a terminal or over SSH, run:"));
    body.append(&command_box(INSTALL));
    body.append(&label(OWN_STEP));
    if let Some((line, warns)) = fleet.computer_note() {
        let line = note(&line);
        if warns {
            line.remove_css_class("dim-label");
            line.add_css_class("warning");
        }
        body.append(&line);
    }
    let others = gtk::Box::new(gtk::Orientation::Vertical, 8);
    others.set_margin_top(8);
    others.append(&label(
        "A hub in Kubernetes: where kubectl reaches your cluster, run:",
    ));
    others.append(&command_box(KUBERNETES));
    others.append(&label(
        "It already runs herder: run this there, for its link.",
    ));
    others.append(&command_box(CLAIM));
    if let Some(paste) = paste {
        others.append(&label(
            "It’s yours already: paste a link from a device you use herder on, to use it here.",
        ));
        let open = gtk::Button::with_label("Paste a link…");
        open.add_css_class("pill");
        open.set_halign(gtk::Align::Start);
        let dialog = dialog.downgrade();
        open.connect_clicked(move |_| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
            paste();
        });
        others.append(&open);
    }
    let expander = gtk::Expander::builder()
        .label("Other ways")
        .child(&others)
        .build();
    body.append(&expander);
    body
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
