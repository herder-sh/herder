//! Web artifacts on a hub, as an integration, the same as the Mac app's (`WebArtifactsPage`):
//! Integrations lists them for each hub this device owns and says whether they are on; their
//! page has the hub's `[hub.web]` settings (on or off, the listener, the public URL, how long
//! versions are kept, the hub's disk or a bucket), Check and Apply, and what the hub publishes,
//! each with Unpublish. The keys of a bucket stay in the hub's environment: no command carries
//! them, so this never asks for them.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use herder_client_core::Machine;
use herder_protocol::{
    CommandBody, CommandResult, HostId, PublishedArtifact, Role, Timestamp, WebArtifactSettings,
    WebArtifactStorage, WebArtifacts, WebArtifactsCheck, WebArtifactsProbe,
};

use crate::design::{DestructiveAction, Scope};
use crate::integrations::IntegrationsPage;

/// The hubs whose web artifacts Integrations lists: those this device owns.
pub fn hubs(machines: &[Machine]) -> Vec<&Machine> {
    machines
        .iter()
        .filter(|m| crate::hub::is_hub(m) && m.role == Some(Role::Owner))
        .collect()
}

/// What Integrations says of a hub's web artifacts: "On · https://artifacts.example.com",
/// "Off", or why they couldn't be read.
pub fn status(web: &Result<WebArtifacts, String>) -> String {
    match web {
        Err(why) => why.clone(),
        Ok(web) if web.settings.enabled => match &web.settings.public_url {
            Some(url) => format!("On · {url}"),
            None => "On".to_owned(),
        },
        Ok(_) => "Off".to_owned(),
    }
}

/// The settings as the form edits them: text as typed, a bucket's fields kept while the hub's
/// disk is picked, so switching back loses nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub enabled: bool,
    pub listen: String,
    pub public_url: String,
    pub retention_days: String,
    pub bucket: bool,
    pub bucket_name: String,
    pub endpoint: String,
    pub region: String,
    pub path_style: bool,
}

impl Draft {
    pub fn new(settings: &WebArtifactSettings) -> Self {
        let mut draft = Self {
            enabled: settings.enabled,
            listen: settings.listen.clone().unwrap_or_default(),
            public_url: settings.public_url.clone().unwrap_or_default(),
            retention_days: settings
                .retention_days
                .map(|days| days.to_string())
                .unwrap_or_default(),
            bucket: false,
            bucket_name: String::new(),
            endpoint: String::new(),
            region: String::new(),
            path_style: true,
        };
        if let WebArtifactStorage::S3 {
            bucket,
            endpoint,
            region,
            path_style,
        } = &settings.storage
        {
            draft.bucket = true;
            draft.bucket_name.clone_from(bucket);
            draft.endpoint = endpoint.clone().unwrap_or_default();
            draft.region = region.clone().unwrap_or_default();
            draft.path_style = *path_style;
        }
        draft
    }

    /// What the retention says is wrong, if anything; the hub checks the rest.
    pub fn retention_problem(&self) -> Option<&'static str> {
        retention_problem(&self.retention_days)
    }

    /// The settings to send, blank fields left out.
    pub fn settings(&self) -> Result<WebArtifactSettings, String> {
        if let Some(problem) = self.retention_problem() {
            return Err(problem.to_owned());
        }
        fn value(text: &str) -> Option<String> {
            let text = text.trim();
            (!text.is_empty()).then(|| text.to_owned())
        }
        let storage = if self.bucket {
            WebArtifactStorage::S3 {
                bucket: self.bucket_name.trim().to_owned(),
                endpoint: value(&self.endpoint),
                region: value(&self.region),
                path_style: self.path_style,
            }
        } else {
            WebArtifactStorage::Disk
        };
        Ok(WebArtifactSettings {
            enabled: self.enabled,
            listen: value(&self.listen),
            public_url: value(&self.public_url),
            retention_days: value(&self.retention_days).and_then(|days| days.parse().ok()),
            storage,
        })
    }
}

/// "3 versions · updated 2 days ago".
pub fn summary(artifact: &PublishedArtifact, now: Timestamp) -> String {
    let versions = match artifact.versions {
        1 => "1 version".to_owned(),
        n => format!("{n} versions"),
    };
    format!(
        "{versions} · updated {}",
        crate::hub_page::ago(artifact.updated_at, now)
    )
}

/// What unpublishing `artifact` from the hub named `hub` asks first.
pub fn unpublishing(artifact: &PublishedArtifact, hub: &str) -> DestructiveAction {
    DestructiveAction {
        verb: "Unpublish".to_owned(),
        object: "artifact".to_owned(),
        identity: title(artifact),
        detail: String::new(),
        scope: Scope::Hub(hub.to_owned()),
        preposition: "from".to_owned(),
        consequences: vec![
            "Its latest link and every version link stop working. It stays in its herder thread."
                .to_owned(),
        ],
        recovery: None,
        irreversible: Some("Its published versions are deleted from the hub’s storage.".to_owned()),
    }
}

fn title(artifact: &PublishedArtifact) -> String {
    artifact
        .title
        .clone()
        .unwrap_or_else(|| "Untitled".to_owned())
}

/// A hub's web artifacts page, opened from Integrations. Cheap to clone.
// screen: web-artifacts
#[derive(Clone)]
pub struct WebArtifactsPage {
    integrations: IntegrationsPage,
    hub: HostId,
    /// The hub's name.
    name: String,
    page: adw::PreferencesPage,
    state: Rc<RefCell<PageState>>,
}

#[derive(Default)]
struct PageState {
    /// `None` while asking.
    web: Option<Result<WebArtifacts, String>>,
    published: Option<Result<Vec<PublishedArtifact>, String>>,
    /// The last check: `None` until one is asked for, `Some(None)` while checking.
    check: Option<Option<Result<WebArtifactsCheck, String>>>,
    draft: Option<Draft>,
    /// The settings the draft started from, to tell whether it changed.
    original: Option<Draft>,
    form: Vec<adw::PreferencesGroup>,
    rest: Vec<adw::PreferencesGroup>,
    apply: Option<gtk::Button>,
    applying: bool,
}

impl WebArtifactsPage {
    /// Opens the web artifacts of `hub`, named `name`, as a page over Integrations.
    pub fn open(
        integrations: &IntegrationsPage,
        nav: &adw::NavigationView,
        hub: &HostId,
        name: &str,
    ) -> Self {
        let page = adw::PreferencesPage::new();
        let this = Self {
            integrations: integrations.clone(),
            hub: hub.clone(),
            name: name.to_owned(),
            page: page.clone(),
            state: Rc::default(),
        };
        let view = adw::ToolbarView::new();
        let header = adw::HeaderBar::new();
        let reload = gtk::Button::builder()
            .icon_name("view-refresh-symbolic")
            .tooltip_text("Reload")
            .build();
        let reloaded = this.clone();
        reload.connect_clicked(move |_| reloaded.reload());
        header.pack_end(&reload);
        view.add_top_bar(&header);
        view.set_content(Some(&page));
        nav.push(
            &adw::NavigationPage::builder()
                .title("Web artifacts")
                .tag("web-artifacts")
                .child(&view)
                .build(),
        );
        this.reload();
        this
    }

    /// Asks the hub for its settings and what it publishes; the form follows what it has.
    pub fn reload(&self) {
        {
            let mut state = self.state.borrow_mut();
            state.web = None;
            state.draft = None;
            state.original = None;
        }
        self.draw_form();
        self.draw_rest();
        let Some(reply) = self
            .integrations
            .send(&self.hub, CommandBody::GetWebArtifacts)
        else {
            return;
        };
        let page = self.clone();
        glib::spawn_future_local(async move {
            let web = answer(reply.await);
            page.loaded(web);
            page.list();
        });
    }

    fn loaded(&self, web: Result<WebArtifacts, String>) {
        {
            let mut state = self.state.borrow_mut();
            let draft = web.as_ref().ok().map(|web| Draft::new(&web.settings));
            state.draft.clone_from(&draft);
            state.original = draft;
            state.web = Some(web);
        }
        self.draw_form();
        self.draw_rest();
    }

    fn list(&self) {
        let Some(reply) = self
            .integrations
            .send(&self.hub, CommandBody::ListPublishedArtifacts)
        else {
            return;
        };
        let page = self.clone();
        glib::spawn_future_local(async move {
            let published = match reply.await {
                Ok(CommandResult::PublishedArtifacts { artifacts }) => Ok(artifacts),
                Ok(other) => Err(format!("The hub answered {other:?}")),
                Err(why) => Err(why),
            };
            page.state.borrow_mut().published = Some(published);
            page.draw_rest();
        });
    }

    /// Draws the settings afresh, from the draft.
    fn draw_form(&self) {
        let old = std::mem::take(&mut self.state.borrow_mut().form);
        for group in old {
            self.page.remove(&group);
        }
        let mut groups = Vec::new();
        let (web, draft) = {
            let state = self.state.borrow();
            (state.web.clone(), state.draft.clone())
        };
        match (web, draft) {
            (None, _) => {
                let group = adw::PreferencesGroup::new();
                group.add(&adw::ActionRow::builder().title("Asking the hub…").build());
                groups.push(group);
            }
            (Some(Err(why)), _) => {
                let group = adw::PreferencesGroup::builder()
                    .title("Couldn’t read the hub’s web artifacts")
                    .description(glib::markup_escape_text(&why))
                    .build();
                groups.push(group);
            }
            (Some(Ok(web)), Some(draft)) => groups.extend(self.form(&web, &draft)),
            (Some(Ok(_)), None) => {}
        }
        // The form goes first, above the check and the published list.
        let rest = std::mem::take(&mut self.state.borrow_mut().rest);
        for group in &rest {
            self.page.remove(group);
        }
        for group in groups.iter().chain(&rest) {
            self.page.add(group);
        }
        let mut state = self.state.borrow_mut();
        state.form = groups;
        state.rest = rest;
    }

    fn form(&self, web: &WebArtifacts, draft: &Draft) -> Vec<adw::PreferencesGroup> {
        let links = adw::PreferencesGroup::builder().title("Links").build();
        if web.deployment {
            links.set_description(Some(
                "Managed by the hub’s config file. To set these here instead, remove the \
                 [hub.web] section from the hub’s config, restart the hub, then set them again \
                 here. Until then they’re read-only.",
            ));
        }
        let enabled = adw::SwitchRow::builder()
            .title("Artifact links")
            .subtitle("Published files get links anyone can open. While off, they stay in their herder threads.")
            .active(draft.enabled)
            .sensitive(!web.deployment)
            .build();
        let edited = self.clone();
        enabled.connect_active_notify(move |row| edited.edit(|d| d.enabled = row.is_active()));
        links.add(&enabled);
        links.add(&self.entry(
            "Listener · ip:port",
            &draft.listen,
            !web.deployment,
            |d, text| d.listen = text,
        ));
        links.add(&self.entry(
            "Public URL",
            &draft.public_url,
            !web.deployment,
            |d, text| d.public_url = text,
        ));
        let retention = self.entry(
            "Keep versions for, in days · blank keeps every one",
            &draft.retention_days,
            !web.deployment,
            |d, text| d.retention_days = text,
        );
        retention.connect_changed(|row| {
            let wrong = retention_problem(&row.text());
            row.set_tooltip_text(wrong);
            if wrong.is_some() {
                row.add_css_class("error");
            } else {
                row.remove_css_class("error");
            }
        });
        links.add(&retention);

        let storage = adw::PreferencesGroup::builder().title("Storage").build();
        let kind = adw::ComboRow::builder()
            .title("Where files are kept")
            .model(&gtk::StringList::new(&["Hub’s disk", "Bucket"]))
            .selected(u32::from(draft.bucket))
            .sensitive(!web.deployment)
            .build();
        storage.add(&kind);
        let bucket_rows: Vec<gtk::Widget> = vec![
            self.entry("Bucket", &draft.bucket_name, !web.deployment, |d, text| {
                d.bucket_name = text;
            })
            .upcast(),
            self.entry(
                "Endpoint · when it is not AWS",
                &draft.endpoint,
                !web.deployment,
                |d, text| d.endpoint = text,
            )
            .upcast(),
            self.entry(
                "Region · auto for R2",
                &draft.region,
                !web.deployment,
                |d, text| {
                    d.region = text;
                },
            )
            .upcast(),
            {
                let row = adw::SwitchRow::builder()
                    .title("Bucket in the path")
                    .subtitle("Address the bucket in the URL’s path, not as a subdomain.")
                    .active(draft.path_style)
                    .sensitive(!web.deployment)
                    .build();
                let edited = self.clone();
                row.connect_active_notify(move |row| {
                    edited.edit(|d| d.path_style = row.is_active())
                });
                row.upcast()
            },
            keys(web.storage_keys).upcast(),
        ];
        for row in &bucket_rows {
            row.set_visible(draft.bucket);
            storage.add(row);
        }
        let disk = adw::ActionRow::builder()
            .title("Files are kept in the hub’s data directory.")
            .visible(!draft.bucket)
            .build();
        disk.add_css_class("dim-label");
        storage.add(&disk);
        let edited = self.clone();
        kind.connect_selected_notify(move |kind| {
            let bucket = kind.selected() == 1;
            for row in &bucket_rows {
                row.set_visible(bucket);
            }
            disk.set_visible(!bucket);
            edited.edit(|d| d.bucket = bucket);
        });

        let actions = adw::PreferencesGroup::new();
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let check = crate::design::button("Check", crate::design::Kind::Secondary);
        let checked = self.clone();
        check.connect_clicked(move |_| checked.run_check());
        buttons.append(&check);
        if !web.deployment {
            let apply = crate::design::button("Apply", crate::design::Kind::Primary);
            let applied = self.clone();
            apply.connect_clicked(move |_| applied.apply());
            buttons.append(&apply);
            self.state.borrow_mut().apply = Some(apply);
        }
        actions.add(&buttons);
        self.update_buttons();
        vec![links, storage, actions]
    }

    /// A text field of the form, editing the draft with `set`.
    fn entry(
        &self,
        title: &str,
        text: &str,
        editable: bool,
        set: impl Fn(&mut Draft, String) + 'static,
    ) -> adw::EntryRow {
        let row = adw::EntryRow::builder()
            .title(title)
            .text(text)
            .sensitive(editable)
            .build();
        row.add_css_class("monospace");
        let edited = self.clone();
        row.connect_changed(move |row| {
            let text = row.text().to_string();
            edited.edit(|d| set(d, text));
        });
        row
    }

    fn edit(&self, change: impl FnOnce(&mut Draft)) {
        if let Some(draft) = self.state.borrow_mut().draft.as_mut() {
            change(draft);
        }
        self.update_buttons();
    }

    /// Apply waits for a change, and both wait for a retention that reads.
    fn update_buttons(&self) {
        let state = self.state.borrow();
        let Some(draft) = &state.draft else {
            return;
        };
        let readable = draft.retention_problem().is_none();
        if let Some(apply) = &state.apply {
            apply.set_label(if state.applying {
                "Applying…"
            } else {
                "Apply"
            });
            apply.set_sensitive(
                readable && !state.applying && Some(draft) != state.original.as_ref(),
            );
        }
    }

    fn run_check(&self) {
        let Some(Ok(settings)) = self.state.borrow().draft.as_ref().map(Draft::settings) else {
            return;
        };
        let Some(reply) = self.integrations.send(
            &self.hub,
            CommandBody::CheckWebArtifacts {
                settings: Box::new(settings),
            },
        ) else {
            return;
        };
        self.state.borrow_mut().check = Some(None);
        self.draw_rest();
        let page = self.clone();
        glib::spawn_future_local(async move {
            let found = match reply.await {
                Ok(CommandResult::WebArtifactsCheck { check }) => Ok(check),
                Ok(other) => Err(format!("The hub answered {other:?}")),
                Err(why) => Err(why),
            };
            page.state.borrow_mut().check = Some(Some(found));
            page.draw_rest();
        });
    }

    /// Has the hub apply the draft; on a refusal it keeps what it had, and the toast says why.
    fn apply(&self) {
        let settings = match self.state.borrow().draft.as_ref().map(Draft::settings) {
            Some(Ok(settings)) => settings,
            _ => return,
        };
        let Some(reply) = self.integrations.send(
            &self.hub,
            CommandBody::SetWebArtifacts {
                settings: Box::new(settings),
            },
        ) else {
            return;
        };
        self.state.borrow_mut().applying = true;
        self.update_buttons();
        let page = self.clone();
        glib::spawn_future_local(async move {
            let web = answer(reply.await);
            page.state.borrow_mut().applying = false;
            match web {
                // The form shows what the hub kept, as it put it.
                Ok(web) => {
                    page.loaded(Ok(web));
                    page.list();
                    page.integrations.ask_web(&page.hub);
                }
                Err(why) => {
                    page.update_buttons();
                    page.integrations
                        .toast(&format!("The hub kept its settings: {why}"));
                }
            }
        });
    }

    /// Draws the check and the published list afresh.
    fn draw_rest(&self) {
        let old = std::mem::take(&mut self.state.borrow_mut().rest);
        for group in old {
            self.page.remove(&group);
        }
        let (check, published, loaded) = {
            let state = self.state.borrow();
            (
                state.check.clone(),
                state.published.clone(),
                matches!(state.web, Some(Ok(_))),
            )
        };
        let mut groups = Vec::new();
        if let Some(check) = check {
            let group = adw::PreferencesGroup::builder().title("Check").build();
            match check {
                None => group.add(&adw::ActionRow::builder().title("Checking…").build()),
                Some(Err(why)) => group.add(
                    &adw::ActionRow::builder()
                        .title(glib::markup_escape_text(&why))
                        .build(),
                ),
                Some(Ok(found)) => {
                    group.add(&probe("HTTPS", &found.https));
                    group.add(&probe("Storage", &found.storage));
                }
            }
            groups.push(group);
        }
        if loaded {
            groups.push(self.published(published));
        }
        for group in &groups {
            self.page.add(group);
        }
        self.state.borrow_mut().rest = groups;
    }

    fn published(
        &self,
        published: Option<Result<Vec<PublishedArtifact>, String>>,
    ) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::builder().title("Published").build();
        match published {
            None => group.add(&adw::ActionRow::builder().title("Asking the hub…").build()),
            Some(Err(why)) => group.add(
                &adw::ActionRow::builder()
                    .title(glib::markup_escape_text(&why))
                    .build(),
            ),
            Some(Ok(list)) if list.is_empty() => group.add(
                &adw::ActionRow::builder()
                    .title("Nothing yet: an agent’s publish shares a link here")
                    .build(),
            ),
            Some(Ok(list)) => {
                let now = Timestamp::now();
                for artifact in list {
                    group.add(&self.published_row(&artifact, now));
                }
            }
        }
        group
    }

    fn published_row(&self, artifact: &PublishedArtifact, now: Timestamp) -> adw::ActionRow {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&title(artifact)))
            .subtitle(summary(artifact, now))
            .activatable(true)
            .build();
        let url = artifact.url.clone();
        row.connect_activated(move |row| {
            let window = row.root().and_downcast::<gtk::Window>();
            gtk::UriLauncher::new(&url).launch(window.as_ref(), gio::Cancellable::NONE, |_| {});
        });
        let remove = gtk::Button::builder()
            .icon_name("user-trash-symbolic")
            .tooltip_text("Unpublish…")
            .valign(gtk::Align::Center)
            .build();
        remove.add_css_class("flat");
        let page = self.clone();
        let artifact = artifact.clone();
        remove.connect_clicked(move |button| {
            let asked = unpublishing(&artifact, &page.name);
            let page = page.clone();
            let artifact_id = artifact.artifact_id.clone();
            crate::design::confirm_destructive(button, &asked, move || {
                page.unpublish(artifact_id.clone());
            });
        });
        row.add_suffix(&remove);
        row
    }

    fn unpublish(&self, artifact_id: herder_protocol::ArtifactId) {
        let Some(reply) = self
            .integrations
            .send(&self.hub, CommandBody::UnpublishArtifact { artifact_id })
        else {
            return;
        };
        let page = self.clone();
        glib::spawn_future_local(async move {
            if let Err(why) = reply.await {
                page.integrations
                    .toast(&format!("Couldn’t unpublish: {why}"));
            }
            page.list();
        });
    }
}

/// What `days`, as typed for retention, says is wrong, if anything: blank keeps every version.
fn retention_problem(days: &str) -> Option<&'static str> {
    let days = days.trim();
    match days.parse::<u32>() {
        _ if days.is_empty() => None,
        Ok(days) if days > 0 => None,
        _ => Some("A whole number of days, at least 1."),
    }
}

fn answer(reply: Result<CommandResult, String>) -> Result<WebArtifacts, String> {
    match reply {
        Ok(CommandResult::WebArtifacts { web_artifacts }) => Ok(*web_artifacts),
        Ok(other) => Err(format!("The hub answered {other:?}")),
        Err(why) => Err(why),
    }
}

/// Whether the hub has a bucket's keys; never what they are.
fn keys(present: bool) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title("Keys")
        .subtitle(if present {
            "In the hub’s environment."
        } else {
            "None yet: set HERDER_ARTIFACTS_ACCESS_KEY_ID and \
             HERDER_ARTIFACTS_SECRET_ACCESS_KEY in the hub’s environment."
        })
        .subtitle_lines(0)
        .build();
    let glyph = gtk::Image::from_icon_name(if present {
        "object-select-symbolic"
    } else {
        "dialog-warning-symbolic"
    });
    glyph.add_css_class(if present { "success" } else { "warning" });
    row.add_prefix(&glyph);
    row
}

/// One check's outcome: a glyph, in colour, then what the hub found.
fn probe(title: &str, probe: &WebArtifactsProbe) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(glib::markup_escape_text(&probe.message))
        .subtitle_lines(0)
        .build();
    let glyph = gtk::Image::from_icon_name(if probe.ok {
        "object-select-symbolic"
    } else {
        "dialog-error-symbolic"
    });
    glyph.add_css_class(if probe.ok { "success" } else { "error" });
    glyph.set_tooltip_text(Some(if probe.ok { "Passed" } else { "Failed" }));
    row.add_prefix(&glyph);
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> WebArtifactSettings {
        WebArtifactSettings {
            enabled: true,
            listen: Some("127.0.0.1:8080".to_owned()),
            public_url: Some("https://artifacts.example.com".to_owned()),
            retention_days: Some(365),
            storage: WebArtifactStorage::S3 {
                bucket: "herder-artifacts".to_owned(),
                endpoint: None,
                region: Some("auto".to_owned()),
                path_style: true,
            },
        }
    }

    #[test]
    fn a_draft_sends_back_what_it_read_and_checks_its_retention() {
        let mut draft = Draft::new(&settings());
        assert_eq!(draft.settings(), Ok(settings()));
        // A bucket's fields stay while the disk is picked.
        draft.bucket = false;
        assert_eq!(
            draft.settings().map(|s| s.storage),
            Ok(WebArtifactStorage::Disk)
        );
        draft.bucket = true;
        assert_eq!(draft.settings(), Ok(settings()));
        draft.retention_days = "0".to_owned();
        assert!(draft.settings().is_err());
        draft.retention_days = " ".to_owned();
        assert_eq!(draft.settings().map(|s| s.retention_days), Ok(None));
    }

    #[test]
    fn the_status_says_whether_links_are_on_and_where() {
        let mut web = WebArtifacts {
            settings: settings(),
            deployment: false,
            storage_keys: true,
        };
        assert_eq!(
            status(&Ok(web.clone())),
            "On · https://artifacts.example.com"
        );
        web.settings.enabled = false;
        assert_eq!(status(&Ok(web)), "Off");
        assert_eq!(status(&Err("offline".to_owned())), "offline");
    }
}
