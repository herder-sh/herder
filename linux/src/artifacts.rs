//! What an agent published with herder's `publish` tool to show its work, as the Mac's
//! `Artifact`: a card in the thread with its title, type and size, Open in browser and Open,
//! and Download and Copy link in its menu; Open shows it in the viewer, the Mac's `ArtifactViewer`.
//!
//! The viewer shows pictures (fitting, zoomed with Ctrl+plus, Ctrl+minus, Ctrl+0 for actual
//! size and Ctrl+9 to fit), recordings and text. Pages and PDFs open in the browser: the app
//! has no web or PDF engine. A React or Markdown artifact is a page too: the browser opens it
//! as its machine renders it, as the hub's viewer previews it, and the viewer shows its source. Ctrl+[ and Ctrl+] step through the session's other artifacts;
//! Escape closes.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use herder_protocol::{ArtifactVersion, Attachment, AttachmentId, Timestamp};

use crate::images::{Fetch, size};
use crate::transcript::{hbox, vbox};

/// An artifact the session published.
#[derive(Clone, Debug, PartialEq)]
pub struct Artifact {
    pub title: String,
    pub attachment: Attachment,
    /// The public link; `None` when the project keeps its artifacts private.
    pub url: Option<String>,
    /// When `url` stops working; `None` when it never does.
    pub expires_at: Option<Timestamp>,
    /// Which artifact it is a version of; `None` when the publish has no history.
    pub version: Option<ArtifactVersion>,
}

/// How an artifact shows, by its name's extension, as the daemon picks its media type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Image,
    Video,
    Page,
    Pdf,
    Text,
    File,
}

impl Artifact {
    pub fn name(&self) -> &str {
        self.attachment.name.as_deref().unwrap_or("artifact")
    }

    fn extension(&self) -> String {
        Path::new(self.name())
            .extension()
            .map(|ext| ext.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    }

    pub fn kind(&self) -> Kind {
        match self.extension().as_str() {
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" => Kind::Image,
            "mp4" | "m4v" | "mov" | "webm" => Kind::Video,
            "html" | "htm" | "svg" | "md" | "markdown" | "tsx" | "jsx" => Kind::Page,
            "pdf" => Kind::Pdf,
            "txt" | "log" | "json" | "csv" | "diff" | "patch" | "xml" | "yaml" | "yml" | "toml"
            | "swift" | "rs" | "py" | "js" | "ts" | "go" | "java" | "c" | "cpp" | "rb" | "sh" => {
                Kind::Text
            }
            _ => Kind::File,
        }
    }

    /// Whether its page is rendered by its machine, as the hub's viewer previews it: React
    /// and Markdown. Download still saves the source, which the viewer shows.
    pub fn rendered(&self) -> bool {
        matches!(self.extension().as_str(), "md" | "markdown" | "tsx" | "jsx")
    }

    /// What it is and how big: "HTML · 24 KB".
    pub fn summary(&self) -> String {
        let ext = self.extension();
        let kind = if ext.is_empty() {
            "File".to_owned()
        } else {
            ext.to_uppercase()
        };
        format!("{kind} · {}", size(self.attachment.size))
    }

    /// The link to offer at `now`: none once it expired, or when there is none.
    pub fn link(&self, now: Timestamp) -> Option<&str> {
        let url = self.url.as_deref()?;
        self.expires_at
            .is_none_or(|expires| expires > now)
            .then_some(url)
    }

    /// What its line in the thread says after its title: "PNG · 774 KB · Public link".
    pub fn details(&self, now: Timestamp) -> String {
        let reach = if self.link(now).is_some() {
            "Public link"
        } else if self.url.is_none() {
            "No public link"
        } else {
            "Link expired"
        };
        format!("{} · {reach}", self.summary())
    }

    /// Whether `other` is a version of the same artifact. A publish without history is its own.
    pub fn same(&self, other: &Artifact) -> bool {
        match (&self.version, &other.version) {
            (Some(a), Some(b)) => a.artifact_id == b.artifact_id,
            _ => self.attachment.attachment_id == other.attachment.attachment_id,
        }
    }

    pub fn icon(&self) -> &'static str {
        match self.kind() {
            Kind::Image => "image-x-generic-symbolic",
            Kind::Video => "video-x-generic-symbolic",
            Kind::Page => "text-html-symbolic",
            Kind::Pdf | Kind::File => "x-office-document-symbolic",
            Kind::Text => "text-x-generic-symbolic",
        }
    }

    /// `data` as a file of its own name, for what opens files: the browser, a player. The
    /// same artifact always lands on the same file.
    fn file(&self, data: &[u8]) -> Result<PathBuf, String> {
        self.file_named(Path::new(self.name()).file_name().unwrap_or_default(), data)
    }

    /// Its rendered page as a file the browser opens: its name with `.html` added.
    fn page_file(&self, page: &[u8]) -> Result<PathBuf, String> {
        let name = Path::new(self.name()).file_name().unwrap_or_default();
        let mut name = name.to_os_string();
        name.push(".html");
        self.file_named(&name, page)
    }

    fn file_named(&self, name: &std::ffi::OsStr, data: &[u8]) -> Result<PathBuf, String> {
        let dir = glib::tmp_dir()
            .join("herder-artifacts")
            .join(self.attachment.attachment_id.as_str());
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let file = dir.join(name);
        std::fs::write(&file, data).map_err(|e| e.to_string())?;
        Ok(file)
    }
}

/// The session's artifacts, oldest first.
pub fn all(entries: &[crate::session::Entry]) -> Vec<Artifact> {
    entries
        .iter()
        .filter_map(|entry| match entry {
            crate::session::Entry::Artifact(artifact) => Some(artifact.clone()),
            _ => None,
        })
        .collect()
}

/// The versions of `artifact` in `all`, oldest first: itself alone when it has no history.
pub fn versions(all: &[Artifact], artifact: &Artifact) -> Vec<Artifact> {
    let mut found: Vec<Artifact> = all.iter().filter(|a| a.same(artifact)).cloned().collect();
    if found.is_empty() {
        found.push(artifact.clone());
    }
    found
}

/// Which version `artifact` is, from 1, and how many there are.
pub fn version_of(all: &[Artifact], artifact: &Artifact) -> (usize, usize) {
    let found = versions(all, artifact);
    let at = found
        .iter()
        .position(|a| a.attachment.attachment_id == artifact.attachment.attachment_id)
        .unwrap_or(found.len() - 1);
    (at + 1, found.len())
}

/// The artifacts, each once at its newest version, in the order those were published.
pub fn latest(all: &[Artifact]) -> Vec<Artifact> {
    // Each at its newest version, where the thread shows it: in the order of those.
    let mut shown: Vec<Artifact> = Vec::new();
    for artifact in all {
        shown.retain(|known| !known.same(artifact));
        shown.push(artifact.clone());
    }
    shown
}

/// Where Download saves `name` in `folder`: its own name, numbered as a file manager numbers
/// copies ("shot 2.png") when that is taken.
pub fn download_path(folder: &Path, name: &str) -> PathBuf {
    let name = Path::new(name).file_name().map_or_else(
        || "artifact".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    let path = Path::new(&name);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = path.extension().map(|e| e.to_string_lossy().into_owned());
    let mut file = folder.join(&name);
    let mut copy = 2;
    while file.exists() {
        file = folder.join(match &ext {
            Some(ext) => format!("{stem} {copy}.{ext}"),
            None => format!("{stem} {copy}"),
        });
        copy += 1;
    }
    file
}

/// The bytes of an artifact, or why there are none.
pub type Data = Result<glib::Bytes, String>;

/// Who waits for an artifact's bytes.
type Waiter = Box<dyn FnOnce(&Data)>;

enum Slot {
    /// Being fetched; who waits for it.
    Loading(Vec<Waiter>),
    Done(Data),
}

/// The open session's artifacts' bytes, fetched once each. Cheap to clone.
#[derive(Clone)]
pub struct Store {
    fetch: Fetch,
    slots: Rc<RefCell<HashMap<AttachmentId, Slot>>>,
}

impl Store {
    pub fn new(fetch: Fetch) -> Self {
        Self {
            fetch,
            slots: Rc::default(),
        }
    }

    /// Forgets every artifact, for another session.
    pub fn clear(&self) {
        self.slots.borrow_mut().clear();
    }

    /// The bytes of `id`, once fetched.
    pub fn get(&self, id: &AttachmentId) -> Option<Data> {
        match self.slots.borrow().get(id) {
            Some(Slot::Done(data)) => Some(data.clone()),
            _ => None,
        }
    }

    /// Calls `then` with the bytes of `id`: now when they are in, else once fetched.
    pub fn load(&self, id: &AttachmentId, then: impl FnOnce(&Data) + 'static) {
        let mut slots = self.slots.borrow_mut();
        match slots.get_mut(id) {
            Some(Slot::Done(data)) => {
                let data = data.clone();
                drop(slots);
                then(&data);
            }
            Some(Slot::Loading(waiting)) => waiting.push(Box::new(then)),
            None => {
                slots.insert(id.clone(), Slot::Loading(vec![Box::new(then)]));
                drop(slots);
                let reply = (self.fetch)(id.clone());
                let store = self.clone();
                let id = id.clone();
                glib::spawn_future_local(async move {
                    let data = reply.await.map(glib::Bytes::from_owned);
                    let waiting = store
                        .slots
                        .borrow_mut()
                        .insert(id, Slot::Done(data.clone()));
                    if let Some(Slot::Loading(waiting)) = waiting {
                        for then in waiting {
                            then(&data);
                        }
                    }
                });
            }
        }
    }
}

/// What a card or the viewer needs of the session view.
#[derive(Clone)]
pub struct Hooks {
    pub store: Store,
    /// The pages of React and Markdown artifacts, as their machine renders them.
    pub previews: Store,
    /// Opens the viewer on the artifact.
    pub open: Rc<dyn Fn(AttachmentId)>,
    pub toast: Rc<dyn Fn(String)>,
}

/// Saves the artifact to Downloads, saying so.
fn download(artifact: &Artifact, hooks: &Hooks) {
    let Some(Ok(data)) = hooks.store.get(&artifact.attachment.attachment_id) else {
        return;
    };
    let folder = glib::user_special_dir(glib::UserDirectory::Downloads)
        .unwrap_or_else(|| glib::home_dir().join("Downloads"));
    let file = download_path(&folder, artifact.name());
    let saved = std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&file, &data));
    (hooks.toast)(match saved {
        Ok(()) => "Saved to Downloads".to_owned(),
        Err(error) => format!("Could not save {}: {error}", artifact.name()),
    });
}

/// Opens the public link in the browser, or without one a copy of the file in the browser: of
/// a React or Markdown artifact, its rendered page.
fn browse(widget: &gtk::Widget, artifact: &Artifact, hooks: &Hooks) {
    let window = widget.root().and_downcast::<gtk::Window>();
    if let Some(link) = artifact.link(Timestamp::now()) {
        gtk::UriLauncher::new(link).launch(window.as_ref(), gio::Cancellable::NONE, |_| {});
        return;
    }
    if artifact.rendered() {
        let (shown, opener) = (artifact.clone(), hooks.clone());
        hooks
            .previews
            .load(&artifact.attachment.attachment_id, move |page| {
                let file = page.clone().and_then(|page| shown.page_file(&page));
                launch(window.as_ref(), file, &shown, &opener);
            });
        return;
    }
    let Some(Ok(data)) = hooks.store.get(&artifact.attachment.attachment_id) else {
        return;
    };
    launch(window.as_ref(), artifact.file(&data), artifact, hooks);
}

/// Opens `file`, a copy of `artifact`, in the default browser: never the app its type opens
/// in, which for a `.tsx` or `.json` is an editor. Where no browser is known, as in a sandbox
/// that hides the apps, the portal picks the app.
fn launch(
    window: Option<&gtk::Window>,
    file: Result<PathBuf, String>,
    artifact: &Artifact,
    hooks: &Hooks,
) {
    let file = match file {
        Ok(file) => gio::File::for_path(file),
        Err(error) => {
            (hooks.toast)(format!("Could not open {}: {error}", artifact.name()));
            return;
        }
    };
    let Some(browser) = gio::AppInfo::default_for_uri_scheme("https") else {
        gtk::FileLauncher::new(Some(&file)).launch(window, gio::Cancellable::NONE, |_| {});
        return;
    };
    let context = window.map(|window| WidgetExt::display(window).app_launch_context());
    if let Err(error) = browser.launch(&[file], context.as_ref()) {
        (hooks.toast)(format!("Could not open {}: {error}", artifact.name()));
    }
}

/// Copies the public link.
fn copy_link(widget: &gtk::Widget, artifact: &Artifact) {
    if let Some(link) = artifact.link(Timestamp::now()) {
        widget.clipboard().set_text(link);
    }
}

/// Asks where to save the artifact, and saves it there.
fn save_as(widget: &gtk::Widget, artifact: &Artifact, hooks: &Hooks) {
    let Some(Ok(data)) = hooks.store.get(&artifact.attachment.attachment_id) else {
        return;
    };
    let window = widget.root().and_downcast::<gtk::Window>();
    let dialog = gtk::FileDialog::builder()
        .title("Save as…")
        .initial_name(artifact.name())
        .build();
    let name = artifact.name().to_owned();
    let toast = Rc::clone(&hooks.toast);
    dialog.save(window.as_ref(), gio::Cancellable::NONE, move |file| {
        let Some(path) = file.ok().and_then(|file| file.path()) else {
            return;
        };
        if let Err(error) = std::fs::write(&path, &data) {
            toast(format!("Could not save {name}: {error}"));
        }
    });
}

/// A menu of `artifact`'s versions in `all`, newest first, each an `action` with its
/// attachment's id.
fn versions_menu(all: &[Artifact], artifact: &Artifact, action: &str) -> gio::Menu {
    let menu = gio::Menu::new();
    let found = versions(all, artifact);
    let count = found.len();
    for (at, version) in found.iter().enumerate().rev() {
        let label = if at + 1 == count {
            format!("Version {} · latest · {}", at + 1, version.summary())
        } else {
            format!("Version {} · {}", at + 1, version.summary())
        };
        let item = gio::MenuItem::new(Some(&label), None);
        item.set_action_and_target_value(
            Some(action),
            Some(&version.attachment.attachment_id.as_str().to_variant()),
        );
        menu.append_item(&item);
    }
    menu
}

/// The artifact in the thread. The newest version of one shows in full: a picture at its own
/// size within the thread and 480 tall, a recording at 16:9, a text's first 14 lines, then one
/// quiet line of its title, type, size and link with its versions, Open and a menu. Other
/// artifacts have the line alone, led by their glyph. An earlier version is one quiet line. A
/// click on the preview or the line opens the viewer.
// screen: artifacts
pub fn card(artifact: &Artifact, all: &[Artifact], hooks: &Hooks) -> gtk::Box {
    let frame = vbox(4);
    frame.add_css_class("artifact");
    let (number, count) = version_of(all, artifact);
    if number < count {
        frame.add_css_class("artifact-earlier");
        let line = hbox(6);
        let icon = gtk::Image::from_icon_name(artifact.icon());
        icon.add_css_class("dim-label");
        line.append(&icon);
        line.append(
            &gtk::Label::builder()
                .use_markup(true)
                .label(format!(
                    "{}<span alpha=\"70%\"> · Version {number}, updated below</span>",
                    glib::markup_escape_text(&artifact.title)
                ))
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["caption", "dim-label"])
                .build(),
        );
        let button = gtk::Button::builder()
            .child(&line)
            .tooltip_text("Open this version in the viewer")
            .css_classes(["flat", "artifact-line"])
            .halign(gtk::Align::Start)
            .build();
        let (open, opened) = (
            Rc::clone(&hooks.open),
            artifact.attachment.attachment_id.clone(),
        );
        button.connect_clicked(move |_| open(opened.clone()));
        frame.append(&button);
        return frame;
    }
    fill_card(&frame, artifact, all, count, hooks);
    frame
}

/// Draws `artifact` into `frame`: its preview and its line. Picking another version in the
/// line draws that one instead.
fn fill_card(frame: &gtk::Box, artifact: &Artifact, all: &[Artifact], count: usize, hooks: &Hooks) {
    while let Some(child) = frame.first_child() {
        frame.remove(&child);
    }
    let id = artifact.attachment.attachment_id.clone();
    let opener = |widget: &gtk::Widget| {
        let click = gtk::GestureClick::new();
        let (open, opened) = (Rc::clone(&hooks.open), id.clone());
        click.connect_released(move |_, _, _, _| open(opened.clone()));
        widget.add_controller(click);
        widget.set_cursor_from_name(Some("pointer"));
    };
    let kind = artifact.kind();
    let previewed = matches!(kind, Kind::Image | Kind::Text | Kind::Video);
    if previewed {
        // A vertical box hands the picture its width to fit its height to.
        let media = vbox(0);
        media.add_css_class("artifact-media");
        media.append(&loading());
        opener(media.upcast_ref());
        frame.append(&media);
        let (shown, artifact) = (media.downgrade(), artifact.clone());
        hooks.store.load(&id, move |data| {
            if let Some(media) = shown.upgrade() {
                fill_media(&media, &artifact, data);
            }
        });
    }
    let now = Timestamp::now();
    let actions = gio::SimpleActionGroup::new();
    let download_action = gio::SimpleAction::new("download", None);
    let browse_action = gio::SimpleAction::new("browse", None);
    // Download and opening the file without a link wait for the bytes.
    let ready = hooks.store.get(&id).is_some_and(|data| data.is_ok());
    download_action.set_enabled(ready);
    let linked = artifact.link(now).is_some();
    browse_action.set_enabled(ready || linked);
    if !ready {
        let (download_action, browse_action) = (download_action.clone(), browse_action.clone());
        hooks.store.load(&id, move |data| {
            download_action.set_enabled(data.is_ok());
            browse_action.set_enabled(linked || data.is_ok());
        });
    }

    let caption = hbox(8);
    caption.add_css_class("artifact-caption");
    let body = hbox(4);
    body.set_hexpand(true);
    if !previewed {
        let icon = gtk::Image::from_icon_name(artifact.icon());
        icon.add_css_class("dim-label");
        icon.set_margin_end(2);
        body.append(&icon);
    }
    // The title gives way first; what it is and its link stay.
    let title = gtk::Label::builder()
        .label(&artifact.title)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .tooltip_text("Open in the viewer")
        .css_classes(if previewed {
            &["caption", "dim-label"][..]
        } else {
            &["caption"][..]
        })
        .build();
    opener(title.upcast_ref());
    body.append(&title);
    let details = gtk::Label::builder()
        .label(format!("· {}", artifact.details(now)))
        .xalign(0.0)
        .css_classes(["caption", "dim-label", "artifact-details"])
        .build();
    if !previewed {
        details.add_css_class("artifact-details-bare");
    }
    opener(details.upcast_ref());
    body.append(&details);
    if count > 1 {
        let (number, _) = version_of(all, artifact);
        let version = gio::SimpleAction::new("version", Some(glib::VariantTy::STRING));
        let (frame_ref, all_owned, hooks_owned) = (frame.downgrade(), all.to_vec(), hooks.clone());
        version.connect_activate(move |_, target| {
            let Some(id) = target.and_then(glib::Variant::str) else {
                return;
            };
            let picked = all_owned
                .iter()
                .find(|a| a.attachment.attachment_id.as_str() == id)
                .cloned();
            if let (Some(frame), Some(picked)) = (frame_ref.upgrade(), picked) {
                let frame = frame.clone();
                let (all, hooks) = (all_owned.clone(), hooks_owned.clone());
                // Not while the menu that asked is still open.
                glib::idle_add_local_once(move || {
                    fill_card(&frame, &picked, &all, count, &hooks);
                });
            }
        });
        actions.add_action(&version);
        body.append(
            &gtk::MenuButton::builder()
                .label(format!("· Version {number} of {count}"))
                .menu_model(&versions_menu(all, artifact, "artifact.version"))
                .tooltip_text("Versions")
                .css_classes(["flat", "caption", "dim-label", "artifact-versions"])
                .valign(gtk::Align::Center)
                .build(),
        );
    }
    caption.append(&body);
    let open_button = gtk::Button::builder()
        .label("Open")
        .tooltip_text("Open in the viewer")
        .valign(gtk::Align::Center)
        .css_classes(["flat", "dim-label", "artifact-open"])
        .build();
    let (open, opened) = (Rc::clone(&hooks.open), id.clone());
    open_button.connect_clicked(move |_| open(opened.clone()));
    caption.append(&open_button);

    let menu = gio::Menu::new();
    menu.append(Some("Open in browser"), Some("artifact.browse"));
    menu.append(Some("Download"), Some("artifact.download"));
    let (shown, saver) = (artifact.clone(), hooks.clone());
    download_action.connect_activate(move |_, _| download(&shown, &saver));
    actions.add_action(&download_action);
    if linked {
        menu.append(Some("Copy link"), Some("artifact.copy-link"));
        let copy = gio::SimpleAction::new("copy-link", None);
        let (shown, card, toast) = (artifact.clone(), frame.downgrade(), Rc::clone(&hooks.toast));
        copy.connect_activate(move |_, _| {
            if let Some(card) = card.upgrade() {
                copy_link(card.upcast_ref(), &shown);
                toast("Link copied".to_owned());
            }
        });
        actions.add_action(&copy);
    }
    let (shown, card, browser) = (artifact.clone(), frame.downgrade(), hooks.clone());
    browse_action.connect_activate(move |_, _| {
        if let Some(card) = card.upgrade() {
            browse(card.upcast_ref(), &shown, &browser);
        }
    });
    actions.add_action(&browse_action);
    frame.insert_action_group("artifact", Some(&actions));
    caption.append(
        &gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .menu_model(&menu)
            .valign(gtk::Align::Center)
            .tooltip_text(format!("More for {}", artifact.title))
            .css_classes(["flat", "dim-label", "artifact-action"])
            .build(),
    );
    frame.append(&caption);
}

fn loading() -> gtk::Widget {
    let spinner = gtk::Spinner::builder()
        .spinning(true)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .hexpand(true)
        .height_request(72)
        .build();
    spinner.upcast()
}

/// The preview of the artifact once its bytes are in: its picture, its recording, or a
/// text's first 14 lines.
fn fill_media(media: &gtk::Box, artifact: &Artifact, data: &Data) {
    while let Some(child) = media.first_child() {
        media.remove(&child);
    }
    let widget: gtk::Widget = match (artifact.kind(), data) {
        (Kind::Image, Ok(bytes)) => match gdk::Texture::from_bytes(bytes) {
            Ok(texture) => {
                let density = crate::images::density(crate::images::png_dpi(bytes));
                crate::images::Inline::new(&texture, density).upcast()
            }
            Err(_) => unavailable("This picture cannot be shown."),
        },
        (Kind::Video, Ok(bytes)) => match artifact.file(bytes) {
            // Its first frame at its own size, as a picture is; the viewer plays it.
            Ok(file) => {
                let media = gtk::MediaFile::for_file(&gio::File::for_path(file));
                crate::images::Inline::new(&media, 1.0).upcast()
            }
            Err(why) => unavailable(&why),
        },
        (Kind::Text, Ok(bytes)) => {
            let head = String::from_utf8_lossy(&bytes[..bytes.len().min(8 * 1024)]);
            let lines: Vec<&str> = head.lines().take(14).collect();
            gtk::Label::builder()
                .label(lines.join("\n"))
                .xalign(0.0)
                .yalign(0.0)
                .hexpand(true)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["monospace", "caption", "artifact-text"])
                .build()
                .upcast()
        }
        (_, Err(why)) => unavailable(why),
        _ => return,
    };
    media.append(&widget);
}

fn unavailable(why: &str) -> gtk::Widget {
    gtk::Label::builder()
        .label(why)
        .wrap(true)
        .hexpand(true)
        .height_request(72)
        .css_classes(["dim-label", "caption"])
        .build()
        .upcast()
}

/// How far the viewer zooms: to fit, or by a scale of its own (1 is actual size).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zoom {
    Fit,
    Scale(f64),
}

/// The levels the zoom buttons step through.
const LEVELS: [f64; 16] = [
    0.1, 0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0,
];

impl Zoom {
    /// The scale it shows at, where fitting takes `fit`: never below fit, never above 4×.
    pub fn scale(self, fit: f64) -> f64 {
        match self {
            Self::Fit => fit,
            Self::Scale(scale) => scale.max(fit).min(LEVELS[LEVELS.len() - 1]),
        }
    }

    pub fn larger(scale: f64) -> Self {
        Self::Scale(
            LEVELS
                .into_iter()
                .find(|level| *level > scale + 0.005)
                .unwrap_or(LEVELS[LEVELS.len() - 1]),
        )
    }

    pub fn smaller(scale: f64) -> Self {
        Self::Scale(
            LEVELS
                .into_iter()
                .rev()
                .find(|level| *level < scale - 0.005)
                .unwrap_or(LEVELS[0]),
        )
    }
}

struct ViewerState {
    /// The session's artifacts, every version of each.
    artifacts: Vec<Artifact>,
    current: AttachmentId,
    zoom: Zoom,
    /// The picture shown, for zooming.
    picture: Option<(crate::images::Thumb, i32, i32)>,
}

/// An artifact on its own, in a large dialog over the window. Cheap to clone.
// screen: artifacts
#[derive(Clone)]
pub struct Viewer {
    dialog: adw::Dialog,
    title: adw::WindowTitle,
    previous: gtk::Button,
    next: gtk::Button,
    zooms: gtk::Box,
    percent: gtk::Button,
    versions: gtk::MenuButton,
    copy: gtk::Button,
    browser: gtk::Button,
    save: gtk::Button,
    scroller: gtk::ScrolledWindow,
    hooks: Hooks,
    state: Rc<RefCell<ViewerState>>,
}

fn header_button(icon: &str, tooltip: &str) -> gtk::Button {
    gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(tooltip)
        .build()
}

impl Viewer {
    /// Shows `start` of `artifacts` over `over`.
    pub fn open(
        over: &impl IsA<gtk::Widget>,
        artifacts: Vec<Artifact>,
        start: AttachmentId,
        hooks: Hooks,
    ) -> Self {
        let previous = header_button("go-previous-symbolic", "Previous artifact (Ctrl+[)");
        let next = header_button("go-next-symbolic", "Next artifact (Ctrl+])");
        let fit = header_button("zoom-fit-best-symbolic", "Fit width (Ctrl+9)");
        let out = header_button("zoom-out-symbolic", "Zoom out (Ctrl+−)");
        let percent = gtk::Button::builder()
            .label("100%")
            .tooltip_text("Actual size (Ctrl+0)")
            .css_classes(["numeric"])
            .width_request(56)
            .build();
        let zoom_in = header_button("zoom-in-symbolic", "Zoom in (Ctrl++)");
        let zooms = hbox(0);
        zooms.add_css_class("linked");
        for button in [&fit, &out, &percent, &zoom_in] {
            zooms.append(button);
        }
        let browser = header_button("web-browser-symbolic", "Open in browser");
        let copy = header_button("edit-copy-symbolic", "Copy link");
        let save = header_button("document-save-as-symbolic", "Save as (Shift+Ctrl+S)");
        let title = adw::WindowTitle::new("Artifact", "");
        let header = adw::HeaderBar::builder().title_widget(&title).build();
        let versions = gtk::MenuButton::builder()
            .tooltip_text("Versions")
            .css_classes(["flat"])
            .build();
        header.pack_start(&previous);
        header.pack_start(&next);
        header.pack_start(&versions);
        header.pack_end(&save);
        header.pack_end(&copy);
        header.pack_end(&browser);
        header.pack_end(&zooms);
        let scroller = gtk::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .build();
        let view = adw::ToolbarView::new();
        view.add_css_class("viewer-page");
        view.add_top_bar(&header);
        view.set_content(Some(&scroller));
        let dialog = adw::Dialog::builder()
            .child(&view)
            .title("Artifact")
            .build();
        if let Some(root) = over.as_ref().root() {
            dialog.set_content_width((f64::from(root.width()) * 0.9) as i32);
            dialog.set_content_height((f64::from(root.height()) * 0.9) as i32);
        }
        let this = Self {
            dialog,
            title,
            previous,
            next,
            zooms,
            percent,
            versions,
            copy,
            browser,
            save,
            scroller,
            hooks,
            state: Rc::new(RefCell::new(ViewerState {
                artifacts,
                current: start,
                zoom: Zoom::Fit,
                picture: None,
            })),
        };
        let viewer = this.clone();
        this.previous.connect_clicked(move |_| viewer.step(-1));
        let viewer = this.clone();
        this.next.connect_clicked(move |_| viewer.step(1));
        let viewer = this.clone();
        fit.connect_clicked(move |_| viewer.zoom(Zoom::Fit));
        let viewer = this.clone();
        out.connect_clicked(move |_| viewer.zoom(Zoom::smaller(viewer.scale())));
        let viewer = this.clone();
        this.percent
            .connect_clicked(move |_| viewer.zoom(Zoom::Scale(1.0)));
        let viewer = this.clone();
        zoom_in.connect_clicked(move |_| viewer.zoom(Zoom::larger(viewer.scale())));
        let viewer = this.clone();
        this.browser.connect_clicked(move |button| {
            if let Some(artifact) = viewer.artifact() {
                browse(button.upcast_ref(), &artifact, &viewer.hooks);
            }
        });
        let viewer = this.clone();
        this.copy.connect_clicked(move |button| {
            if let Some(artifact) = viewer.artifact() {
                copy_link(button.upcast_ref(), &artifact);
            }
        });
        let viewer = this.clone();
        this.save.connect_clicked(move |button| {
            if let Some(artifact) = viewer.artifact() {
                save_as(button.upcast_ref(), &artifact, &viewer.hooks);
            }
        });
        let shortcuts = gtk::ShortcutController::new();
        shortcuts.set_scope(gtk::ShortcutScope::Managed);
        let bind = |keys: &str, run: Rc<dyn Fn(&Viewer)>| {
            let viewer = this.clone();
            shortcuts.add_shortcut(gtk::Shortcut::new(
                gtk::ShortcutTrigger::parse_string(keys),
                Some(gtk::CallbackAction::new(move |_, _| {
                    run(&viewer);
                    glib::Propagation::Stop
                })),
            ));
        };
        bind("<Control>bracketleft", Rc::new(|v| v.step(-1)));
        bind("<Control>bracketright", Rc::new(|v| v.step(1)));
        bind("<Control>9", Rc::new(|v| v.zoom(Zoom::Fit)));
        bind("<Control>0", Rc::new(|v| v.zoom(Zoom::Scale(1.0))));
        bind(
            "<Control>minus",
            Rc::new(|v| v.zoom(Zoom::smaller(v.scale()))),
        );
        bind(
            "<Control>plus|<Control>equal",
            Rc::new(|v| v.zoom(Zoom::larger(v.scale()))),
        );
        bind(
            "<Shift><Control>s",
            Rc::new(|v| {
                if let Some(artifact) = v.artifact() {
                    save_as(v.save.upcast_ref(), &artifact, &v.hooks);
                }
            }),
        );
        this.dialog.add_controller(shortcuts);
        let actions = gio::SimpleActionGroup::new();
        let version = gio::SimpleAction::new("version", Some(glib::VariantTy::STRING));
        let viewer = this.clone();
        version.connect_activate(move |_, target| {
            if let Some(id) = target.and_then(glib::Variant::str) {
                viewer.show_version(AttachmentId::new(id));
            }
        });
        actions.add_action(&version);
        this.dialog.insert_action_group("viewer", Some(&actions));
        this.add_gestures();
        // Refit as the dialog resizes.
        let viewer = this.clone();
        this.scroller
            .hadjustment()
            .connect_page_size_notify(move |_| {
                // Not while it is laid out: a resize asked for then is lost.
                let viewer = viewer.clone();
                glib::idle_add_local_once(move || viewer.apply_zoom());
            });
        this.show();
        this.dialog.present(Some(over.as_ref()));
        this
    }

    pub fn dialog(&self) -> &adw::Dialog {
        &self.dialog
    }

    /// A picture zooms with a pinch or Ctrl and the wheel, and pans by dragging.
    fn add_gestures(&self) {
        let pinch = gtk::GestureZoom::new();
        let start = Rc::new(std::cell::Cell::new(1.0));
        let (viewer, started) = (self.clone(), Rc::clone(&start));
        pinch.connect_begin(move |_, _| started.set(viewer.scale()));
        let viewer = self.clone();
        pinch.connect_scale_changed(move |_, factor| {
            viewer.zoom(Zoom::Scale(start.get() * factor));
        });
        self.scroller.add_controller(pinch);

        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let viewer = self.clone();
        wheel.connect_scroll(move |wheel, _, dy| {
            let ctrl = wheel
                .current_event_state()
                .contains(gdk::ModifierType::CONTROL_MASK);
            if !ctrl || viewer.state.borrow().picture.is_none() {
                return glib::Propagation::Proceed;
            }
            viewer.zoom(Zoom::Scale(viewer.scale() * (-dy * 0.1).exp()));
            glib::Propagation::Stop
        });
        self.scroller.add_controller(wheel);

        // A double click goes between fitting and actual size.
        let double = gtk::GestureClick::new();
        let viewer = self.clone();
        double.connect_pressed(move |_, presses, _, _| {
            if presses == 2 {
                let fitting = viewer.state.borrow().zoom == Zoom::Fit;
                viewer.zoom(if fitting { Zoom::Scale(1.0) } else { Zoom::Fit });
            }
        });
        self.scroller.add_controller(double);

        let drag = gtk::GestureDrag::new();
        let from = Rc::new(std::cell::Cell::new((0.0, 0.0)));
        let (viewer, origin) = (self.clone(), Rc::clone(&from));
        drag.connect_drag_begin(move |_, _, _| {
            let scroller = &viewer.scroller;
            origin.set((
                scroller.hadjustment().value(),
                scroller.vadjustment().value(),
            ));
        });
        let viewer = self.clone();
        drag.connect_drag_update(move |_, dx, dy| {
            if viewer.state.borrow().picture.is_none() {
                return;
            }
            let (x, y) = from.get();
            viewer.scroller.hadjustment().set_value(x - dx);
            viewer.scroller.vadjustment().set_value(y - dy);
        });
        self.scroller.add_controller(drag);
    }

    /// Shows the version `id` of the artifact shown.
    pub fn show_version(&self, id: AttachmentId) {
        {
            let mut state = self.state.borrow_mut();
            state.current = id;
            state.zoom = Zoom::Fit;
        }
        self.show();
    }

    /// The artifacts the viewer steps through: each once, at its newest version.
    fn list(&self) -> Vec<Artifact> {
        latest(&self.state.borrow().artifacts)
    }

    /// The session's artifacts changed: keeps showing the one shown.
    pub fn set_artifacts(&self, artifacts: Vec<Artifact>) {
        let changed = self.state.borrow().artifacts != artifacts;
        if changed {
            self.state.borrow_mut().artifacts = artifacts;
            self.redraw_chrome();
        }
    }

    fn artifact(&self) -> Option<Artifact> {
        let state = self.state.borrow();
        state
            .artifacts
            .iter()
            .find(|artifact| artifact.attachment.attachment_id == state.current)
            .cloned()
    }

    fn index(&self) -> Option<usize> {
        let artifact = self.artifact()?;
        self.list().iter().position(|a| a.same(&artifact))
    }

    pub fn step(&self, by: isize) {
        let Some(at) = self.index().and_then(|at| at.checked_add_signed(by)) else {
            return;
        };
        let Some(next) = self.list().get(at).cloned() else {
            return;
        };
        {
            let mut state = self.state.borrow_mut();
            state.current = next.attachment.attachment_id;
            state.zoom = Zoom::Fit;
        }
        self.show();
    }

    /// The scale the picture shows at now.
    fn scale(&self) -> f64 {
        let state = self.state.borrow();
        match &state.picture {
            Some((_, width, height)) => state.zoom.scale(self.fit(*width, *height)),
            None => 1.0,
        }
    }

    /// The scale that shows a `width` × `height` picture whole: never above actual size.
    fn fit(&self, width: i32, height: i32) -> f64 {
        let (room_w, room_h) = (
            self.scroller.hadjustment().page_size(),
            self.scroller.vadjustment().page_size(),
        );
        if room_w <= 0.0 || room_h <= 0.0 || width <= 0 || height <= 0 {
            return 1.0;
        }
        (room_w / f64::from(width))
            .min(room_h / f64::from(height))
            .min(1.0)
    }

    pub fn zoom(&self, zoom: Zoom) {
        if self.state.borrow().picture.is_none() {
            return;
        }
        self.state.borrow_mut().zoom = zoom;
        self.apply_zoom();
    }

    fn apply_zoom(&self) {
        let Some((picture, width, height)) = self.state.borrow().picture.clone() else {
            return;
        };
        let scale = self.scale();
        picture.set_size(
            ((f64::from(width) * scale).round() as i32).max(1),
            ((f64::from(height) * scale).round() as i32).max(1),
        );
        self.percent
            .set_label(&format!("{}%", (scale * 100.0).round()));
    }

    /// The title and subtitle shown.
    #[cfg(test)]
    pub fn title(&self) -> (String, String) {
        (self.title.title().into(), self.title.subtitle().into())
    }

    /// Whether the previous and next buttons can step, and the zoom buttons show.
    #[cfg(test)]
    pub fn buttons(&self) -> (bool, bool, bool) {
        (
            self.previous.is_sensitive(),
            self.next.is_sensitive(),
            self.zooms.is_visible(),
        )
    }

    /// The versions button's label, while it shows.
    #[cfg(test)]
    pub fn versions_label(&self) -> Option<String> {
        self.versions
            .is_visible()
            .then(|| self.versions.label().unwrap_or_default().to_string())
    }

    /// The zoom shown, as its button says it.
    #[cfg(test)]
    pub fn percent(&self) -> String {
        self.percent.label().unwrap_or_default().to_string()
    }

    /// The keys of the dialog's shortcuts, as GTK writes them.
    #[cfg(test)]
    pub fn shortcut_keys(&self) -> Vec<String> {
        self.dialog
            .observe_controllers()
            .iter::<glib::Object>()
            .filter_map(|c| c.ok()?.downcast::<gtk::ShortcutController>().ok())
            .flat_map(|c| c.iter::<glib::Object>().collect::<Vec<_>>())
            .filter_map(|s| s.ok()?.downcast::<gtk::Shortcut>().ok())
            .filter_map(|s| Some(s.trigger()?.to_str().to_string()))
            .collect()
    }

    /// The title and buttons, for the artifact shown.
    fn redraw_chrome(&self) {
        let artifact = self.artifact();
        let count = self.list().len();
        let at = self.index();
        let all = self.state.borrow().artifacts.clone();
        let versions = artifact.as_ref().map(|artifact| version_of(&all, artifact));
        self.versions
            .set_visible(versions.is_some_and(|(_, count)| count > 1));
        if let (Some(artifact), Some((number, count))) = (&artifact, versions) {
            self.versions
                .set_label(&format!("Version {number} of {count}"));
            self.versions
                .set_menu_model(Some(&versions_menu(&all, artifact, "viewer.version")));
        }
        self.title.set_title(
            artifact
                .as_ref()
                .map_or("Artifact", |artifact| artifact.title.as_str()),
        );
        // "PNG · 35 KB · Version 2 of 3".
        let subtitle = match (&artifact, versions) {
            (Some(artifact), Some((number, count))) if count > 1 => {
                format!("{} · Version {number} of {count}", artifact.summary())
            }
            (Some(artifact), _) => artifact.summary(),
            _ => String::new(),
        };
        self.title.set_subtitle(&subtitle);
        self.previous.set_visible(count > 1);
        self.next.set_visible(count > 1);
        self.previous.set_sensitive(at.is_some_and(|at| at > 0));
        self.next.set_sensitive(at.is_some_and(|at| at + 1 < count));
        let link = artifact
            .as_ref()
            .and_then(|artifact| artifact.link(Timestamp::now()));
        self.copy.set_sensitive(link.is_some());
        self.copy.set_tooltip_text(Some(match (&artifact, link) {
            (_, Some(_)) => "Copy link",
            (Some(artifact), None) if artifact.url.is_some() => "The link expired",
            _ => "Private: no public link",
        }));
        self.browser.set_tooltip_text(Some(
            link.unwrap_or("Open a copy of the file; this project's artifacts get no public link"),
        ));
        self.zooms
            .set_visible(artifact.as_ref().is_some_and(|a| a.kind() == Kind::Image));
    }

    /// Shows the current artifact, once its bytes are in.
    fn show(&self) {
        self.state.borrow_mut().picture = None;
        self.save.set_sensitive(false);
        self.redraw_chrome();
        let Some(artifact) = self.artifact() else {
            self.scroller.set_child(Some(&status(
                "x-office-document-symbolic",
                "This artifact is gone",
                "",
            )));
            return;
        };
        self.scroller.set_child(Some(&loading()));
        let viewer = self.clone();
        let id = artifact.attachment.attachment_id.clone();
        let shown = id.clone();
        self.hooks.store.load(&id, move |data| {
            if viewer.state.borrow().current == shown {
                viewer.fill(&artifact, data);
            }
        });
    }

    fn fill(&self, artifact: &Artifact, data: &Data) {
        let bytes = match data {
            Ok(bytes) => bytes,
            Err(why) => {
                self.scroller.set_child(Some(&status(
                    "dialog-warning-symbolic",
                    "This artifact cannot be shown",
                    why,
                )));
                return;
            }
        };
        self.save.set_sensitive(true);
        let content: gtk::Widget = match artifact.kind() {
            Kind::Image => match gdk::Texture::from_bytes(bytes) {
                Ok(texture) => {
                    let picture = crate::images::Thumb::sized(&texture, 1, 1);
                    picture.set_halign(gtk::Align::Center);
                    picture.set_valign(gtk::Align::Center);
                    self.state.borrow_mut().picture =
                        Some((picture.clone(), texture.width(), texture.height()));
                    self.apply_zoom();
                    picture.upcast()
                }
                Err(_) => status(
                    "image-missing-symbolic",
                    "This picture cannot be shown",
                    &artifact.summary(),
                )
                .upcast(),
            },
            // A rendered page opens in the browser; the viewer shows its source.
            kind if kind == Kind::Text || artifact.rendered() => {
                let text = String::from_utf8_lossy(&bytes[..bytes.len().min(512 * 1024)]);
                gtk::Label::builder()
                    .label(text.as_ref())
                    .xalign(0.0)
                    .yalign(0.0)
                    .selectable(true)
                    .css_classes(["monospace", "artifact-source"])
                    .build()
                    .upcast()
            }
            Kind::Video => match artifact.file(bytes) {
                Ok(file) => gtk::Video::builder()
                    .file(&gio::File::for_path(file))
                    .hexpand(true)
                    .vexpand(true)
                    .build()
                    .upcast(),
                Err(why) => status(
                    "dialog-warning-symbolic",
                    "This recording cannot be played",
                    &why,
                )
                .upcast(),
            },
            kind => {
                let page = status(artifact.icon(), artifact.name(), &artifact.summary());
                let buttons = hbox(12);
                buttons.set_halign(gtk::Align::Center);
                if matches!(kind, Kind::Page | Kind::Pdf) {
                    let open = gtk::Button::builder()
                        .label("Open in browser")
                        .css_classes(["pill", "suggested-action"])
                        .build();
                    let (shown, hooks) = (artifact.clone(), self.hooks.clone());
                    open.connect_clicked(move |button| browse(button.upcast_ref(), &shown, &hooks));
                    buttons.append(&open);
                }
                let save = gtk::Button::builder()
                    .label("Save as…")
                    .css_classes(if kind == Kind::File {
                        &["pill", "suggested-action"][..]
                    } else {
                        &["pill"][..]
                    })
                    .build();
                let (shown, hooks) = (artifact.clone(), self.hooks.clone());
                save.connect_clicked(move |button| save_as(button.upcast_ref(), &shown, &hooks));
                buttons.append(&save);
                page.set_child(Some(&buttons));
                page.upcast()
            }
        };
        self.scroller.set_child(Some(&content));
    }
}

fn status(icon: &str, title: &str, description: &str) -> adw::StatusPage {
    adw::StatusPage::builder()
        .icon_name(icon)
        .title(title)
        .description(glib::markup_escape_text(description))
        .vexpand(true)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn artifact(name: &str, url: Option<&str>, expires_at: Option<i64>) -> Artifact {
        Artifact {
            title: "Shot".to_owned(),
            attachment: Attachment {
                attachment_id: AttachmentId::new("a1"),
                media_type: "application/octet-stream".to_owned(),
                size: 24 * 1024,
                name: Some(name.to_owned()),
            },
            url: url.map(str::to_owned),
            expires_at: expires_at.and_then(|s| Timestamp::from_second(s).ok()),
            version: None,
        }
    }

    fn version(id: &str, of: &str) -> Artifact {
        let mut found = artifact("shots.png", None, None);
        found.attachment.attachment_id = AttachmentId::new(id);
        found.version = Some(ArtifactVersion {
            artifact_id: herder_protocol::ArtifactId::new(of),
            version_id: herder_protocol::ArtifactVersionId::new(id),
            base_version_id: None,
        });
        found
    }

    #[test]
    fn versions_of_one_artifact_show_once_at_the_newest() {
        let (v1, v2, v3) = (
            version("v1", "art"),
            version("v2", "art"),
            version("v3", "art"),
        );
        let mut other = artifact("log.txt", None, None);
        other.attachment.attachment_id = AttachmentId::new("other");
        let all = vec![v1.clone(), other.clone(), v2.clone(), v3.clone()];
        assert_eq!(version_of(&all, &v1), (1, 3));
        assert_eq!(version_of(&all, &v3), (3, 3));
        assert_eq!(version_of(&all, &other), (1, 1));
        assert_eq!(versions(&all, &v2), vec![v1, v2, v3.clone()]);
        assert_eq!(latest(&all), vec![other, v3]);
        let now = Timestamp::from_second(1_000).unwrap();
        assert_eq!(
            artifact("a.png", None, None).details(now),
            "PNG · 24 KB · No public link"
        );
        assert_eq!(
            artifact("a.pdf", Some("https://x/a"), Some(500)).details(now),
            "PDF · 24 KB · Link expired"
        );
    }

    #[test]
    fn a_dense_png_shows_at_its_points() {
        use crate::images::{density, png_dpi};
        let chunk = |kind: &[u8], data: &[u8]| {
            let mut out = (data.len() as u32).to_be_bytes().to_vec();
            out.extend_from_slice(kind);
            out.extend_from_slice(data);
            out.extend_from_slice(&[0; 4]);
            out
        };
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend(chunk(b"IHDR", &[0; 13]));
        let mut phys = 5669u32.to_be_bytes().to_vec();
        phys.extend_from_slice(&5669u32.to_be_bytes());
        phys.push(1);
        png.extend(chunk(b"pHYs", &phys));
        png.extend(chunk(b"IDAT", &[0; 4]));
        assert_eq!(png_dpi(&png), Some(144));
        assert_eq!(density(png_dpi(&png)), 2.0);
        assert_eq!(png_dpi(&png[..33]), None);
        assert_eq!(density(Some(72)), 1.0);
        assert_eq!(density(None), 1.0);
    }

    #[test]
    fn an_inline_picture_keeps_its_size_within_the_room_and_480_tall() {
        use crate::images::inline_size;
        // A wide picture takes the room's width at its own aspect.
        assert_eq!(inline_size(2252, 896, 700), (700, 279));
        // A small one keeps its size.
        assert_eq!(inline_size(240, 150, 700), (240, 150));
        // A phone screenshot, about 2.17:1, shows whole within 480.
        assert_eq!(inline_size(1170, 2532, 700), (222, 480));
        // Taller than 2.5:1: at least 192 wide, cut at 480 from its top.
        assert_eq!(inline_size(720, 2080, 700), (192, 480));
        assert_eq!(inline_size(100, 1000, 700), (100, 480));
    }

    #[test]
    fn an_artifact_shows_by_its_extension_and_says_how_it_is_reached() {
        let now = Timestamp::from_second(1_000).unwrap();
        let page = artifact("report.HTML", Some("https://x/a"), Some(2_000));
        assert_eq!(page.kind(), Kind::Page);
        assert!(!page.rendered());
        for name in ["Card.tsx", "chart.JSX", "notes.md", "plan.markdown"] {
            let rendered = artifact(name, None, None);
            assert_eq!(
                (rendered.kind(), rendered.rendered()),
                (Kind::Page, true),
                "{name}"
            );
        }
        assert_eq!(artifact("app.ts", None, None).kind(), Kind::Text);
        assert_eq!(page.link(now), Some("https://x/a"));
        assert_eq!(page.summary(), "HTML · 24 KB");
        assert_eq!(artifact("a.png", None, None).kind(), Kind::Image);
        assert_eq!(artifact("a.log", None, None).kind(), Kind::Text);
        assert_eq!(artifact("a.zip", None, None).kind(), Kind::File);
        assert_eq!(artifact("a.zip", None, None).link(now), None);
        let expired = artifact("a.pdf", Some("https://x/a"), Some(500));
        assert_eq!(expired.link(now), None);
    }

    #[test]
    fn zoom_steps_through_levels_within_fit_and_four_times() {
        assert_eq!(Zoom::Fit.scale(0.4), 0.4);
        assert_eq!(Zoom::larger(1.0), Zoom::Scale(1.1));
        assert_eq!(Zoom::smaller(1.0), Zoom::Scale(0.9));
        assert_eq!(Zoom::Scale(0.1).scale(0.4), 0.4);
        assert_eq!(Zoom::Scale(9.0).scale(0.4), 4.0);
        assert_eq!(Zoom::larger(4.0), Zoom::Scale(4.0));
    }

    #[test]
    fn a_download_is_numbered_when_its_name_is_taken() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            download_path(dir.path(), "shot.png"),
            dir.path().join("shot.png")
        );
        std::fs::write(dir.path().join("shot.png"), b"x").unwrap();
        std::fs::write(dir.path().join("shot 2.png"), b"x").unwrap();
        assert_eq!(
            download_path(dir.path(), "shot.png"),
            dir.path().join("shot 3.png")
        );
        // A name never leaves the folder.
        assert_eq!(
            download_path(dir.path(), "../../etc/x"),
            dir.path().join("x")
        );
    }
}
