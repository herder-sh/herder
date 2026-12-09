//! A machine's MCP servers, as the Mac's machine page lists them: a row for each, to turn on
//! and off, edit, copy to another machine or remove; **Add** and **Paste JSON** in the header.
//! The servers are the machine's settings (`get_settings`, `set_settings`): each change starts
//! from what the machine has then, so one made from another device meanwhile is kept.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::str::FromStr;

use adw::prelude::*;
use gtk::glib;
use herder_client_core::{ConnectionState, Machine};
use herder_protocol::{
    CommandBody, CommandResult, DaemonSettings, HostId, McpServerSettings, McpTransport, ProjectId,
    Role, SecretRef,
};
use serde_json::Value;

use crate::design::{DestructiveAction, Scope, confirm_destructive};
use crate::session_view::Sender;
use crate::skills::join_names;

/// How a CLI reaches an MCP server, as the form picks it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Stdio,
    Http,
    Sse,
}

impl Kind {
    pub fn of(transport: &McpTransport) -> Self {
        match transport {
            McpTransport::Stdio { .. } => Self::Stdio,
            McpTransport::Http { .. } => Self::Http,
            McpTransport::Sse { .. } => Self::Sse,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Stdio => "Command",
            Self::Http => "HTTP",
            Self::Sse => "SSE",
        }
    }

    const ALL: [Self; 3] = [Self::Stdio, Self::Http, Self::Sse];
}

/// An MCP server as the form has it: every transport's fields, so switching transport keeps
/// what was typed; [`Draft::server`] is what is sent, with only the chosen transport's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub name: String,
    pub enabled: bool,
    pub project: Option<ProjectId>,
    pub kind: Kind,
    pub command: String,
    /// The arguments, one per line, so one may hold spaces.
    pub args: String,
    pub env: Vec<(String, String)>,
    pub secrets: Vec<String>,
    pub url: String,
    pub headers: Vec<(String, String)>,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            name: String::new(),
            enabled: true,
            project: None,
            kind: Kind::Stdio,
            command: String::new(),
            args: String::new(),
            env: Vec::new(),
            secrets: Vec::new(),
            url: String::new(),
            headers: Vec::new(),
        }
    }
}

/// The pairs of `map`, by key.
fn pairs(map: &HashMap<String, String>) -> Vec<(String, String)> {
    let mut pairs: Vec<_> = map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    pairs.sort();
    pairs
}

/// The pairs with a key, trimmed; a line left empty is no pair.
fn map(pairs: &[(String, String)]) -> HashMap<String, String> {
    pairs
        .iter()
        .filter(|(key, _)| !key.trim().is_empty())
        .map(|(key, value)| (key.trim().to_owned(), value.clone()))
        .collect()
}

/// A key two lines both set.
fn duplicate(pairs: &[(String, String)]) -> Option<String> {
    let mut seen = Vec::new();
    for (key, _) in pairs {
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        if seen.contains(&key) {
            return Some(key.to_owned());
        }
        seen.push(key);
    }
    None
}

impl Draft {
    pub fn of(server: &McpServerSettings) -> Self {
        let mut draft = Self {
            name: server.name.clone(),
            enabled: server.enabled,
            project: server.project.clone(),
            kind: Kind::of(&server.transport),
            ..Self::default()
        };
        match &server.transport {
            McpTransport::Stdio {
                command,
                args,
                env,
                secrets,
            } => {
                draft.command = command.clone();
                draft.args = args.join("\n");
                draft.env = pairs(env);
                draft.secrets = secrets.iter().map(ToString::to_string).collect();
            }
            McpTransport::Http { url, headers } | McpTransport::Sse { url, headers } => {
                draft.url = url.clone();
                draft.headers = pairs(headers);
            }
        }
        draft
    }

    pub fn server(&self) -> McpServerSettings {
        let transport = match self.kind {
            Kind::Stdio => McpTransport::Stdio {
                command: self.command.trim().to_owned(),
                args: self
                    .args
                    .split('\n')
                    .filter(|arg| !arg.is_empty())
                    .map(str::to_owned)
                    .collect(),
                env: map(&self.env),
                secrets: self
                    .secrets
                    .iter()
                    .filter_map(|secret| SecretRef::from_str(secret).ok())
                    .collect(),
            },
            Kind::Http => McpTransport::Http {
                url: self.url.trim().to_owned(),
                headers: map(&self.headers),
            },
            Kind::Sse => McpTransport::Sse {
                url: self.url.trim().to_owned(),
                headers: map(&self.headers),
            },
        };
        McpServerSettings {
            name: self.name.trim().to_owned(),
            enabled: self.enabled,
            project: self.project.clone(),
            transport,
        }
    }

    /// What is wrong with the server, as the machine would refuse it; `taken` are the names
    /// the other servers there use.
    pub fn problem(&self, taken: &[String]) -> Option<String> {
        let name = self.name.trim();
        if let Some(problem) = name_problem(name, taken) {
            return Some(problem);
        }
        match self.kind {
            Kind::Stdio => {
                let command = self.command.trim();
                if command.is_empty() {
                    return Some("Enter the command that runs the server.".to_owned());
                }
                if command.contains('/') && !(command.starts_with('/') || command.starts_with("~/"))
                {
                    return Some(
                        "Give the command as a name on PATH, an absolute path or a path starting \
                         with ~/."
                            .to_owned(),
                    );
                }
                if let Some(key) = duplicate(&self.env) {
                    return Some(format!("{key} is set twice."));
                }
                if let Some((bad, _)) = self
                    .env
                    .iter()
                    .find(|(key, _)| key.contains('=') || key.contains('\0'))
                {
                    return Some(format!(
                        "{} is not an environment variable name.",
                        bad.trim()
                    ));
                }
                if let Some(bad) = self
                    .secrets
                    .iter()
                    .find(|secret| SecretRef::from_str(secret).is_err())
                {
                    return Some(format!(
                        "{bad} is not a secret name: NAME or set/NAME, NAME in capitals, digits \
                         and underscores."
                    ));
                }
                let mut seen = self.secrets.clone();
                seen.sort();
                seen.dedup();
                if seen.len() < self.secrets.len() {
                    return Some("A secret is listed twice.".to_owned());
                }
            }
            Kind::Http | Kind::Sse => {
                let url = self.url.trim();
                if url.is_empty() {
                    return Some("Enter the server’s URL.".to_owned());
                }
                let lower = url.to_lowercase();
                let rest = lower
                    .strip_prefix("https://")
                    .or_else(|| lower.strip_prefix("http://"));
                if !rest.is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/')) {
                    return Some("The URL must start with http:// or https://.".to_owned());
                }
                if let Some(key) = duplicate(&self.headers) {
                    return Some(format!("The {key} header is set twice."));
                }
                if let Some((bad, _)) = self.headers.iter().find(|(key, _)| {
                    let key = key.trim();
                    !key.is_empty() && !is_header_name(key)
                }) {
                    return Some(format!("{} is not a header name.", bad.trim()));
                }
            }
        }
        None
    }
}

/// What herder registers its own server as; no server of the user's may take it.
const RESERVED: &str = "herder";

/// Why `name` cannot name a server among `taken`: 1 to 64 ASCII letters, digits, `-` and `_`,
/// unique, and not `herder`.
fn name_problem(name: &str, taken: &[String]) -> Option<String> {
    if name.is_empty() {
        return Some("Enter a name.".to_owned());
    }
    if name.len() > 64
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Some("Names use letters, digits, - and _, at most 64.".to_owned());
    }
    if name == RESERVED {
        return Some("herder is the name of herder’s own server.".to_owned());
    }
    if taken.iter().any(|taken| taken == name) {
        return Some(format!("A server named {name} exists on this machine."));
    }
    None
}

/// `name` made into a valid server name: each other character becomes `-`, a scope's `@`
/// goes, and `herder` gets a suffix.
fn clean_name(name: &str) -> String {
    let trimmed = name.trim().trim_matches('@');
    let clean: String = trimmed
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(64)
        .collect();
    if clean.is_empty() {
        "server".to_owned()
    } else if clean == RESERVED {
        "herder-server".to_owned()
    } else {
        clean
    }
}

/// Whether `name` is an HTTP header name: printable ASCII without `:`.
fn is_header_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| (33..=126).contains(&byte) && byte != b':')
}

/// The program and its arguments, or the URL: what the row shows.
pub fn target(transport: &McpTransport) -> String {
    match transport {
        McpTransport::Stdio { command, args, .. } => std::iter::once(command.as_str())
            .chain(args.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" "),
        McpTransport::Http { url, .. } | McpTransport::Sse { url, .. } => url.clone(),
    }
}

/// `servers` added to `existing`: one of the same name takes its place, the others go last.
pub fn merge(
    servers: &[McpServerSettings],
    existing: &[McpServerSettings],
) -> Vec<McpServerSettings> {
    let mut merged = existing.to_vec();
    for server in servers {
        match merged.iter_mut().find(|old| old.name == server.name) {
            Some(old) => *old = server.clone(),
            None => merged.push(server.clone()),
        }
    }
    merged
}

/// The servers in `text`, the `mcpServers` JSON that MCP servers' READMEs and Claude Desktop's
/// config give: an object with `mcpServers` (or VS Code's `servers`) mapping each name to its
/// entry, that map alone, or one entry that `"name": {…}` wraps. An entry has a `command` with
/// `args` and `env`, or a `url` with `headers`; `type` picks `stdio`, `http` (also
/// `streamable-http`) or `sse`, and a `url` alone is HTTP. Names are cleaned into ones the
/// machines take; `disabled: true` adds the server turned off.
pub fn parse_import(text: &str) -> Result<Vec<McpServerSettings>, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("Paste the JSON of one or more servers.".to_owned());
    }
    let root: Value = match serde_json::from_str(trimmed) {
        Ok(root) => root,
        // A README often shows the entry without its braces: `"name": { … }`.
        Err(_) => serde_json::from_str(&format!("{{{trimmed}}}"))
            .map_err(|_| "This isn’t JSON. Paste the snippet with its braces.".to_owned())?,
    };
    let Value::Object(object) = root else {
        return Err("Expected a JSON object with mcpServers.".to_owned());
    };
    let map = match object.get("mcpServers").or_else(|| object.get("servers")) {
        Some(Value::Object(map)) => map.clone(),
        _ => object,
    };
    if map.is_empty() {
        return Err("The JSON lists no servers.".to_owned());
    }
    if map.get("command").is_some_and(Value::is_string)
        || map.get("url").is_some_and(Value::is_string)
    {
        return Err("Give the server a name: {\"mcpServers\": {\"name\": {…}}}.".to_owned());
    }
    let mut names: Vec<&String> = map.keys().collect();
    names.sort();
    let mut servers: Vec<McpServerSettings> = Vec::new();
    for name in names {
        let Some(Value::Object(entry)) = map.get(name) else {
            return Err(format!("{name} is not a server entry."));
        };
        let base = clean_name(name);
        let mut clean = base.clone();
        let mut n = 2;
        while servers.iter().any(|server| server.name == clean) {
            clean = format!("{base}-{n}");
            n += 1;
        }
        servers.push(import_server(clean, entry)?);
    }
    Ok(servers)
}

fn import_server(
    name: String,
    entry: &serde_json::Map<String, Value>,
) -> Result<McpServerSettings, String> {
    let text = |key: &str| entry.get(key).and_then(Value::as_str);
    let kind_named = text("type")
        .or_else(|| text("transport"))
        .map(str::to_lowercase);
    let command = text("command");
    let url = text("url").or_else(|| text("serverUrl"));
    let kind = match kind_named.as_deref() {
        Some("stdio") => Kind::Stdio,
        Some("http" | "streamable-http" | "streamablehttp" | "streamable_http") => Kind::Http,
        Some("sse") => Kind::Sse,
        None if command.is_some() => Kind::Stdio,
        None if url.is_some() => Kind::Http,
        None => return Err(format!("{name} has no command or url.")),
        Some(other) => {
            return Err(format!(
                "{name} has type {other}; herder takes stdio, http and sse."
            ));
        }
    };
    let transport = match kind {
        Kind::Stdio => {
            let command = command
                .filter(|command| !command.is_empty())
                .ok_or_else(|| format!("{name} has no command."))?;
            McpTransport::Stdio {
                command: command.to_owned(),
                args: strings(entry.get("args"), &name, "args")?,
                env: table(entry.get("env"), &name, "env")?,
                secrets: Vec::new(),
            }
        }
        Kind::Http | Kind::Sse => {
            let url = url
                .filter(|url| !url.is_empty())
                .ok_or_else(|| format!("{name} has no url."))?
                .to_owned();
            let headers = table(entry.get("headers"), &name, "headers")?;
            if kind == Kind::Http {
                McpTransport::Http { url, headers }
            } else {
                McpTransport::Sse { url, headers }
            }
        }
    };
    Ok(McpServerSettings {
        enabled: entry.get("disabled").and_then(Value::as_bool) != Some(true),
        name,
        project: None,
        transport,
    })
}

/// A JSON string or number as text.
fn scalar(value: &Value, name: &str, field: &str) -> Result<String, String> {
    match value {
        Value::String(text) => Ok(text.clone()),
        Value::Number(number) => Ok(number.to_string()),
        _ => Err(format!("{name}’s {field} holds something other than text.")),
    }
}

fn strings(value: Option<&Value>, name: &str, field: &str) -> Result<Vec<String>, String> {
    match value {
        None => Ok(Vec::new()),
        Some(Value::Array(list)) => list.iter().map(|item| scalar(item, name, field)).collect(),
        Some(_) => Err(format!("{name}’s {field} is not a list.")),
    }
}

fn table(
    value: Option<&Value>,
    name: &str,
    field: &str,
) -> Result<HashMap<String, String>, String> {
    match value {
        None => Ok(HashMap::new()),
        Some(Value::Object(map)) => map
            .iter()
            .map(|(key, item)| Ok((key.clone(), scalar(item, name, field)?)))
            .collect(),
        Some(_) => Err(format!("{name}’s {field} is not an object.")),
    }
}

/// The machines that run sessions and so take MCP servers: a hub runs none.
fn editable(machines: &[Machine]) -> Vec<Machine> {
    machines
        .iter()
        .filter(|m| {
            m.hosts.is_empty()
                && m.role == Some(Role::Owner)
                && m.connection == ConnectionState::Connected
        })
        .cloned()
        .collect()
}

/// Gets the machines that refused a change, with why.
type Refusals = Box<dyn FnOnce(Vec<(HostId, String)>)>;
/// What runs after each change of a form, set once the form's dialog has its button.
type Later = Rc<RefCell<Option<Rc<dyn Fn()>>>>;
/// Adds a key and value line to an editor.
type AddLine = Rc<dyn Fn(&str, &str)>;

/// A machine's MCP servers as it last said them.
#[derive(Clone, Debug, PartialEq)]
pub enum Load {
    Asking,
    Loaded(Vec<McpServerSettings>),
    Failed(String),
}

/// Every machine's MCP servers as they last said, and each change sent to them. Cheap to
/// clone.
#[derive(Clone, Default)]
pub struct McpServers {
    state: Rc<RefCell<McpState>>,
}

#[derive(Default)]
struct McpState {
    sender: Option<Sender>,
    lists: HashMap<HostId, Load>,
    errors: HashMap<HostId, String>,
    /// Called when a list or an error changed, to redraw.
    changed: Option<Rc<dyn Fn()>>,
}

/// The servers `answer` holds, a `settings` one.
fn servers_of(answer: Result<CommandResult, String>) -> Result<DaemonSettings, String> {
    match answer {
        Ok(CommandResult::Settings { settings, .. }) => Ok(*settings),
        Ok(_) => Err("the machine did not send its settings".to_owned()),
        Err(err) => Err(err),
    }
}

impl McpServers {
    pub fn set_sender(&self, sender: Sender) {
        self.state.borrow_mut().sender = Some(sender);
    }

    pub fn set_changed(&self, changed: Rc<dyn Fn()>) {
        self.state.borrow_mut().changed = Some(changed);
    }

    fn changed(&self) {
        let changed = self.state.borrow().changed.clone();
        if let Some(changed) = changed {
            changed();
        }
    }

    pub fn load(&self, host_id: &HostId) -> Option<Load> {
        self.state.borrow().lists.get(host_id).cloned()
    }

    fn servers(&self, host_id: &HostId) -> Option<Vec<McpServerSettings>> {
        match self.load(host_id) {
            Some(Load::Loaded(servers)) => Some(servers),
            _ => None,
        }
    }

    /// Asks `host_id` for its servers.
    pub fn reload(&self, host_id: &HostId) {
        let Some(sender) = self.state.borrow().sender.clone() else {
            return;
        };
        self.state
            .borrow_mut()
            .lists
            .entry(host_id.clone())
            .or_insert(Load::Asking);
        let this = self.clone();
        let host_id = host_id.clone();
        glib::spawn_future_local(async move {
            let load = match servers_of(sender(host_id.clone(), CommandBody::GetSettings).await) {
                Ok(settings) => Load::Loaded(settings.mcp_servers),
                Err(err) => Load::Failed(err),
            };
            this.state.borrow_mut().lists.insert(host_id, load);
            this.changed();
        });
    }

    /// Changes the servers on `host_id` from what it has now; `done` gets how it went.
    fn change(
        &self,
        host_id: &HostId,
        body: impl FnOnce(Vec<McpServerSettings>) -> Vec<McpServerSettings> + 'static,
        done: impl FnOnce(Result<(), String>) + 'static,
    ) {
        let Some(sender) = self.state.borrow().sender.clone() else {
            return;
        };
        let this = self.clone();
        let host_id = host_id.clone();
        glib::spawn_future_local(async move {
            let result = async {
                let mut settings =
                    servers_of(sender(host_id.clone(), CommandBody::GetSettings).await)?;
                settings.mcp_servers = body(settings.mcp_servers);
                let saved = servers_of(
                    sender(
                        host_id.clone(),
                        CommandBody::SetSettings {
                            settings: Box::new(settings),
                        },
                    )
                    .await,
                )?;
                Ok::<_, String>(saved.mcp_servers)
            }
            .await;
            let outcome = match result {
                Ok(servers) => {
                    this.state
                        .borrow_mut()
                        .lists
                        .insert(host_id.clone(), Load::Loaded(servers));
                    Ok(())
                }
                Err(err) => Err(err),
            };
            this.changed();
            done(outcome);
        });
    }

    /// Changes the servers on the page's machine, its error under the rows.
    fn change_here(
        &self,
        host_id: &HostId,
        body: impl FnOnce(Vec<McpServerSettings>) -> Vec<McpServerSettings> + 'static,
    ) {
        let this = self.clone();
        let host = host_id.clone();
        self.state.borrow_mut().errors.remove(host_id);
        self.change(host_id, body, move |result| {
            if let Err(err) = result {
                this.state.borrow_mut().errors.insert(host.clone(), err);
                this.reload(&host);
            }
        });
    }

    /// Adds `servers` on each of `hosts` in turn, each replacing one of its name there;
    /// `done` gets the machines that refused, with why.
    fn add(
        &self,
        servers: Vec<McpServerSettings>,
        mut hosts: Vec<HostId>,
        mut failures: Vec<(HostId, String)>,
        done: Refusals,
    ) {
        if hosts.is_empty() {
            done(failures);
            return;
        }
        let host = hosts.remove(0);
        let this = self.clone();
        let adding = servers.clone();
        self.change(
            &host.clone(),
            move |existing| merge(&adding, &existing),
            move |result| {
                if let Err(err) = result {
                    failures.push((host, err));
                }
                this.add(servers, hosts, failures, done);
            },
        );
    }

    /// The machine page's MCP servers section: its rows, and its header's Paste JSON and
    /// Add for an owner of a connected machine.
    // screen: mcp-servers
    pub fn section(&self, machine: &Machine, machines: &[Machine]) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::builder()
            .title("MCP servers")
            .build();
        let owner = machine.role == Some(Role::Owner);
        let connected = machine.connection == ConnectionState::Connected;
        if owner && connected {
            let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            for (label, icon, import) in [
                ("Paste JSON", "edit-paste-symbolic", true),
                ("Add", "list-add-symbolic", false),
            ] {
                let button = gtk::Button::builder()
                    .child(
                        &adw::ButtonContent::builder()
                            .label(label)
                            .icon_name(icon)
                            .build(),
                    )
                    .valign(gtk::Align::Center)
                    .build();
                button.add_css_class("flat");
                let this = self.clone();
                let host_id = machine.host_id.clone();
                let machines = machines.to_vec();
                button.connect_clicked(move |button| {
                    if import {
                        this.import(button, &machines, &host_id);
                    } else {
                        this.edit(button, &machines, None, &host_id);
                    }
                });
                buttons.append(&button);
            }
            group.set_header_suffix(Some(&buttons));
        }
        let note = |text: &str| {
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(text))
                .build();
            row.add_css_class("dim-label");
            row
        };
        if !owner {
            group.add(&note(
                "Only the machine’s owner can see and change its MCP servers.",
            ));
            return group;
        }
        match self.load(&machine.host_id) {
            None | Some(Load::Asking) if !connected => {
                group.add(&note(&format!("{} is not connected.", machine.name)));
            }
            None | Some(Load::Asking) => {
                let row = adw::ActionRow::builder().title("Asking…").build();
                row.add_suffix(&gtk::Spinner::builder().spinning(true).build());
                group.add(&row);
            }
            Some(Load::Failed(message)) => {
                let row = note(&message);
                row.add_css_class("error");
                group.add(&row);
            }
            Some(Load::Loaded(servers)) => {
                if servers.is_empty() {
                    group.add(&note("No MCP servers yet."));
                }
                for server in &servers {
                    group.add(&self.row(machine, machines, server, connected));
                }
            }
        }
        if let Some(error) = self.state.borrow().errors.get(&machine.host_id) {
            let row = note(error);
            row.add_css_class("error");
            group.add(&row);
        }
        group.set_description(Some(
            "Changes reach each session when its agent next starts; no restart needed.",
        ));
        group
    }

    fn row(
        &self,
        machine: &Machine,
        machines: &[Machine],
        server: &McpServerSettings,
        connected: bool,
    ) -> adw::ActionRow {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&server.name))
            .subtitle(glib::markup_escape_text(&target(&server.transport)))
            .activatable(connected)
            .build();
        row.add_css_class("mcp-server");
        if !server.enabled {
            row.add_css_class("dim-label");
        }
        let kind = gtk::Label::new(Some(Kind::of(&server.transport).title()));
        kind.add_css_class("chip");
        kind.set_valign(gtk::Align::Center);
        row.add_suffix(&kind);
        if let Some(project) = &server.project {
            let name = machine
                .projects
                .iter()
                .find(|p| &p.project_id == project)
                .map_or(project.to_string(), |p| p.name.clone());
            let chip = gtk::Label::new(Some(&name));
            chip.add_css_class("chip");
            chip.set_valign(gtk::Align::Center);
            row.add_suffix(&chip);
        }
        if !server.enabled {
            let off = gtk::Label::new(Some("Off"));
            off.add_css_class("dim-label");
            row.add_suffix(&off);
        }
        row.add_suffix(&self.menu(machine, machines, server, connected));
        let switch = gtk::Switch::builder()
            .active(server.enabled)
            .valign(gtk::Align::Center)
            .sensitive(connected)
            .tooltip_text(format!("{} enabled", server.name))
            .build();
        let this = self.clone();
        let host_id = machine.host_id.clone();
        let name = server.name.clone();
        switch.connect_state_set(move |_, on| {
            let name = name.clone();
            this.change_here(&host_id, move |servers| {
                servers
                    .into_iter()
                    .map(|mut server| {
                        if server.name == name {
                            server.enabled = on;
                        }
                        server
                    })
                    .collect()
            });
            glib::Propagation::Proceed
        });
        row.add_suffix(&switch);
        let this = self.clone();
        let host_id = machine.host_id.clone();
        let machines = machines.to_vec();
        let editing = server.clone();
        row.connect_activated(move |row| {
            this.edit(row, &machines, Some(editing.clone()), &host_id);
        });
        row
    }

    /// The row's menu: Edit…, Copy to Machine, Remove….
    fn menu(
        &self,
        machine: &Machine,
        machines: &[Machine],
        server: &McpServerSettings,
        connected: bool,
    ) -> gtk::MenuButton {
        let items = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let popover = gtk::Popover::builder().child(&items).build();
        let button = gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .popover(&popover)
            .valign(gtk::Align::Center)
            .sensitive(connected)
            .tooltip_text(format!("{} actions", server.name))
            .build();
        button.add_css_class("flat");
        let item = |label: &str| {
            let item = gtk::Button::builder().label(label).build();
            item.add_css_class("flat");
            if let Some(child) = item.child().and_downcast::<gtk::Label>() {
                child.set_xalign(0.0);
            }
            items.append(&item);
            item
        };
        let this = self.clone();
        let host_id = machine.host_id.clone();
        let all = machines.to_vec();
        let editing = server.clone();
        let (pop, anchor) = (popover.clone(), button.clone());
        item("Edit…").connect_clicked(move |_| {
            pop.popdown();
            this.edit(&anchor, &all, Some(editing.clone()), &host_id);
        });
        let others: Vec<Machine> = editable(machines)
            .into_iter()
            .filter(|m| m.host_id != machine.host_id)
            .collect();
        let mut targets: Vec<(String, Vec<Machine>)> = others
            .iter()
            .map(|m| (format!("Copy to {}", m.name), vec![m.clone()]))
            .collect();
        if others.len() > 1 {
            targets.push(("Copy to all other machines".to_owned(), others.clone()));
        }
        for (label, to) in targets {
            let this = self.clone();
            let source = machine.name.clone();
            let (pop, anchor, server) = (popover.clone(), button.clone(), server.clone());
            item(&label).connect_clicked(move |_| {
                pop.popdown();
                this.copy(&anchor, &source, &server, &to);
            });
        }
        let this = self.clone();
        let host_id = machine.host_id.clone();
        let machine_name = machine.name.clone();
        let (pop, anchor, removed) = (popover.clone(), button.clone(), server.clone());
        let remove = item(&format!("Remove from {machine_name}…"));
        remove.add_css_class("destructive-action");
        remove.connect_clicked(move |_| {
            pop.popdown();
            let lost = match removed.transport {
                McpTransport::Stdio { .. } => {
                    "Its command, arguments, environment and secret names are deleted."
                }
                McpTransport::Http { .. } | McpTransport::Sse { .. } => {
                    "Its URL and headers are deleted."
                }
            };
            let destructive = DestructiveAction {
                verb: "Remove".to_owned(),
                object: "MCP server".to_owned(),
                identity: removed.name.clone(),
                detail: String::new(),
                scope: Scope::Machine(machine_name.clone()),
                preposition: "from".to_owned(),
                consequences: vec![
                    "Sessions there stop getting it the next time their agent starts.".to_owned(),
                ],
                recovery: None,
                irreversible: Some(format!(
                    "{lost} To use it there again, you have to add it again."
                )),
            };
            let (this, host_id, name) = (this.clone(), host_id.clone(), removed.name.clone());
            confirm_destructive(&anchor, &destructive, move || {
                let name = name.clone();
                this.change_here(&host_id, move |servers| {
                    servers.into_iter().filter(|s| s.name != name).collect()
                });
            });
        });
        button
    }

    /// Copies `server` from `source` to `machines`, saying how it went in a toast; asks first
    /// when one of them has a server of its name, which the copy replaces.
    fn copy(
        &self,
        anchor: &impl IsA<gtk::Widget>,
        source: &str,
        server: &McpServerSettings,
        machines: &[Machine],
    ) {
        let taken: Vec<String> = machines
            .iter()
            .filter(|m| {
                self.servers(&m.host_id)
                    .is_some_and(|servers| servers.iter().any(|s| s.name == server.name))
            })
            .map(|m| m.name.clone())
            .collect();
        if taken.is_empty() {
            self.copy_now(anchor, server, machines);
            return;
        }
        let destructive = DestructiveAction {
            verb: "Replace".to_owned(),
            object: "MCP server".to_owned(),
            identity: server.name.clone(),
            detail: String::new(),
            scope: Scope::Machine(join_names(&taken)),
            preposition: "on".to_owned(),
            consequences: vec![format!(
                "Its settings there are overwritten with {source}'s."
            )],
            recovery: None,
            irreversible: Some(
                "Its old settings there are gone. To use them again, you have to enter them again."
                    .to_owned(),
            ),
        };
        let (this, anchor, server, machines) = (
            self.clone(),
            anchor.clone().upcast::<gtk::Widget>(),
            server.clone(),
            machines.to_vec(),
        );
        confirm_destructive(&anchor.clone(), &destructive, move || {
            this.copy_now(&anchor, &server, &machines);
        });
    }

    fn copy_now(
        &self,
        anchor: &impl IsA<gtk::Widget>,
        server: &McpServerSettings,
        machines: &[Machine],
    ) {
        let names = machines
            .iter()
            .map(|m| m.name.clone())
            .collect::<Vec<_>>()
            .join(", ");
        let all = machines.to_vec();
        let name = server.name.clone();
        let anchor = anchor.clone().upcast::<gtk::Widget>();
        self.add(
            vec![server.clone()],
            machines.iter().map(|m| m.host_id.clone()).collect(),
            Vec::new(),
            Box::new(move |failures| {
                let text = match failures.first() {
                    Some((host, why)) => {
                        let on = all
                            .iter()
                            .find(|m| &m.host_id == host)
                            .map_or(host.to_string(), |m| m.name.clone());
                        format!("Could not copy {name} to {on}: {why}")
                    }
                    None => format!("Copied {name} to {names}"),
                };
                toast(&anchor, &text);
            }),
        );
    }

    /// Adds a server to some of the machines, or edits `editing` on `host_id`.
    fn edit(
        &self,
        anchor: &impl IsA<gtk::Widget>,
        machines: &[Machine],
        editing: Option<McpServerSettings>,
        host_id: &HostId,
    ) {
        let targets = editable(machines);
        for target in &targets {
            if self.servers(&target.host_id).is_none() {
                self.reload(&target.host_id);
            }
        }
        let machine_name = machines
            .iter()
            .find(|m| &m.host_id == host_id)
            .map(|m| m.name.clone())
            .unwrap_or_default();
        let draft = Rc::new(RefCell::new(
            editing.as_ref().map(Draft::of).unwrap_or_default(),
        ));
        let picked = Rc::new(RefCell::new(vec![host_id.clone()]));
        let form = Form::new(&draft, &projects(&targets, &picked.borrow()));
        let page = adw::PreferencesPage::new();
        for group in &form.groups {
            page.add(group);
        }
        let save = gtk::Button::builder().label("Add server").build();
        save.add_css_class("suggested-action");
        let status = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .visible(false)
            .build();
        let machines_group = adw::PreferencesGroup::builder().title("Machines").build();
        if editing.is_none() {
            for target in &targets {
                let check = gtk::CheckButton::builder()
                    .active(&target.host_id == host_id)
                    .build();
                let row = adw::ActionRow::builder()
                    .title(glib::markup_escape_text(&target.name))
                    .activatable_widget(&check)
                    .build();
                row.add_prefix(&check);
                let picked = Rc::clone(&picked);
                let id = target.host_id.clone();
                let refresh = form.refresh.clone();
                check.connect_toggled(move |check| {
                    let mut picked = picked.borrow_mut();
                    picked.retain(|h| h != &id);
                    if check.is_active() {
                        picked.push(id.clone());
                    }
                    drop(picked);
                    if let Some(refresh) = refresh.borrow().as_ref() {
                        refresh();
                    }
                });
                machines_group.add(&row);
            }
            page.add(&machines_group);
        }
        let notes = adw::PreferencesGroup::builder()
            .description(
                "Values go to the machine’s daemon.toml as given; keep tokens in Hub secrets.",
            )
            .build();
        notes.add(&status);
        page.add(&notes);

        let title = match &editing {
            None => "Add MCP Server".to_owned(),
            Some(server) => format!("Edit {}", server.name),
        };
        let header = adw::HeaderBar::builder()
            .title_widget(
                &adw::WindowTitle::builder()
                    .title(&title)
                    .subtitle(if editing.is_some() {
                        machine_name.clone()
                    } else {
                        "Every session on the machines gets it".to_owned()
                    })
                    .build(),
            )
            .build();
        header.pack_end(&save);
        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.set_content(Some(&page));
        let dialog = adw::Dialog::builder()
            .child(&view)
            .content_width(560)
            .content_height(640)
            .build();

        // What the form says and allows, as it changes.
        let refresh: Rc<dyn Fn()> = {
            let (this, draft, picked, save, status) = (
                self.clone(),
                Rc::clone(&draft),
                Rc::clone(&picked),
                save.clone(),
                status.clone(),
            );
            let (editing, host_id, targets) = (editing.clone(), host_id.clone(), targets.clone());
            Rc::new(move || {
                let draft = draft.borrow();
                let picked = picked.borrow();
                let taken: Vec<String> = match &editing {
                    Some(editing) => this
                        .servers(&host_id)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|s| s.name)
                        .filter(|name| name != &editing.name)
                        .collect(),
                    None => Vec::new(),
                };
                let problem = if editing.is_none() && picked.is_empty() {
                    Some("Pick at least one machine.".to_owned())
                } else {
                    draft.problem(&taken)
                };
                save.set_sensitive(problem.is_none());
                let name = draft.server().name;
                let replacing: Vec<String> = if editing.is_none() {
                    targets
                        .iter()
                        .filter(|m| picked.contains(&m.host_id))
                        .filter(|m| {
                            this.servers(&m.host_id)
                                .is_some_and(|servers| servers.iter().any(|s| s.name == name))
                        })
                        .map(|m| m.name.clone())
                        .collect()
                } else {
                    Vec::new()
                };
                save.set_label(&match (&editing, picked.len()) {
                    (Some(_), _) => "Save".to_owned(),
                    (None, 1) if !replacing.is_empty() => "Replace server".to_owned(),
                    (None, _) if !replacing.is_empty() => "Add and replace".to_owned(),
                    (None, n) if n > 1 => format!("Add to {n} Machines"),
                    (None, _) => "Add server".to_owned(),
                });
                match problem {
                    Some(problem) if !draft.name.is_empty() || editing.is_some() => {
                        show(&status, &problem, true);
                    }
                    _ if !replacing.is_empty() => show(
                        &status,
                        &format!(
                            "Replaces {name} on {}: its settings there are overwritten.",
                            join_names(&replacing)
                        ),
                        false,
                    ),
                    _ => status.set_visible(false),
                }
            })
        };
        *form.refresh.borrow_mut() = Some(Rc::clone(&refresh));
        refresh();

        let this = self.clone();
        let host_id = host_id.clone();
        let closing = dialog.clone();
        save.connect_clicked(move |save| {
            let server = draft.borrow().server();
            save.set_sensitive(false);
            let (closing, status, save) = (closing.clone(), status.clone(), save.clone());
            match &editing {
                Some(editing) => {
                    let old = editing.name.clone();
                    this.change(
                        &host_id,
                        move |mut current| {
                            match current.iter_mut().find(|s| s.name == old) {
                                Some(slot) => *slot = server,
                                None => current.push(server),
                            }
                            current
                        },
                        move |result| match result {
                            Ok(()) => {
                                closing.close();
                            }
                            Err(err) => {
                                show(&status, &err, true);
                                save.set_sensitive(true);
                            }
                        },
                    );
                }
                None => {
                    let order: Vec<HostId> = targets
                        .iter()
                        .filter(|m| picked.borrow().contains(&m.host_id))
                        .map(|m| m.host_id.clone())
                        .collect();
                    let (picked, targets) = (Rc::clone(&picked), targets.clone());
                    this.add(
                        vec![server],
                        order,
                        Vec::new(),
                        Box::new(move |failures| {
                            if failures.is_empty() {
                                closing.close();
                                return;
                            }
                            // The machines that took it are done: only the others stay
                            // picked, to try again.
                            *picked.borrow_mut() =
                                failures.iter().map(|(h, _)| h.clone()).collect();
                            let said: Vec<String> = failures
                                .iter()
                                .map(|(host, why)| {
                                    let name = targets
                                        .iter()
                                        .find(|m| &m.host_id == host)
                                        .map_or(host.to_string(), |m| m.name.clone());
                                    format!("{name}: {why}")
                                })
                                .collect();
                            show(&status, &said.join("\n"), true);
                            save.set_sensitive(true);
                        }),
                    );
                }
            }
        });
        dialog.present(Some(anchor));
    }

    /// Imports the servers of a JSON snippet onto some of the machines.
    fn import(&self, anchor: &impl IsA<gtk::Widget>, machines: &[Machine], host_id: &HostId) {
        let targets = editable(machines);
        for target in &targets {
            if self.servers(&target.host_id).is_none() {
                self.reload(&target.host_id);
            }
        }
        let picked = Rc::new(RefCell::new(vec![host_id.clone()]));
        let text = gtk::TextView::builder()
            .monospace(true)
            .wrap_mode(gtk::WrapMode::WordChar)
            .top_margin(8)
            .bottom_margin(8)
            .left_margin(8)
            .right_margin(8)
            .build();
        text.add_css_class("card");
        text.set_size_request(-1, 160);
        let json = adw::PreferencesGroup::builder().title("JSON").build();
        let paste = gtk::Button::builder()
            .child(
                &adw::ButtonContent::builder()
                    .label("Paste from clipboard")
                    .icon_name("edit-paste-symbolic")
                    .build(),
            )
            .build();
        paste.add_css_class("flat");
        json.set_header_suffix(Some(&paste));
        json.add(&text);
        let message = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .visible(false)
            .build();
        json.add(&message);
        let preview = adw::PreferencesGroup::new();
        preview.set_visible(false);
        let machines_group = adw::PreferencesGroup::builder().title("Machines").build();
        let save = gtk::Button::builder()
            .label("Import")
            .sensitive(false)
            .build();
        save.add_css_class("suggested-action");
        let preview_rows: Rc<RefCell<Vec<adw::ActionRow>>> = Rc::default();
        let refresh: Rc<dyn Fn()> = {
            let (this, text, message, preview, save, picked, targets, preview_rows) = (
                self.clone(),
                text.clone(),
                message.clone(),
                preview.clone(),
                save.clone(),
                Rc::clone(&picked),
                targets.clone(),
                Rc::clone(&preview_rows),
            );
            Rc::new(move || {
                let buffer = text.buffer();
                let typed = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
                for row in preview_rows.borrow_mut().drain(..) {
                    preview.remove(&row);
                }
                preview.set_visible(false);
                let parsed = parse_import(&typed);
                match (&parsed, typed.is_empty()) {
                    (_, true) => message.set_visible(false),
                    (Err(err), false) => show(&message, err, true),
                    (Ok(servers), false) => {
                        message.set_visible(false);
                        preview.set_title(&if servers.len() == 1 {
                            "1 server".to_owned()
                        } else {
                            format!("{} servers", servers.len())
                        });
                        for server in servers {
                            let row = adw::ActionRow::builder()
                                .title(glib::markup_escape_text(&server.name))
                                .subtitle(glib::markup_escape_text(&target(&server.transport)))
                                .build();
                            let kind = gtk::Label::new(Some(Kind::of(&server.transport).title()));
                            kind.add_css_class("chip");
                            kind.set_valign(gtk::Align::Center);
                            row.add_suffix(&kind);
                            let on: Vec<String> = targets
                                .iter()
                                .filter(|m| picked.borrow().contains(&m.host_id))
                                .filter(|m| {
                                    this.servers(&m.host_id).is_some_and(|servers| {
                                        servers.iter().any(|s| s.name == server.name)
                                    })
                                })
                                .map(|m| m.name.clone())
                                .collect();
                            if !on.is_empty() {
                                let replaces = gtk::Label::new(Some(&format!(
                                    "Replaces on {}",
                                    on.join(", ")
                                )));
                                replaces.add_css_class("warning");
                                row.add_suffix(&replaces);
                            }
                            preview.add(&row);
                            preview_rows.borrow_mut().push(row);
                        }
                        preview.set_visible(true);
                    }
                }
                let count = parsed.map(|servers| servers.len()).unwrap_or(0);
                save.set_label(&match count {
                    0 => "Import".to_owned(),
                    1 => "Import 1 Server".to_owned(),
                    n => format!("Import {n} Servers"),
                });
                save.set_sensitive(count > 0 && !picked.borrow().is_empty());
            })
        };
        for target in &targets {
            let check = gtk::CheckButton::builder()
                .active(&target.host_id == host_id)
                .build();
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(&target.name))
                .activatable_widget(&check)
                .build();
            row.add_prefix(&check);
            let (picked, id, refresh) = (
                Rc::clone(&picked),
                target.host_id.clone(),
                Rc::clone(&refresh),
            );
            check.connect_toggled(move |check| {
                picked.borrow_mut().retain(|h| h != &id);
                if check.is_active() {
                    picked.borrow_mut().push(id.clone());
                }
                refresh();
            });
            machines_group.add(&row);
        }
        {
            let refresh = Rc::clone(&refresh);
            text.buffer().connect_changed(move |_| refresh());
        }
        let buffer = text.buffer();
        paste.connect_clicked(move |paste| {
            let buffer = buffer.clone();
            paste
                .clipboard()
                .read_text_async(gtk::gio::Cancellable::NONE, move |read| {
                    if let Ok(Some(pasted)) = read {
                        buffer.set_text(&pasted);
                    }
                });
        });
        let page = adw::PreferencesPage::new();
        page.add(&json);
        page.add(&preview);
        page.add(&machines_group);
        let error = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .visible(false)
            .build();
        let notes = adw::PreferencesGroup::builder()
            .description("Entries with a url are HTTP unless their type says sse.")
            .build();
        notes.add(&error);
        page.add(&notes);
        let header = adw::HeaderBar::builder()
            .title_widget(
                &adw::WindowTitle::builder()
                    .title("Import MCP Servers")
                    .subtitle("From a README or Claude Desktop’s config")
                    .build(),
            )
            .build();
        header.pack_end(&save);
        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.set_content(Some(&page));
        let dialog = adw::Dialog::builder()
            .child(&view)
            .content_width(560)
            .content_height(640)
            .build();
        let this = self.clone();
        let closing = dialog.clone();
        save.connect_clicked(move |save| {
            let buffer = text.buffer();
            let typed = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
            let Ok(servers) = parse_import(&typed) else {
                return;
            };
            save.set_sensitive(false);
            let order: Vec<HostId> = targets
                .iter()
                .filter(|m| picked.borrow().contains(&m.host_id))
                .map(|m| m.host_id.clone())
                .collect();
            let (closing, error, save, picked, targets) = (
                closing.clone(),
                error.clone(),
                save.clone(),
                Rc::clone(&picked),
                targets.clone(),
            );
            this.add(
                servers,
                order,
                Vec::new(),
                Box::new(move |failures| {
                    if failures.is_empty() {
                        closing.close();
                        return;
                    }
                    *picked.borrow_mut() = failures.iter().map(|(h, _)| h.clone()).collect();
                    let said: Vec<String> = failures
                        .iter()
                        .map(|(host, why)| {
                            let name = targets
                                .iter()
                                .find(|m| &m.host_id == host)
                                .map_or(host.to_string(), |m| m.name.clone());
                            format!("{name}: {why}")
                        })
                        .collect();
                    show(&error, &said.join("\n"), true);
                    save.set_sensitive(true);
                }),
            );
        });
        dialog.present(Some(anchor));
    }
}

/// The projects of the machines picked, by name.
fn projects(machines: &[Machine], picked: &[HostId]) -> Vec<herder_protocol::Project> {
    let mut projects: Vec<herder_protocol::Project> = Vec::new();
    for machine in machines.iter().filter(|m| picked.contains(&m.host_id)) {
        for project in &machine.projects {
            if !projects.iter().any(|p| p.project_id == project.project_id) {
                projects.push(project.clone());
            }
        }
    }
    projects.sort_by_key(|p| p.name.to_lowercase());
    projects
}

/// Shows `text` in `label`, red when it is an error.
pub fn show(label: &gtk::Label, text: &str, error: bool) {
    label.set_label(text);
    label.set_visible(true);
    if error {
        label.add_css_class("error");
        label.remove_css_class("warning");
    } else {
        label.remove_css_class("error");
        label.add_css_class("warning");
    }
}

/// Shows `text` in a toast over the window `anchor` is in.
fn toast(anchor: &gtk::Widget, text: &str) {
    let overlay = anchor
        .ancestor(adw::ToastOverlay::static_type())
        .and_downcast::<adw::ToastOverlay>();
    match overlay {
        Some(overlay) => overlay.add_toast(adw::Toast::new(text)),
        None => glib::g_message!("herder", "{text}"),
    }
}

/// An MCP server's fields: its name, transport and the transport's own, its project, and
/// whether it is on.
struct Form {
    groups: Vec<adw::PreferencesGroup>,
    /// What runs after each change, set once the dialog has its button.
    refresh: Later,
}

impl Form {
    fn new(draft: &Rc<RefCell<Draft>>, projects: &[herder_protocol::Project]) -> Self {
        let refresh: Later = Rc::default();
        let changed = {
            let refresh = Rc::clone(&refresh);
            move || {
                let refresh = refresh.borrow().clone();
                if let Some(refresh) = refresh {
                    refresh();
                }
            }
        };
        let start = draft.borrow().clone();
        let entry = |title: &str, text: &str, set: fn(&mut Draft, String)| {
            let row = adw::EntryRow::builder().title(title).text(text).build();
            let (draft, changed) = (Rc::clone(draft), changed.clone());
            row.connect_changed(move |row| {
                set(&mut draft.borrow_mut(), row.text().to_string());
                changed();
            });
            row
        };

        let main = adw::PreferencesGroup::new();
        let name = entry("Name", &start.name, |d, v| d.name = v);
        name.add_css_class("mono");
        main.add(&name);
        let kinds = gtk::StringList::new(&[
            "stdio · Runs a program",
            "HTTP · Streamable HTTP",
            "SSE · Older HTTP + events",
        ]);
        let transport = adw::ComboRow::builder()
            .title("Transport")
            .model(&kinds)
            .selected(Kind::ALL.iter().position(|k| *k == start.kind).unwrap_or(0) as u32)
            .build();
        main.add(&transport);

        let stdio = adw::PreferencesGroup::new();
        stdio.add(&entry("Command", &start.command, |d, v| d.command = v));
        let args = gtk::TextView::builder()
            .monospace(true)
            .top_margin(8)
            .bottom_margin(8)
            .left_margin(8)
            .right_margin(8)
            .build();
        args.buffer().set_text(&start.args);
        args.add_css_class("card");
        args.set_size_request(-1, 64);
        {
            let (draft, changed) = (Rc::clone(draft), changed.clone());
            args.buffer().connect_changed(move |buffer| {
                draft.borrow_mut().args = buffer
                    .text(&buffer.start_iter(), &buffer.end_iter(), false)
                    .to_string();
                changed();
            });
        }
        let args_group = adw::PreferencesGroup::builder()
            .title("Arguments, one per line")
            .build();
        args_group.add(&args);
        let env = pairs_editor(
            "Environment",
            "NAME",
            "value",
            false,
            &start.env,
            Rc::clone(draft),
            |d| &mut d.env,
            Rc::new(changed.clone()),
        );
        let secrets = secrets_editor(&start.secrets, Rc::clone(draft), Rc::new(changed.clone()));

        let http = adw::PreferencesGroup::new();
        http.add(&entry("URL", &start.url, |d, v| d.url = v));
        let headers = pairs_editor(
            "Headers",
            "Authorization",
            "Bearer …",
            true,
            &start.headers,
            Rc::clone(draft),
            |d| &mut d.headers,
            Rc::new(changed.clone()),
        );

        let rest = adw::PreferencesGroup::new();
        let mut names = vec!["Every session".to_owned()];
        let mut ids: Vec<Option<ProjectId>> = vec![None];
        for project in projects {
            names.push(project.name.clone());
            ids.push(Some(project.project_id.clone()));
        }
        if let Some(project) = &start.project
            && !ids.contains(&Some(project.clone()))
        {
            names.push(project.to_string());
            ids.push(Some(project.clone()));
        }
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let sessions = adw::ComboRow::builder()
            .title("Sessions")
            .model(&gtk::StringList::new(&names))
            .selected(ids.iter().position(|id| *id == start.project).unwrap_or(0) as u32)
            .build();
        {
            let (draft, changed) = (Rc::clone(draft), changed.clone());
            sessions.connect_selected_notify(move |row| {
                draft.borrow_mut().project = ids.get(row.selected() as usize).cloned().flatten();
                changed();
            });
        }
        rest.add(&sessions);
        let enabled = adw::SwitchRow::builder()
            .title("Enabled")
            .active(start.enabled)
            .build();
        {
            let (draft, changed) = (Rc::clone(draft), changed.clone());
            enabled.connect_active_notify(move |row| {
                draft.borrow_mut().enabled = row.is_active();
                changed();
            });
        }
        rest.add(&enabled);

        let stdio_groups = [
            stdio.clone(),
            args_group.clone(),
            env.clone(),
            secrets.clone(),
        ];
        let http_groups = [http.clone(), headers.clone()];
        let shows = {
            let (stdio_groups, http_groups) = (stdio_groups.clone(), http_groups.clone());
            move |kind: Kind| {
                for group in &stdio_groups {
                    group.set_visible(kind == Kind::Stdio);
                }
                for group in &http_groups {
                    group.set_visible(kind != Kind::Stdio);
                }
            }
        };
        shows(start.kind);
        {
            let (draft, changed) = (Rc::clone(draft), changed.clone());
            transport.connect_selected_notify(move |row| {
                let kind = Kind::ALL
                    .get(row.selected() as usize)
                    .copied()
                    .unwrap_or_default();
                draft.borrow_mut().kind = kind;
                shows(kind);
                changed();
            });
        }
        let mut groups = vec![main];
        groups.extend(stdio_groups);
        groups.extend(http_groups);
        groups.push(rest);
        Self { groups, refresh }
    }
}

/// Lines of a key and a value, to add and remove; `masked` hides the values.
#[allow(clippy::too_many_arguments)] // Each is one part of the editor; a struct would only rename them.
fn pairs_editor(
    title: &str,
    key_placeholder: &'static str,
    value_placeholder: &'static str,
    masked: bool,
    start: &[(String, String)],
    draft: Rc<RefCell<Draft>>,
    field: fn(&mut Draft) -> &mut Vec<(String, String)>,
    changed: Rc<dyn Fn()>,
) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder().title(title).build();
    let add = gtk::Button::builder()
        .icon_name("list-add-symbolic")
        .tooltip_text(format!("Add to {title}"))
        .valign(gtk::Align::Center)
        .build();
    add.add_css_class("flat");
    group.set_header_suffix(Some(&add));
    // Each line's row, in order, as the draft's pairs are.
    let rows: Rc<RefCell<Vec<adw::ActionRow>>> = Rc::default();
    field(&mut draft.borrow_mut()).clear();
    let add_line: AddLine = {
        let (group, rows) = (group.clone(), Rc::clone(&rows));
        Rc::new(move |key: &str, value: &str| {
            let key_entry = gtk::Entry::builder()
                .placeholder_text(key_placeholder)
                .text(key)
                .hexpand(true)
                .valign(gtk::Align::Center)
                .build();
            key_entry.add_css_class("mono");
            let value_entry: gtk::Widget = if masked {
                gtk::PasswordEntry::builder()
                    .placeholder_text(value_placeholder)
                    .text(value)
                    .show_peek_icon(true)
                    .hexpand(true)
                    .valign(gtk::Align::Center)
                    .build()
                    .upcast()
            } else {
                gtk::Entry::builder()
                    .placeholder_text(value_placeholder)
                    .text(value)
                    .hexpand(true)
                    .valign(gtk::Align::Center)
                    .build()
                    .upcast()
            };
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            line.append(&key_entry);
            line.append(&value_entry);
            let remove = gtk::Button::builder()
                .icon_name("list-remove-symbolic")
                .tooltip_text("Remove")
                .valign(gtk::Align::Center)
                .build();
            remove.add_css_class("flat");
            line.append(&remove);
            let row = adw::ActionRow::new();
            row.set_child(Some(&line));
            group.add(&row);
            rows.borrow_mut().push(row.clone());
            field(&mut draft.borrow_mut()).push((key.to_owned(), value.to_owned()));
            let set = {
                let (draft, rows, row, changed) = (
                    Rc::clone(&draft),
                    Rc::clone(&rows),
                    row.clone(),
                    Rc::clone(&changed),
                );
                let (key_entry, value_entry) = (key_entry.clone(), value_entry.clone());
                move || {
                    let Some(at) = rows.borrow().iter().position(|r| r == &row) else {
                        return;
                    };
                    let value = value_entry
                        .downcast_ref::<gtk::Editable>()
                        .map(|e| e.text().to_string())
                        .unwrap_or_default();
                    if let Some(pair) = field(&mut draft.borrow_mut()).get_mut(at) {
                        *pair = (key_entry.text().to_string(), value);
                    }
                    changed();
                }
            };
            {
                let set = set.clone();
                key_entry.connect_changed(move |_| set());
            }
            if let Some(editable) = value_entry.downcast_ref::<gtk::Editable>() {
                editable.connect_changed(move |_| set());
            }
            let (draft, rows, group, changed) = (
                Rc::clone(&draft),
                Rc::clone(&rows),
                group.clone(),
                Rc::clone(&changed),
            );
            remove.connect_clicked(move |_| {
                let at = rows.borrow().iter().position(|r| r == &row);
                if let Some(at) = at {
                    rows.borrow_mut().remove(at);
                    field(&mut draft.borrow_mut()).remove(at);
                    group.remove(&row);
                    changed();
                }
            });
        })
    };
    for (key, value) in start {
        add_line(key, value);
    }
    add.connect_clicked(move |_| add_line("", ""));
    group
}

/// The hub secrets a stdio server's program gets, each as the variable of its name.
fn secrets_editor(
    start: &[String],
    draft: Rc<RefCell<Draft>>,
    changed: Rc<dyn Fn()>,
) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title("Hub secrets")
        .description("Each goes to the program’s environment, fetched from the machine’s hub.")
        .build();
    let add_row = adw::EntryRow::builder()
        .title("GITHUB_TOKEN or set/NAME")
        .show_apply_button(true)
        .build();
    add_row.add_css_class("mono");
    let add_secret: Rc<dyn Fn(&str)> = {
        let (group, draft, changed, add_row) = (
            group.clone(),
            Rc::clone(&draft),
            Rc::clone(&changed),
            add_row.clone(),
        );
        Rc::new(move |secret: &str| {
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(secret))
                .build();
            row.add_css_class("mono");
            let remove = gtk::Button::builder()
                .icon_name("list-remove-symbolic")
                .tooltip_text("Remove")
                .valign(gtk::Align::Center)
                .build();
            remove.add_css_class("flat");
            row.add_suffix(&remove);
            group.remove(&add_row);
            group.add(&row);
            group.add(&add_row);
            let (draft, changed, group, secret) = (
                Rc::clone(&draft),
                Rc::clone(&changed),
                group.clone(),
                secret.to_owned(),
            );
            remove.connect_clicked(move |_| {
                draft.borrow_mut().secrets.retain(|s| s != &secret);
                group.remove(&row);
                changed();
            });
        })
    };
    group.add(&add_row);
    for secret in start {
        add_secret(secret);
    }
    let add = Rc::clone(&add_secret);
    add_row.connect_apply(move |row| {
        let typed = row.text().trim().to_owned();
        if typed.is_empty() || draft.borrow().secrets.contains(&typed) {
            return;
        }
        if SecretRef::from_str(&typed).is_err() {
            row.add_css_class("error");
            return;
        }
        row.remove_css_class("error");
        draft.borrow_mut().secrets.push(typed.clone());
        add(&typed);
        row.set_text("");
        changed();
    });
    group
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_readme_snippet_imports_with_clean_names() {
        let servers = parse_import(
            r#""@acme/github": { "command": "npx", "args": ["-y", "server-github"], "env": { "PORT": 8080 } }"#,
        )
        .expect("one server");
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0].name, "acme-github");
        assert_eq!(target(&servers[0].transport), "npx -y server-github");
        let McpTransport::Stdio { env, .. } = &servers[0].transport else {
            panic!("stdio");
        };
        assert_eq!(env.get("PORT").map(String::as_str), Some("8080"));

        let servers = parse_import(
            r#"{ "mcpServers": { "herder": { "url": "https://x.example/sse", "type": "sse", "disabled": true } } }"#,
        )
        .expect("one server");
        assert_eq!(servers[0].name, "herder-server");
        assert!(!servers[0].enabled);
        assert_eq!(Kind::of(&servers[0].transport), Kind::Sse);

        assert_eq!(
            parse_import(r#"{ "command": "npx" }"#),
            Err("Give the server a name: {\"mcpServers\": {\"name\": {…}}}.".to_owned())
        );
        assert_eq!(
            parse_import("nope"),
            Err("This isn’t JSON. Paste the snippet with its braces.".to_owned())
        );
    }

    #[test]
    fn a_draft_says_what_the_machine_would_refuse() {
        let mut draft = Draft {
            name: "github".to_owned(),
            command: "bin/server".to_owned(),
            ..Draft::default()
        };
        assert_eq!(
            draft.problem(&[]).as_deref(),
            Some(
                "Give the command as a name on PATH, an absolute path or a path starting with ~/."
            )
        );
        draft.command = "npx".to_owned();
        assert_eq!(draft.problem(&[]), None);
        assert_eq!(
            draft.problem(&["github".to_owned()]).as_deref(),
            Some("A server named github exists on this machine.")
        );
        draft.secrets = vec!["lower".to_owned()];
        assert!(
            draft
                .problem(&[])
                .is_some_and(|p| p.starts_with("lower is not a secret name"))
        );
        draft.kind = Kind::Http;
        draft.url = "ftp://x".to_owned();
        assert_eq!(
            draft.problem(&[]).as_deref(),
            Some("The URL must start with http:// or https://.")
        );
        draft.url = "https://mcp.example.com/mcp".to_owned();
        draft.headers = vec![("A:B".to_owned(), String::new())];
        assert_eq!(
            draft.problem(&[]).as_deref(),
            Some("A:B is not a header name.")
        );
    }
}
