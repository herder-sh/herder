//! A project's areas (`docs/specs/agent-todos.md`, Decided in P43.5, "Project areas"): a sheet
//! with the plain list of its areas, their counts, drag to reorder and Add area; and a page
//! per area with its name, the Default area switch, the Basecamp to-do lists and Jira
//! components or labels whose new items go into it, and Archive area. Every edit is one
//! `change_project_area` on the hub, owners only: a member sees the same pages without edits.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use herder_protocol::{
    AreaId, AreaLink, CommandBody, CommandResult, HostId, ProjectArea, ProjectAreaChange, ProjectId,
};

use crate::session_view::Sender;

/// The sentence over the list.
pub const ABOUT: &str =
    "Areas are the parts of a project, like Support or Bugs. Each gets its own lane on the board.";

/// A link's kind, as its row names it, and the value it holds.
pub fn link_words(link: &AreaLink) -> (&'static str, &str) {
    match link {
        AreaLink::BasecampList { list_id } => ("Basecamp to-do list", list_id),
        AreaLink::JiraComponent { name } => ("Jira component", name),
        AreaLink::JiraLabel { name } => ("Jira label", name),
    }
}

/// The kinds a new link can be, in the picker's order.
pub const LINK_KINDS: [&str; 3] = ["Basecamp to-do list", "Jira component", "Jira label"];

/// A link of kind `kind` (an index into [`LINK_KINDS`]) to `value`.
pub fn new_link(kind: u32, value: &str) -> AreaLink {
    let value = value.trim().to_owned();
    match kind {
        0 => AreaLink::BasecampList { list_id: value },
        1 => AreaLink::JiraComponent { name: value },
        _ => AreaLink::JiraLabel { name: value },
    }
}

/// The note under the Default switch.
pub fn default_note(areas: &[ProjectArea]) -> String {
    match areas.iter().find(|a| a.default && !a.archived) {
        Some(default) => format!(
            "New items that match no area go into the default area, {}.",
            default.name
        ),
        None => "New items that match no area go into the default area.".to_owned(),
    }
}

/// The `move` that puts the area shown at `from` where the one shown at `to` is, among the
/// areas not archived. The hub counts its position in the whole list, archived areas included,
/// once the area is taken out of it.
pub fn move_to(areas: &[ProjectArea], from: usize, to: usize) -> Option<(AreaId, u32)> {
    let shown: Vec<&ProjectArea> = areas.iter().filter(|a| !a.archived).collect();
    let (moved, target) = (shown.get(from)?, shown.get(to)?);
    if from == to {
        return None;
    }
    let rest: Vec<&ProjectArea> = areas
        .iter()
        .filter(|a| a.area_id != moved.area_id)
        .collect();
    let at = rest.iter().position(|a| a.area_id == target.area_id)?;
    // Moving down, it goes after the target; up, before it.
    let position = if from < to { at + 1 } else { at };
    Some((moved.area_id.clone(), u32::try_from(position).ok()?))
}

/// Told the areas as the hub answered a change.
pub type Changed = Rc<dyn Fn(&ProjectId, Vec<ProjectArea>)>;

struct State {
    hub: HostId,
    project: ProjectId,
    project_name: String,
    owner: bool,
    areas: Vec<ProjectArea>,
    counts: HashMap<AreaId, usize>,
    sender: Sender,
    changed: Changed,
    /// The area whose page shows, and the box it fills.
    page: Option<(AreaId, gtk::Box, adw::NavigationPage)>,
}

/// The Areas sheet of one project. Cheap to clone.
// screen: project-areas
#[derive(Clone)]
pub struct AreasSheet {
    dialog: adw::Dialog,
    nav: adw::NavigationView,
    list: gtk::Box,
    toasts: adw::ToastOverlay,
    state: Rc<RefCell<State>>,
}

impl AreasSheet {
    #[allow(clippy::too_many_arguments)] // Each is one thing the sheet shows or tells.
    pub fn new(
        hub: HostId,
        project: ProjectId,
        project_name: String,
        owner: bool,
        areas: Vec<ProjectArea>,
        counts: HashMap<AreaId, usize>,
        sender: Sender,
        changed: Changed,
    ) -> Self {
        let list = gtk::Box::new(gtk::Orientation::Vertical, 12);
        list.set_margin_top(6);
        list.set_margin_bottom(18);
        list.set_margin_start(18);
        list.set_margin_end(18);
        let done = gtk::Button::with_label("Done");
        done.add_css_class("suggested-action");
        done.set_valign(gtk::Align::Center);
        let header = adw::HeaderBar::builder()
            .show_end_title_buttons(false)
            .show_start_title_buttons(false)
            .build();
        header.pack_end(&done);
        let root = adw::ToolbarView::new();
        root.add_top_bar(&header);
        root.set_content(Some(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .child(&list)
                .build(),
        ));
        let nav = adw::NavigationView::new();
        nav.add(
            &adw::NavigationPage::builder()
                .title("Areas")
                .child(&root)
                .build(),
        );
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&nav));
        let dialog = adw::Dialog::builder()
            .title("Areas")
            .content_width(460)
            .content_height(560)
            .child(&toasts)
            .build();
        let closing = dialog.clone();
        done.connect_clicked(move |_| {
            closing.close();
        });
        let sheet = Self {
            dialog,
            nav,
            list,
            toasts,
            state: Rc::new(RefCell::new(State {
                hub,
                project,
                project_name,
                owner,
                areas,
                counts,
                sender,
                changed,
                page: None,
            })),
        };
        let forget = Rc::clone(&sheet.state);
        sheet
            .nav
            .connect_popped(move |_, _| forget.borrow_mut().page = None);
        sheet.draw_list();
        sheet
    }

    #[cfg(test)]
    pub fn dialog(&self) -> &adw::Dialog {
        &self.dialog
    }

    pub fn present(&self, parent: &impl IsA<gtk::Widget>) {
        self.dialog.present(Some(parent));
    }

    /// Sends `change`; the hub's answer redraws the sheet, a refusal shows as a toast.
    fn change(&self, change: ProjectAreaChange) {
        let (sender, hub, project) = {
            let state = self.state.borrow();
            (
                Rc::clone(&state.sender),
                state.hub.clone(),
                state.project.clone(),
            )
        };
        let reply = sender(
            hub,
            CommandBody::ChangeProjectArea {
                project_id: project,
                change,
            },
        );
        let sheet = self.clone();
        glib::spawn_future_local(async move {
            match reply.await {
                Ok(CommandResult::ProjectAreas { project_id, areas }) => {
                    sheet.state.borrow_mut().areas = areas.clone();
                    sheet.draw_list();
                    sheet.draw_page();
                    let changed = Rc::clone(&sheet.state.borrow().changed);
                    changed(&project_id, areas);
                }
                Ok(_) => sheet.toast("The hub did not answer with the areas"),
                Err(why) => {
                    sheet.toast(&format!("Couldn’t change the areas: {why}"));
                    // What was turned or typed goes back to what the hub has.
                    sheet.draw_page();
                }
            }
        });
    }

    fn toast(&self, message: &str) {
        self.toasts.add_toast(adw::Toast::new(message));
    }

    /// Moves the area at `from` to `to`, as a drop does.
    pub fn reorder(&self, from: usize, to: usize) {
        let moved = move_to(&self.state.borrow().areas, from, to);
        if let Some((area_id, position)) = moved {
            self.change(ProjectAreaChange::Move { area_id, position });
        }
    }

    fn draw_list(&self) {
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        let (name, owner, areas, counts) = {
            let state = self.state.borrow();
            (
                state.project_name.clone(),
                state.owner,
                state.areas.clone(),
                state.counts.clone(),
            )
        };
        let about = gtk::Label::builder()
            .label(ABOUT)
            .xalign(0.0)
            .wrap(true)
            .build();
        about.add_css_class("dim-label");
        self.list.append(&about);
        let group = adw::PreferencesGroup::builder().title(&name).build();
        let live: Vec<&ProjectArea> = areas.iter().filter(|a| !a.archived).collect();
        for (at, area) in live.iter().enumerate() {
            let row = adw::ActionRow::builder()
                .title(&area.name)
                .activatable(true)
                .build();
            if owner {
                let grip = gtk::Image::from_icon_name("list-drag-handle-symbolic");
                grip.add_css_class("dim-label");
                row.add_prefix(&grip);
                self.draggable(&row, at);
            }
            if area.default {
                let default = gtk::Label::new(Some("default"));
                default.add_css_class("dim-label");
                row.add_suffix(&default);
            }
            let count = gtk::Label::new(Some(
                &counts.get(&area.area_id).copied().unwrap_or(0).to_string(),
            ));
            count.add_css_class("dim-label");
            count.add_css_class("numeric");
            row.add_suffix(&count);
            row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
            let (sheet, id) = (self.clone(), area.area_id.clone());
            row.connect_activated(move |_| sheet.open_area(&id));
            group.add(&row);
        }
        if live.is_empty() {
            let row = adw::ActionRow::builder().title("No areas yet").build();
            row.add_css_class("dim-label");
            group.add(&row);
        }
        if owner {
            group.add(&accent_row("Add area", {
                let sheet = self.clone();
                move || sheet.add_area()
            }));
        }
        if owner && live.len() > 1 {
            self.list.append(&with_note(
                &group,
                "Drag to reorder. Lanes follow this order.",
            ));
        } else {
            self.list.append(&group);
        }
        let archived: Vec<&ProjectArea> = areas.iter().filter(|a| a.archived).collect();
        if !archived.is_empty() {
            let group = adw::PreferencesGroup::builder().title("Archived").build();
            for area in archived {
                let row = adw::ActionRow::builder().title(&area.name).build();
                if owner {
                    let restore = crate::design::button("Restore", crate::design::Kind::Ghost);
                    let (sheet, id) = (self.clone(), area.area_id.clone());
                    restore.connect_clicked(move |_| {
                        sheet.change(ProjectAreaChange::Restore {
                            area_id: id.clone(),
                        });
                    });
                    row.add_suffix(&restore);
                }
                group.add(&row);
            }
            self.list.append(&group);
        }
    }

    /// A row that drags onto another to move there.
    fn draggable(&self, row: &adw::ActionRow, at: usize) {
        let drag = gtk::DragSource::new();
        drag.set_actions(gtk::gdk::DragAction::MOVE);
        let from = u32::try_from(at).unwrap_or(u32::MAX);
        drag.connect_prepare(move |_, _, _| {
            Some(gtk::gdk::ContentProvider::for_value(&from.to_value()))
        });
        row.add_controller(drag);
        let drop = gtk::DropTarget::new(u32::static_type(), gtk::gdk::DragAction::MOVE);
        let sheet = self.clone();
        drop.connect_drop(move |_, value, _, _| {
            let Ok(from) = value.get::<u32>() else {
                return false;
            };
            sheet.reorder(from as usize, at);
            true
        });
        row.add_controller(drop);
    }

    // screen: area-new
    /// Pushes the page of a new area: its name, and Add.
    pub fn add_area(&self) {
        let name = adw::EntryRow::builder().title("Name").build();
        let add = gtk::Button::with_label("Add");
        add.add_css_class("suggested-action");
        add.set_valign(gtk::Align::Center);
        add.set_sensitive(false);
        let enable = add.clone();
        name.connect_changed(move |entry| {
            enable.set_sensitive(!entry.text().trim().is_empty());
        });
        let group = adw::PreferencesGroup::new();
        group.add(&name);
        let content = page_box();
        content.append(&group);
        let page = self.page("New area", &content, Some(&add));
        let (sheet, page_nav) = (self.clone(), self.nav.clone());
        let entry = name.clone();
        let submit = move || {
            let name = entry.text().trim().to_owned();
            if name.is_empty() {
                return;
            }
            sheet.change(ProjectAreaChange::Add { name });
            page_nav.pop();
        };
        let again = submit.clone();
        add.connect_clicked(move |_| submit());
        name.connect_entry_activated(move |_| again());
        self.nav.push(&page);
        name.grab_focus();
    }

    /// Pushes `area`'s page.
    pub fn open_area(&self, area: &AreaId) {
        let content = page_box();
        let title = self
            .state
            .borrow()
            .areas
            .iter()
            .find(|a| &a.area_id == area)
            .map_or_else(String::new, |a| a.name.clone());
        let page = self.page(&title, &content, None);
        self.state.borrow_mut().page = Some((area.clone(), content, page.clone()));
        self.draw_page();
        self.nav.push(&page);
    }

    fn page(
        &self,
        title: &str,
        content: &gtk::Box,
        end: Option<&gtk::Button>,
    ) -> adw::NavigationPage {
        let header = adw::HeaderBar::builder()
            .show_end_title_buttons(false)
            .show_start_title_buttons(false)
            .build();
        if let Some(end) = end {
            header.pack_end(end);
        } else {
            let done = gtk::Button::with_label("Done");
            done.add_css_class("suggested-action");
            done.set_valign(gtk::Align::Center);
            let dialog = self.dialog.clone();
            done.connect_clicked(move |_| {
                dialog.close();
            });
            header.pack_end(&done);
        }
        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.set_content(Some(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .child(content)
                .build(),
        ));
        adw::NavigationPage::builder()
            .title(title)
            .child(&view)
            .build()
    }

    /// Fills the shown area's page from the areas.
    // screen: area-page
    fn draw_page(&self) {
        let Some((id, content, page)) = self.state.borrow().page.clone() else {
            return;
        };
        while let Some(child) = content.first_child() {
            content.remove(&child);
        }
        let (owner, areas) = {
            let state = self.state.borrow();
            (state.owner, state.areas.clone())
        };
        let Some(area) = areas.iter().find(|a| a.area_id == id).cloned() else {
            return;
        };
        page.set_title(&area.name);
        let main = adw::PreferencesGroup::new();
        if owner && !area.archived {
            let name = adw::EntryRow::builder()
                .title("Name")
                .text(&area.name)
                .show_apply_button(true)
                .build();
            let (sheet, area_id) = (self.clone(), id.clone());
            name.connect_apply(move |entry| {
                let name = entry.text().trim().to_owned();
                if !name.is_empty() {
                    sheet.change(ProjectAreaChange::Rename {
                        area_id: area_id.clone(),
                        name,
                    });
                }
            });
            main.add(&name);
            let default = adw::SwitchRow::builder()
                .title("Default area")
                .active(area.default)
                // There is always one default: another area's switch takes it over.
                .sensitive(!area.default)
                .build();
            let (sheet, area_id) = (self.clone(), id.clone());
            default.connect_active_notify(move |row| {
                if row.is_active() {
                    sheet.change(ProjectAreaChange::SetDefault {
                        area_id: area_id.clone(),
                    });
                }
            });
            main.add(&default);
        } else {
            let name = adw::ActionRow::builder()
                .title("Name")
                .subtitle(&area.name)
                .subtitle_selectable(true)
                .build();
            name.add_css_class("property");
            main.add(&name);
            let default = adw::ActionRow::builder().title("Default area").build();
            let word = gtk::Label::new(Some(if area.default { "Yes" } else { "No" }));
            word.add_css_class("dim-label");
            default.add_suffix(&word);
            main.add(&default);
        }
        content.append(&with_note(&main, &default_note(&areas)));

        let links = adw::PreferencesGroup::builder()
            .title(format!("New items from these go into {}:", area.name))
            .build();
        for (at, link) in area.links.iter().enumerate() {
            let (kind, value) = link_words(link);
            let row = adw::ActionRow::builder().title(kind).build();
            let value = gtk::Label::new(Some(value));
            value.add_css_class("dim-label");
            row.add_suffix(&value);
            if owner {
                let remove = crate::design::icon_button("list-remove-symbolic", "Remove");
                let (sheet, area_id, mut kept) = (self.clone(), id.clone(), area.links.clone());
                kept.remove(at);
                remove.connect_clicked(move |_| {
                    sheet.change(ProjectAreaChange::SetLinks {
                        area_id: area_id.clone(),
                        links: kept.clone(),
                    });
                });
                row.add_suffix(&remove);
            }
            links.add(&row);
        }
        if area.links.is_empty() && !owner {
            let row = adw::ActionRow::builder().title("None").build();
            row.add_css_class("dim-label");
            links.add(&row);
        }
        if owner {
            links.add(&accent_row("Add a list, component or label", {
                let (sheet, area_id) = (self.clone(), id.clone());
                move || sheet.open_new_link(&area_id)
            }));
        }
        content.append(&links);

        if owner && !area.archived {
            let others = areas.iter().filter(|a| !a.archived).count() > 1;
            let archive = adw::ActionRow::builder()
                .title("Archive area")
                .activatable(true)
                // The default goes only as the last area: another takes it over first.
                .sensitive(!(area.default && others))
                .build();
            archive.add_css_class("error");
            let (sheet, area_id) = (self.clone(), id.clone());
            archive.connect_activated(move |_| {
                sheet.change(ProjectAreaChange::Archive {
                    area_id: area_id.clone(),
                });
                sheet.nav.pop();
            });
            let group = adw::PreferencesGroup::new();
            group.add(&archive);
            content.append(&with_note(
                &group,
                if area.default && others {
                    "Make another area the default before archiving this one."
                } else {
                    "Its tasks move to the default area."
                },
            ));
        }
    }

    // screen: area-link
    /// Pushes the page that adds a link to `area`.
    fn open_new_link(&self, area: &AreaId) {
        let kind = adw::ComboRow::builder()
            .title("Kind")
            .model(&gtk::StringList::new(&LINK_KINDS))
            .build();
        let value = adw::EntryRow::builder()
            .title("List id, component or label")
            .build();
        let add = gtk::Button::with_label("Add");
        add.add_css_class("suggested-action");
        add.set_valign(gtk::Align::Center);
        add.set_sensitive(false);
        let enable = add.clone();
        value.connect_changed(move |entry| {
            enable.set_sensitive(!entry.text().trim().is_empty());
        });
        let group = adw::PreferencesGroup::new();
        group.add(&kind);
        group.add(&value);
        let content = page_box();
        content.append(&group);
        let page = self.page("Add a link", &content, Some(&add));
        let (sheet, area_id) = (self.clone(), area.clone());
        add.connect_clicked(move |_| {
            let mut links = sheet
                .state
                .borrow()
                .areas
                .iter()
                .find(|a| a.area_id == area_id)
                .map(|a| a.links.clone())
                .unwrap_or_default();
            links.push(new_link(kind.selected(), &value.text()));
            sheet.change(ProjectAreaChange::SetLinks {
                area_id: area_id.clone(),
                links,
            });
            sheet.nav.pop();
        });
        self.nav.push(&page);
    }
}

/// A quiet line under a group.
fn note(text: &str) -> gtk::Label {
    let note = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .build();
    note.add_css_class("dim-label");
    note.add_css_class("caption");
    note
}

/// `group` with a quiet line under it.
fn with_note(group: &adw::PreferencesGroup, text: &str) -> gtk::Box {
    let both = gtk::Box::new(gtk::Orientation::Vertical, 6);
    both.append(group);
    both.append(&note(text));
    both
}

fn page_box() -> gtk::Box {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 18);
    content.set_margin_top(6);
    content.set_margin_bottom(18);
    content.set_margin_start(18);
    content.set_margin_end(18);
    content
}

/// A row whose title is an action in the accent: "＋ Add area".
fn accent_row(title: &str, act: impl Fn() + 'static) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .activatable(true)
        .build();
    row.add_css_class("accent");
    row.add_prefix(&gtk::Image::from_icon_name("list-add-symbolic"));
    row.connect_activated(move |_| act());
    row
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task_board::fixtures::trip_areas;

    #[test]
    fn links_read_as_their_kind_and_value() {
        assert_eq!(
            link_words(&new_link(0, " list-9 ")),
            ("Basecamp to-do list", "list-9")
        );
        assert_eq!(
            link_words(&new_link(1, "Search")),
            ("Jira component", "Search")
        );
        assert_eq!(link_words(&new_link(2, "ui")), ("Jira label", "ui"));
    }

    #[test]
    fn a_drop_moves_among_the_shown_areas_past_archived_ones() {
        use crate::task_board::fixtures::area;
        let mut archived = area("a-old", "Old", false, Vec::new());
        archived.archived = true;
        // Shown: B, C, D; stored: B, Old, C, D.
        let areas = vec![
            area("b", "B", true, Vec::new()),
            archived,
            area("c", "C", false, Vec::new()),
            area("d", "D", false, Vec::new()),
        ];
        // B onto C: after C, past Old, as the hub counts once B is out.
        assert_eq!(move_to(&areas, 0, 1), Some((AreaId::new("b"), 2)));
        // D onto B: before B.
        assert_eq!(move_to(&areas, 2, 0), Some((AreaId::new("d"), 0)));
        assert_eq!(move_to(&areas, 1, 1), None);
        assert_eq!(move_to(&areas, 0, 3), None);
    }

    #[test]
    fn the_default_note_names_the_default() {
        assert_eq!(
            default_note(&trip_areas()),
            "New items that match no area go into the default area, Bugs."
        );
    }
}
