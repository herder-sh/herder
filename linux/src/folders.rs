//! A machine's folders, browsed through its daemon, as the Mac's `FolderBrowser`: git
//! repositories come first and are marked; picking one sets the path, picking a folder opens
//! it. Typing a path browses too.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;
use herder_protocol::{CommandBody, CommandResult, DirectoryEntry, HostId};

use crate::session_view::Sender;
use crate::transcript::{hbox, vbox};

/// A typed path as the folder to list and the start of a name in it.
pub fn split(typed: &str) -> (String, String) {
    if typed == "~" {
        return ("~".to_owned(), String::new());
    }
    if let Some(folder) = typed.strip_suffix('/') {
        let folder = if folder.is_empty() { "/" } else { folder };
        return (folder.to_owned(), String::new());
    }
    match typed.rfind('/') {
        None => (typed.to_owned(), String::new()),
        Some(0) => ("/".to_owned(), typed[1..].to_owned()),
        Some(at) => (typed[..at].to_owned(), typed[at + 1..].to_owned()),
    }
}

/// The folder above `path`.
pub fn parent(path: &str) -> String {
    let trimmed = if path.len() > 1 {
        path.strip_suffix('/').unwrap_or(path)
    } else {
        path
    };
    match trimmed.rfind('/') {
        None | Some(0) => "/".to_owned(),
        Some(at) => trimmed[..at].to_owned(),
    }
}

fn join(base: &str, name: &str) -> String {
    if base.ends_with('/') {
        format!("{base}{name}")
    } else {
        format!("{base}/{name}")
    }
}

/// The folders of a listing, repositories first, each by name.
pub fn folders(entries: &[DirectoryEntry]) -> Vec<DirectoryEntry> {
    let mut folders: Vec<DirectoryEntry> = entries.iter().filter(|e| e.is_dir).cloned().collect();
    folders.sort_by_key(|e| (!e.is_repo, e.name.to_lowercase()));
    folders
}

#[derive(Default)]
struct State {
    path: String,
    entries: Vec<DirectoryEntry>,
    /// The start of a folder name being typed, which the shown folders match.
    filter: String,
    error: Option<String>,
}

/// The browser, picking into `picked`, the path's entry. Cheap to clone.
// screen: folder-browser
#[derive(Clone)]
pub struct FolderBrowser {
    frame: gtk::Box,
    up: gtk::Button,
    path: gtk::Label,
    spinner: gtk::Spinner,
    list: gtk::ListBox,
    scroller: gtk::ScrolledWindow,
    error: gtk::Label,
    picked: gtk::Entry,
    host_id: HostId,
    sender: Sender,
    state: Rc<RefCell<State>>,
    /// Counts typed paths, so only the last one's listing shows.
    typed: Rc<Cell<u64>>,
}

impl FolderBrowser {
    /// Browses `host_id`'s folders from the path in `picked`, or the home folder.
    pub fn new(sender: Sender, host_id: HostId, picked: &gtk::Entry) -> Self {
        let up = gtk::Button::builder()
            .icon_name("go-up-symbolic")
            .tooltip_text("Parent folder")
            .css_classes(["flat"])
            .build();
        let path = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::Start)
            .css_classes(["mono", "dim-label", "caption"])
            .build();
        let spinner = gtk::Spinner::new();
        let bar = hbox(8);
        bar.add_css_class("folder-bar");
        bar.append(&up);
        bar.append(&path);
        bar.append(&spinner);
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["folder-list"])
            .build();
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&list)
            .build();
        let error = gtk::Label::builder()
            .wrap(true)
            .xalign(0.0)
            .yalign(0.0)
            .vexpand(true)
            .css_classes(["error", "caption"])
            .visible(false)
            .build();
        let frame = vbox(0);
        frame.add_css_class("folder-browser");
        frame.set_overflow(gtk::Overflow::Hidden);
        frame.append(&bar);
        frame.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        frame.append(&scroller);
        frame.append(&error);
        let this = Self {
            frame,
            up,
            path,
            spinner,
            list,
            scroller,
            error,
            picked: picked.clone(),
            host_id,
            sender,
            state: Rc::default(),
            typed: Rc::default(),
        };
        let browser = this.clone();
        this.up.connect_clicked(move |_| {
            let up = parent(&browser.state.borrow().path);
            browser.open(up);
        });
        let browser = this.clone();
        this.list.connect_row_activated(move |_, row| {
            let at = usize::try_from(row.index()).unwrap_or_default();
            let entry = browser.shown().get(at).cloned();
            if let Some(entry) = entry {
                let full = join(&browser.state.borrow().path, &entry.name);
                if entry.is_repo {
                    browser.picked.set_text(&full);
                } else {
                    browser.open(full);
                }
            }
        });
        let browser = this.clone();
        picked.connect_changed(move |_| browser.typed());
        let start = picked.text().trim().to_owned();
        this.open(if start.is_empty() {
            "~".to_owned()
        } else {
            start
        });
        this
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.frame
    }

    /// The folders shown: those the typed start of a name matches.
    fn shown(&self) -> Vec<DirectoryEntry> {
        let state = self.state.borrow();
        folders(&state.entries)
            .into_iter()
            .filter(|e| state.filter.is_empty() || e.name.to_lowercase().starts_with(&state.filter))
            .collect()
    }

    /// Lists `path` and makes it the picked path.
    fn open(&self, path: String) {
        self.typed.set(self.typed.get() + 1);
        self.load(path, false);
    }

    /// Lists a folder and makes it the path; `quiet` keeps the last listing when a half-typed
    /// path does not exist, and leaves the picked path as typed.
    fn load(&self, path: String, quiet: bool) {
        self.spinner.set_spinning(true);
        let browser = self.clone();
        let generation = self.typed.get();
        glib::spawn_future_local(async move {
            let listed =
                (browser.sender)(browser.host_id.clone(), CommandBody::ListDirectory { path })
                    .await;
            browser.spinner.set_spinning(false);
            if quiet && browser.typed.get() != generation {
                return;
            }
            match listed {
                Ok(CommandResult::Directory { path, entries }) => {
                    {
                        let mut state = browser.state.borrow_mut();
                        state.path = path.clone();
                        state.entries = entries;
                        state.error = None;
                    }
                    if !quiet {
                        browser.picked.set_text(&path);
                    }
                }
                Ok(_) if !quiet => {
                    browser.state.borrow_mut().error =
                        Some("The machine did not list the folder.".to_owned());
                }
                Err(message) if !quiet => browser.state.borrow_mut().error = Some(message),
                _ => {}
            }
            browser.redraw();
        });
    }

    /// Typing browses: a path ending in "/" opens that folder; otherwise its folder is shown,
    /// filtered to names starting with what follows the last "/".
    fn typed(&self) {
        let typed = self.picked.text().trim().to_owned();
        let generation = self.typed.get() + 1;
        self.typed.set(generation);
        let path = self.state.borrow().path.clone();
        let picked_entry = self
            .state
            .borrow()
            .entries
            .iter()
            .any(|e| join(&path, &e.name) == typed);
        if !(typed.starts_with('/') || typed.starts_with('~')) || typed == path || picked_entry {
            self.state.borrow_mut().filter.clear();
            self.redraw();
            return;
        }
        let (folder, start) = split(&typed);
        self.state.borrow_mut().filter = start.to_lowercase();
        self.redraw();
        if folder == path {
            return;
        }
        let browser = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(300), move || {
            if browser.typed.get() == generation {
                browser.load(folder, true);
            }
        });
    }

    fn redraw(&self) {
        let (path, error) = {
            let state = self.state.borrow();
            (state.path.clone(), state.error.clone())
        };
        self.path.set_label(&path);
        self.up.set_sensitive(path != "/");
        self.error.set_label(error.as_deref().unwrap_or_default());
        self.error.set_visible(error.is_some());
        self.scroller.set_visible(error.is_none());
        let picked = self.picked.text().trim().to_owned();
        self.list.remove_all();
        for entry in self.shown() {
            let full = join(&path, &entry.name);
            let row = hbox(8);
            row.add_css_class("folder-row");
            let icon = gtk::Image::from_icon_name(if entry.is_repo {
                "package-x-generic-symbolic"
            } else {
                "folder-symbolic"
            });
            // A repository's icon in the text colour, a plain folder's dimmed.
            if !entry.is_repo {
                icon.add_css_class("dim-label");
            }
            row.append(&icon);
            row.append(&gtk::Label::new(Some(&entry.name)));
            if entry.is_repo {
                row.append(
                    &gtk::Label::builder()
                        .label("repository")
                        .css_classes(["dim-label", "caption"])
                        .build(),
                );
            }
            row.append(&gtk::Box::builder().hexpand(true).build());
            if picked == full {
                row.append(&gtk::Image::from_icon_name("object-select-symbolic"));
            }
            if entry.is_repo {
                let open = gtk::Button::builder()
                    .icon_name("go-next-symbolic")
                    .tooltip_text("Open the folder")
                    .css_classes(["flat", "dim-label"])
                    .build();
                let browser = self.clone();
                open.connect_clicked(move |_| browser.open(full.clone()));
                row.append(&open);
            }
            let item = gtk::ListBoxRow::builder().child(&row).build();
            if picked == join(&path, &entry.name) {
                item.add_css_class("picked");
            }
            self.list.append(&item);
        }
    }

    /// The names of the folders shown, repositories marked `name (repository)`.
    #[cfg(test)]
    pub fn names(&self) -> Vec<String> {
        self.shown()
            .into_iter()
            .map(|e| {
                if e.is_repo {
                    format!("{} (repository)", e.name)
                } else {
                    e.name
                }
            })
            .collect()
    }

    /// Activates the folder `name`, as a click does.
    #[cfg(test)]
    pub fn activate(&self, name: &str) {
        let at = self.shown().iter().position(|e| e.name == name);
        if let Some(row) = at
            .and_then(|at| i32::try_from(at).ok())
            .and_then(|at| self.list.row_at_index(at))
        {
            row.emit_activate();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_path_is_a_folder_and_the_start_of_a_name() {
        assert_eq!(split("~"), ("~".to_owned(), String::new()));
        assert_eq!(
            split("~/Projects/"),
            ("~/Projects".to_owned(), String::new())
        );
        assert_eq!(
            split("~/Projects/he"),
            ("~/Projects".to_owned(), "he".to_owned())
        );
        assert_eq!(split("/us"), ("/".to_owned(), "us".to_owned()));
        assert_eq!(split("/"), ("/".to_owned(), String::new()));
        assert_eq!(parent("/home/me/"), "/home");
        assert_eq!(parent("/home"), "/");
        assert_eq!(parent("/"), "/");
    }

    #[test]
    fn repositories_come_first_and_files_are_left_out() {
        let entry = |name: &str, is_dir, is_repo| DirectoryEntry {
            name: name.to_owned(),
            is_dir,
            is_repo,
        };
        let listed = [
            entry("notes.txt", false, false),
            entry("Archive", true, false),
            entry("zeta", true, true),
            entry("api", true, true),
        ];
        let names: Vec<String> = folders(&listed).into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["api", "zeta", "Archive"]);
    }
}
