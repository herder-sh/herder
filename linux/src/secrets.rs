//! An agent's `request_secret` and `store_secret`, as the session's request card asks them,
//! as the Mac's `SecretRequestAsk` and `SecretStoreAsk` do.
//!
//! - `request_secret`: the secret's name with Decline, where it goes as a chip that changes
//!   the set, the agent's hint as a lead and numbered steps, and, at the bottom, the value
//!   field with Paste or Store. Only the hint scrolls, so the field and Store stay in view.
//! - `store_secret`: an approval asking "Store ~/Downloads/key.p8 (257 B) as NAME in set on
//!   hub?", with the hub's sets to pick another from; Allow stores it.
//!
//! Either way this device puts the value on the machine's hub as that hub's owner, then tells
//! the machine, which lets the agent go on. The value passes through memory only: nothing
//! here logs or keeps it once stored.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::LazyLock;

use adw::prelude::*;
use gtk::{gio, glib};
use herder_client_core::Machine;
use herder_protocol::{
    ApprovalId, CommandBody, CommandResult, HostId, Role, SecretInfo, SecretRequest,
    SecretStoreRequest, SecretValue, SessionId,
};
use regex::Regex;

use crate::name_label::NameLabel;
use crate::session_view::Sender;
use crate::transcript::{hbox, vbox, wrapped};

/// Most pixels a long hint takes before it scrolls.
const HINT_HEIGHT: i32 = 240;

/// What the card says of where the value goes, beside the field.
pub const REASSURANCE: &str = "Goes straight to the hub. The agent only learns that it was stored.";

/// A machine this device is paired with, as far as the hub lookup needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paired {
    pub host_id: HostId,
    pub name: String,
    pub fingerprint: String,
    pub role: Option<Role>,
}

impl Paired {
    pub fn of(machines: &[Machine]) -> Vec<Self> {
        machines
            .iter()
            .map(|m| Self {
                host_id: m.host_id.clone(),
                name: m.name.clone(),
                fingerprint: m.fingerprint.clone(),
                role: m.role,
            })
            .collect()
    }
}

/// The hub a machine fetches its secrets from, which this device owns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hub {
    pub host_id: HostId,
    pub name: String,
}

/// Where a request is asked: its machine and session, and the approval it is.
#[derive(Clone)]
pub struct Asked {
    pub sender: Sender,
    pub host_id: HostId,
    pub session_id: SessionId,
    pub approval_id: ApprovalId,
    pub paired: Vec<Paired>,
}

/// The hub `asked`'s machine fetches its secrets from, paired with this device as its owner.
pub async fn owned_hub(asked: &Asked) -> Result<Hub, String> {
    let link = (asked.sender)(asked.host_id.clone(), CommandBody::GetHubLink).await?;
    let CommandResult::HubLink { is_hub, hub, .. } = link else {
        return Err("the machine did not say where it backs up".to_owned());
    };
    let Some(linked) = hub.filter(|hub| !is_hub && hub.secrets) else {
        return Err(
            "This machine is not linked to a hub with Secrets on. Link it to one on its \
                    page, under Secrets."
                .to_owned(),
        );
    };
    let Some(hub) = asked
        .paired
        .iter()
        .find(|m| m.fingerprint.eq_ignore_ascii_case(&linked.fingerprint))
    else {
        return Err(
            "This device is not paired with the machine's hub. Pair it with the hub as \
                    an owner to store secrets there."
                .to_owned(),
        );
    };
    if hub.role != Some(Role::Owner) {
        return Err(format!(
            "Only the owners of {} store secrets there. Ask one of them to allow this.",
            hub.name
        ));
    }
    Ok(Hub {
        host_id: hub.host_id.clone(),
        name: hub.name.clone(),
    })
}

/// The hub's sets by name, and its secrets.
pub async fn list(asked: &Asked, hub: &Hub) -> Result<(Vec<String>, Vec<SecretInfo>), String> {
    match (asked.sender)(hub.host_id.clone(), CommandBody::ListSecrets).await? {
        CommandResult::Secrets { sets, secrets } => {
            Ok((sets.into_iter().map(|set| set.name).collect(), secrets))
        }
        _ => Err("the hub did not list its secrets".to_owned()),
    }
}

/// [`owned_hub`], once it has the set `set`: created when it lacks it. With its secrets.
async fn owned_hub_with(asked: &Asked, set: &str) -> Result<(Hub, Vec<SecretInfo>), String> {
    let hub = owned_hub(asked).await?;
    let (sets, secrets) = list(asked, &hub).await?;
    if !sets.iter().any(|name| name == set) {
        (asked.sender)(
            hub.host_id.clone(),
            CommandBody::CreateSecretSet {
                set: set.to_owned(),
                assertion: None,
            },
        )
        .await?;
    }
    Ok((hub, secrets))
}

/// Puts `value` as `name` in `set` on the hub, then tells the machine it is stored.
async fn put(
    asked: &Asked,
    hub: &Hub,
    set: &str,
    name: &str,
    description: String,
    value: SecretValue,
) -> Result<(), String> {
    (asked.sender)(
        hub.host_id.clone(),
        CommandBody::PutSecret {
            set: set.to_owned(),
            name: name.to_owned(),
            description,
            value,
            assertion: None,
        },
    )
    .await?;
    (asked.sender)(
        asked.host_id.clone(),
        CommandBody::ConfirmSecretStored {
            session_id: asked.session_id.clone(),
            approval_id: asked.approval_id.clone(),
            set: set.to_owned(),
            assertion: None,
        },
    )
    .await?;
    Ok(())
}

/// Allows an agent's `store_secret` of `secret`, storing it in `set`, created when the hub
/// lacks it: the machine hands over the value it read, and this device puts it on the hub.
pub async fn store(asked: &Asked, secret: &SecretStoreRequest, set: &str) -> Result<(), String> {
    let reply = (asked.sender)(
        asked.host_id.clone(),
        CommandBody::GetSecretToStore {
            session_id: asked.session_id.clone(),
            approval_id: asked.approval_id.clone(),
        },
    )
    .await?;
    let CommandResult::SecretToStore { value } = reply else {
        return Err("the machine did not hand over the value".to_owned());
    };
    let (hub, _) = owned_hub_with(asked, set).await?;
    put(
        asked,
        &hub,
        set,
        &secret.name,
        secret.description.clone(),
        value,
    )
    .await
}

/// Answers an agent's `request_secret` of `secret` with `value` the owner typed, stored in
/// `set`, created when the hub lacks it.
pub async fn supply(
    asked: &Asked,
    secret: &SecretRequest,
    value: &str,
    set: &str,
) -> Result<(), String> {
    let Some(value) = SecretValue::new(value) else {
        return Err(problem(value).unwrap_or(TOO_LONG).to_owned());
    };
    let (hub, held) = owned_hub_with(asked, set).await?;
    let description = description(secret, set, &held);
    put(asked, &hub, set, &secret.name, description, value).await
}

/// "coingate · hub-0": where Store puts the value; the set alone until the hub is known.
pub fn destination(set: &str, hub: Option<&str>) -> String {
    hub.map_or_else(|| set.to_owned(), |hub| format!("{set} · {hub}"))
}

/// Whether storing in `set` replaces a value: as the hub lists its secrets once loaded, else
/// as the machine saw its granted sets when the agent asked.
pub fn replaces(secret: &SecretRequest, set: &str, held: Option<&[SecretInfo]>) -> bool {
    match held {
        None => set == secret.set && secret.replaces,
        Some(held) => held.iter().any(|s| s.set == set && s.name == secret.name),
    }
}

/// The description to store: the agent's, else that of the secret it replaces in `held`.
pub fn description(secret: &SecretRequest, set: &str, held: &[SecretInfo]) -> String {
    if !secret.description.is_empty() {
        return secret.description.clone();
    }
    held.iter()
        .find(|s| s.set == set && s.name == secret.name)
        .map(|s| s.description.clone())
        .unwrap_or_default()
}

const TOO_LONG: &str = "The value is longer than 64 KiB, or holds a NUL.";

/// Why `value` cannot be stored, as the hub checks it; `None` when it can.
pub fn problem(value: &str) -> Option<&'static str> {
    if value.is_empty() {
        return Some("Enter or paste the value.");
    }
    if value.len() > 64 * 1024 || value.contains('\0') {
        return Some(TOO_LONG);
    }
    None
}

/// Whether `value` has lines a password field would drop.
pub fn is_multiline(value: &str) -> bool {
    value.contains(['\n', '\r'])
}

/// "Pasted 1 KB, 28 lines": what a pasted value shows of itself.
pub fn pasted(value: &str) -> String {
    let lines = value.lines().filter(|line| !line.is_empty()).count();
    let size = crate::images::size(value.len() as u64);
    format!(
        "Pasted {size}, {lines} line{}",
        if lines == 1 { "" } else { "s" }
    )
}

/// The hub's sets, with the agent's first when the hub lacks it: storing creates it.
pub fn choices(asked: &str, sets: &[String]) -> Vec<String> {
    if sets.iter().any(|set| set == asked) {
        sets.to_vec()
    } else {
        std::iter::once(asked.to_owned())
            .chain(sets.iter().cloned())
            .collect()
    }
}

/// "Store ASC_PRIVATE_KEY on hub-0?"
pub fn question(secret: &SecretStoreRequest, hub: Option<&str>) -> String {
    format!("Store {} on {}?", secret.name, hub.unwrap_or("its hub"))
}

/// What happens to the file once the hub has the value.
pub fn file_after(secret: &SecretStoreRequest) -> &'static str {
    if secret.delete_file_after {
        "Deleted once stored"
    } else {
        "Stays where it is"
    }
}

/// An agent's one-line hint, as the card shows it: what the value is, then where to get it as
/// numbered steps. An arrow-chained path, `https://dash.cloudflare.com/profile → API Tokens →
/// Create Token`, or numbered steps, `1. Open … 2. Click …`, become steps; the sentence
/// before them is the lead. A first step that is a bare domain, `dash.cloudflare.com`, links
/// to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    pub lead: String,
    pub steps: Vec<String>,
}

static NUMBERED: LazyLock<Regex> = LazyLock::new(|| re(r"(?:^|\s)\d{1,2}[.)]\s+"));
static ARROWED: LazyLock<Regex> = LazyLock::new(|| re(r"\s+(?:→|->|›|»)\s+"));
static SENTENCE: LazyLock<Regex> = LazyLock::new(|| re(r"[.:]\s+"));
static DOMAIN: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)^[a-z0-9-]+(\.[a-z0-9-]+)*\.[a-z]{2,}(/\S*)?$"));
static BARE_URL: LazyLock<Regex> = LazyLock::new(|| re(r"(^|\s)(https?://[^\s)\]]+)"));

/// One of the patterns above.
fn re(pattern: &str) -> Regex {
    // Each is a literal that `hints_split_into_a_lead_and_steps` and `bare_urls_link`
    // compile, so it cannot fail.
    Regex::new(pattern).expect("a valid pattern")
}

impl Hint {
    pub fn new(text: &str) -> Self {
        let text = text.trim();
        let numbered: Vec<&str> = NUMBERED.split(text).collect();
        let arrowed: Vec<&str> = ARROWED.split(text).filter(|s| !s.is_empty()).collect();
        let (lead, steps): (String, Vec<String>) = if numbered.len() >= 3 {
            (
                numbered[0].to_owned(),
                numbered[1..].iter().map(|s| (*s).to_owned()).collect(),
            )
        } else if arrowed.len() >= 2 {
            // The path starts after the first part's last sentence or colon.
            let first = arrowed[0];
            let rest = arrowed[1..].iter().map(|s| (*s).to_owned());
            match SENTENCE.find_iter(first).last() {
                Some(cut) => {
                    let stop = if cut.as_str().starts_with('.') {
                        "."
                    } else {
                        ""
                    };
                    (
                        format!("{}{stop}", &first[..cut.start()]),
                        std::iter::once(first[cut.end()..].to_owned())
                            .chain(rest)
                            .collect(),
                    )
                }
                None => (
                    String::new(),
                    arrowed.iter().map(|s| (*s).to_owned()).collect(),
                ),
            }
        } else {
            (text.to_owned(), Vec::new())
        };
        let mut steps: Vec<String> = steps
            .iter()
            .map(|step| step.trim().to_owned())
            .filter(|step| !step.is_empty())
            .collect();
        if let Some(first) = steps.first_mut()
            && DOMAIN.is_match(first)
        {
            *first = format!("[{first}](https://{first})");
        }
        Self {
            lead: lead.trim().to_owned(),
            steps,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.lead.is_empty() && self.steps.is_empty()
    }
}

/// `text`'s inline Markdown as Pango markup, with its bare URLs linked.
pub fn linked(text: &str) -> String {
    crate::markdown::inline(&BARE_URL.replace_all(text, "$1[$2]($2)"))
}

/// A label for the card: wrapped, its links opening in the browser.
fn markup_label(markup: &str, classes: &[&str]) -> gtk::Label {
    gtk::Label::builder()
        .label(markup)
        .use_markup(true)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .xalign(0.0)
        .selectable(true)
        .css_classes(classes.to_vec())
        .build()
}

/// The hint: the lead, then a numbered step a line.
fn hint_view(hint: &Hint) -> gtk::Widget {
    let column = vbox(6);
    if !hint.lead.is_empty() {
        column.append(&markup_label(&linked(&hint.lead), &["dim-label"]));
    }
    for (at, step) in hint.steps.iter().enumerate() {
        let row = hbox(8);
        row.append(
            &gtk::Label::builder()
                .label((at + 1).to_string())
                .valign(gtk::Align::Start)
                .css_classes(["secret-step"])
                .build(),
        );
        row.append(&markup_label(&linked(step), &[]));
        column.append(&row);
    }
    // A long hint scrolls under the header rather than pushing the field out of view.
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(HINT_HEIGHT)
        .child(&column)
        .build()
        .upcast()
}

/// A line that says what went wrong, hidden until something does.
fn problem_label() -> gtk::Label {
    let label = wrapped("", false);
    label.add_css_class("error");
    label.set_visible(false);
    label
}

fn show_problem(label: &gtk::Label, problem: Option<&str>) {
    label.set_label(problem.unwrap_or_default());
    label.set_visible(problem.is_some());
}

/// The menu of `choices` for the action `secret.set`, one ticked.
fn set_menu(choices: &[String]) -> gio::Menu {
    let menu = gio::Menu::new();
    for choice in choices {
        menu.append(
            Some(choice),
            Some(&gio::Action::print_detailed_name(
                "secret.set",
                Some(&choice.to_variant()),
            )),
        );
    }
    menu
}

/// What the request card holds while it is shown.
struct RequestState {
    picked: String,
    hub: Option<String>,
    sets: Vec<String>,
    held: Option<Vec<SecretInfo>>,
    /// A value of several lines, pasted whole; `None` while the field holds the value.
    pasted: Option<String>,
    storing: bool,
}

/// The card of an agent's `request_secret`. `age` is the header's age label, which the view
/// keeps current; `decline` answers no; `context` is the lines saying why it is the user's.
// screen: secret-request
pub fn request_card(
    asked: Asked,
    secret: SecretRequest,
    age: &gtk::Label,
    decline: impl Fn() + 'static,
    context: &[gtk::Label],
) -> gtk::Box {
    let card = vbox(10);
    card.add_css_class("request");
    card.add_css_class("secret-request");

    let header = hbox(8);
    header.append(
        &gtk::Image::builder()
            .icon_name("dialog-password-symbolic")
            .css_classes(["request-mark"])
            .build(),
    );
    header.append(
        &gtk::Label::builder()
            .label(&secret.name)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .selectable(true)
            .css_classes(["heading", "mono"])
            .build(),
    );
    age.set_hexpand(true);
    age.set_xalign(1.0);
    header.append(age);
    let decline_button = crate::design::button("Decline", crate::design::Kind::Secondary);
    decline_button.set_valign(gtk::Align::Center);
    decline_button.connect_clicked(move |_| decline());
    header.append(&decline_button);
    header.update_property(&[gtk::accessible::Property::Label(&format!(
        "Secret requested: {}",
        secret.name
    ))]);
    card.append(&header);

    let state = Rc::new(RefCell::new(RequestState {
        picked: secret.set.clone(),
        hub: None,
        sets: Vec::new(),
        held: None,
        pasted: None,
        storing: false,
    }));

    // "→ homelab · hub-0", a menu of the hub's sets, and whether storing replaces a value.
    let destination = hbox(8);
    let chip_label = gtk::Label::new(None);
    let chip = gtk::MenuButton::builder()
        .child(&chip_label)
        .always_show_arrow(true)
        .menu_model(&set_menu(&choices(&secret.set, &[])))
        .css_classes(["secret-set"])
        .build();
    destination.append(&chip);
    let warning = crate::design::badge(
        "Replaces its value",
        Some("dialog-warning-symbolic"),
        crate::design::Tone::Warning,
    );
    warning.add_css_class("replaces");
    destination.append(&warning);
    card.append(&destination);
    let redraw_destination = {
        let (state, secret, chip, chip_label, warning) = (
            Rc::clone(&state),
            secret.clone(),
            chip.clone(),
            chip_label.clone(),
            warning.clone(),
        );
        move || {
            let state = state.borrow();
            let to = self::destination(&state.picked, state.hub.as_deref());
            chip_label.set_label(&format!("→ {to}"));
            chip.set_tooltip_text(Some(&format!("Stores in {to}; picks another set")));
            let replacing = replaces(&secret, &state.picked, state.held.as_deref());
            warning.set_visible(replacing);
            warning.set_tooltip_text(Some(&format!(
                "{} already holds {}: storing replaces its value.",
                state.picked, secret.name
            )));
        }
    };
    redraw_destination();
    let actions = gio::SimpleActionGroup::new();
    let pick = gio::SimpleAction::new_stateful(
        "set",
        Some(glib::VariantTy::STRING),
        &secret.set.to_variant(),
    );
    {
        let (state, redraw) = (Rc::clone(&state), redraw_destination.clone());
        pick.connect_activate(move |action, value| {
            let Some(set) = value.and_then(|v| v.get::<String>()) else {
                return;
            };
            action.set_state(&set.to_variant());
            state.borrow_mut().picked = set;
            redraw();
        });
    }
    actions.add_action(&pick);
    card.insert_action_group("secret", Some(&actions));

    for line in context {
        card.append(line);
    }
    let hint = Hint::new(&secret.description);
    if !hint.is_empty() {
        card.append(&hint_view(&hint));
    }

    // The value: a password field for one line, or what was pasted for a value of several,
    // such as a PEM key, whose newlines the field drops: its size, and a button that clears
    // it. Beside it Paste while it is empty, Store once it is not.
    let field = gtk::PasswordEntry::builder()
        .placeholder_text("Value")
        .hexpand(true)
        .css_classes(["mono"])
        .build();
    let pasted_label = gtk::Label::builder()
        .hexpand(true)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    let clear = gtk::Button::builder()
        .icon_name("edit-clear-symbolic")
        .tooltip_text("Clear the value")
        .css_classes(["flat", "circular"])
        .build();
    let pasted_row = hbox(6);
    pasted_row.append(&gtk::Image::from_icon_name("edit-paste-symbolic"));
    pasted_row.append(&pasted_label);
    pasted_row.append(&clear);
    let value_stack = gtk::Stack::builder().hexpand(true).build();
    value_stack.add_named(&field, Some("field"));
    value_stack.add_named(&pasted_row, Some("pasted"));
    let info = gtk::MenuButton::builder()
        .icon_name("help-about-symbolic")
        .tooltip_text(REASSURANCE)
        .css_classes(["flat", "circular"])
        .valign(gtk::Align::Center)
        .popover(
            &gtk::Popover::builder()
                .child(
                    &gtk::Label::builder()
                        .label(REASSURANCE)
                        .wrap(true)
                        .max_width_chars(32)
                        .margin_top(6)
                        .margin_bottom(6)
                        .margin_start(6)
                        .margin_end(6)
                        .build(),
                )
                .build(),
        )
        .build();
    info.update_property(&[gtk::accessible::Property::Label("Where the value goes")]);
    let value_row = hbox(6);
    value_row.add_css_class("secret-value");
    value_row.append(&value_stack);
    value_row.append(&info);
    let paste = gtk::Button::builder()
        .child(
            &adw::ButtonContent::builder()
                .icon_name("edit-paste-symbolic")
                .label("Paste")
                .build(),
        )
        .tooltip_text("Pastes the value (Ctrl+V)")
        .build();
    let store_button = crate::design::button("Store", crate::design::Kind::Primary);
    let button_stack = gtk::Stack::new();
    button_stack.add_named(&paste, Some("paste"));
    button_stack.add_named(&store_button, Some("store"));
    let entry = hbox(8);
    entry.append(&value_row);
    entry.append(&button_stack);
    card.append(&entry);
    let problem_line = problem_label();
    card.append(&problem_line);

    let value = {
        let (state, field) = (Rc::clone(&state), field.clone());
        move || {
            state
                .borrow()
                .pasted
                .clone()
                .unwrap_or_else(|| field.text().to_string())
        }
    };
    let redraw_value = {
        let (state, value, value_stack, button_stack, pasted_label, value_row) = (
            Rc::clone(&state),
            value.clone(),
            value_stack.clone(),
            button_stack.clone(),
            pasted_label.clone(),
            value_row.clone(),
        );
        move || {
            let pasted = state.borrow().pasted.clone();
            match pasted {
                Some(text) => {
                    pasted_label.set_label(&self::pasted(&text));
                    value_stack.set_visible_child_name("pasted");
                }
                None => value_stack.set_visible_child_name("field"),
            }
            let empty = value().is_empty();
            button_stack.set_visible_child_name(if empty { "paste" } else { "store" });
            if empty {
                value_row.add_css_class("empty");
            } else {
                value_row.remove_css_class("empty");
            }
        }
    };
    redraw_value();
    // A value of several lines shows as pasted; one line goes in the field.
    let take = {
        let (state, field, redraw) = (Rc::clone(&state), field.clone(), redraw_value.clone());
        move |text: String| {
            if is_multiline(&text) {
                field.set_text("");
                state.borrow_mut().pasted = Some(text);
            } else {
                state.borrow_mut().pasted = None;
                field.set_text(&text);
            }
            redraw();
        }
    };
    let paste_clipboard = {
        let (take, card) = (take.clone(), card.clone());
        move || {
            let take = take.clone();
            card.clipboard()
                .read_text_async(None::<&gio::Cancellable>, move |text| {
                    if let Ok(Some(text)) = text
                        && !text.is_empty()
                    {
                        take(text.to_string());
                    }
                });
        }
    };
    {
        let paste_clipboard = paste_clipboard.clone();
        paste.connect_clicked(move |_| paste_clipboard());
    }
    // Ctrl+V pastes the value whole, its lines too, which the field would drop.
    let keys = gtk::ShortcutController::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("<Control>v"),
        Some(gtk::CallbackAction::new(move |_, _| {
            paste_clipboard();
            glib::Propagation::Stop
        })),
    ));
    card.add_controller(keys);
    {
        let (state, field, redraw) = (Rc::clone(&state), field.clone(), redraw_value.clone());
        clear.connect_clicked(move |_| {
            state.borrow_mut().pasted = None;
            field.set_text("");
            redraw();
        });
    }
    {
        let redraw = redraw_value.clone();
        field.connect_changed(move |_| redraw());
    }

    let store_value = {
        let (state, asked, secret, field, problem_line, redraw) = (
            Rc::clone(&state),
            asked.clone(),
            secret.clone(),
            field.clone(),
            problem_line.clone(),
            redraw_value.clone(),
        );
        move || {
            let typed = value();
            if state.borrow().storing || problem(&typed).is_some() {
                return;
            }
            let set = {
                let mut state = state.borrow_mut();
                state.storing = true;
                state.picked.clone()
            };
            let (state, asked, secret, field, problem_line, redraw) = (
                Rc::clone(&state),
                asked.clone(),
                secret.clone(),
                field.clone(),
                problem_line.clone(),
                redraw.clone(),
            );
            glib::spawn_future_local(async move {
                let stored = supply(&asked, &secret, &typed, &set).await;
                state.borrow_mut().storing = false;
                match stored {
                    Ok(()) => {
                        state.borrow_mut().pasted = None;
                        field.set_text("");
                        show_problem(&problem_line, None);
                        redraw();
                    }
                    Err(problem) => show_problem(&problem_line, Some(&problem)),
                }
            });
        }
    };
    {
        let store_value = store_value.clone();
        store_button.connect_clicked(move |_| store_value());
    }
    field.connect_activate(move |_| store_value());

    // The hub and its sets, for where the value goes and whether it replaces one.
    {
        let (state, asked, chip, problem_line) =
            (Rc::clone(&state), asked, chip.clone(), problem_line.clone());
        glib::spawn_future_local(async move {
            let loaded = match owned_hub(&asked).await {
                Ok(hub) => list(&asked, &hub).await.map(|listed| (hub, listed)),
                Err(problem) => Err(problem),
            };
            match loaded {
                Ok((hub, (sets, held))) => {
                    {
                        let mut state = state.borrow_mut();
                        state.hub = Some(hub.name);
                        state.sets = sets;
                        state.held = Some(held);
                        chip.set_menu_model(Some(&set_menu(&choices(&secret.set, &state.sets))));
                    }
                    show_problem(&problem_line, None);
                    redraw_destination();
                }
                Err(problem) => show_problem(&problem_line, Some(&problem)),
            }
        });
    }
    let focus = field.clone();
    glib::idle_add_local_once(move || {
        focus.grab_focus();
    });
    card
}

/// What an agent's `store_secret` asks, inside its approval card, and Allow's action: "Store
/// ASC_PRIVATE_KEY on hub-0?", what it is for, then the facts: the file it comes from, the set
/// it goes in (the hub's sets to pick another from), what happens to the file, and the value's
/// fingerprint. Allow stores the value in the set picked, showing why it could not under the
/// ask.
// screen: secret-store
pub fn store_ask(asked: Asked, secret: SecretStoreRequest) -> (gtk::Box, Rc<dyn Fn()>) {
    let ask = vbox(12);
    let head = vbox(4);
    // A long UPPER_SNAKE name moves whole to the next line, or breaks at its words when longer
    // than a line; never mid-word. Drawn again once the hub's name is known.
    let question_slot = vbox(0);
    question_slot.append(&NameLabel::new(&question(&secret, None), &["heading"]));
    head.append(&question_slot);
    if !secret.description.is_empty() {
        let description = wrapped(&secret.description, false);
        description.add_css_class("dim-label");
        head.append(&description);
    }
    ask.append(&head);
    let from = format!("{} · {}", secret.path, crate::images::size(secret.bytes));
    // The facts, each a row with its value dim at its end, as libadwaita lists them; the Set
    // row holds the picker.
    let facts = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    let fact = |title: &str, value: &str, mono: bool| {
        let row = adw::ActionRow::builder().title(title).build();
        let value = gtk::Label::builder()
            .label(value)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .selectable(true)
            .css_classes(["dim-label"])
            .build();
        if mono {
            value.add_css_class("monospace");
        }
        row.add_suffix(&value);
        row
    };
    facts.append(&fact("From", &from, true));
    let picker = gtk::DropDown::from_strings(&[secret.set.as_str()]);
    picker.set_valign(gtk::Align::Center);
    let set_row = adw::ActionRow::builder().title("Set").build();
    set_row.add_suffix(&picker);
    facts.append(&set_row);
    facts.append(&fact("The file", file_after(&secret), false));
    facts.append(&fact("Fingerprint", &secret.fingerprint, true));
    ask.append(&facts);
    let problem_line = problem_label();
    ask.append(&problem_line);

    let choices_now = Rc::new(RefCell::new(vec![secret.set.clone()]));
    let hub_name: Rc<RefCell<Option<String>>> = Rc::default();
    let chosen = {
        let (choices_now, picker) = (Rc::clone(&choices_now), picker.clone());
        move || {
            let at = picker.selected() as usize;
            choices_now.borrow().get(at).cloned()
        }
    };
    let redraw_question = {
        let (secret, hub_name, question_slot) =
            (secret.clone(), Rc::clone(&hub_name), question_slot.clone());
        move || {
            if let Some(old) = question_slot.first_child() {
                question_slot.remove(&old);
            }
            let text = question(&secret, hub_name.borrow().as_deref());
            question_slot.append(&NameLabel::new(&text, &["heading"]));
        }
    };
    {
        let (asked, secret, picker, problem_line) = (
            asked.clone(),
            secret.clone(),
            picker.clone(),
            problem_line.clone(),
        );
        glib::spawn_future_local(async move {
            let loaded = match owned_hub(&asked).await {
                Ok(hub) => list(&asked, &hub).await.map(|(sets, _)| (hub, sets)),
                Err(problem) => Err(problem),
            };
            match loaded {
                Ok((hub, sets)) => {
                    let all = choices(&secret.set, &sets);
                    let at = all.iter().position(|set| *set == secret.set).unwrap_or(0);
                    *hub_name.borrow_mut() = Some(hub.name);
                    *choices_now.borrow_mut() = all.clone();
                    let names: Vec<&str> = all.iter().map(String::as_str).collect();
                    picker.set_model(Some(&gtk::StringList::new(&names)));
                    picker.set_selected(u32::try_from(at).unwrap_or(0));
                    show_problem(&problem_line, None);
                    redraw_question();
                }
                Err(problem) => show_problem(&problem_line, Some(&problem)),
            }
        });
    }
    let allow: Rc<dyn Fn()> = Rc::new(move || {
        let set = chosen().unwrap_or_else(|| secret.set.clone());
        let (asked, secret, problem_line) = (asked.clone(), secret.clone(), problem_line.clone());
        glib::spawn_future_local(async move {
            let stored = store(&asked, &secret, &set).await;
            show_problem(&problem_line, stored.err().as_deref());
        });
    });
    (ask, allow)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn requested(description: &str) -> SecretRequest {
        SecretRequest {
            set: "homelab".to_owned(),
            name: "CF_TOKEN".to_owned(),
            description: description.to_owned(),
            replaces: false,
        }
    }

    #[test]
    fn hints_split_into_a_lead_and_steps() {
        let hint = Hint::new(
            "Cloudflare API token, Zone DNS edit on homelab.dev. \
             dash.cloudflare.com/profile/api-tokens → Create Token → Edit zone DNS → homelab.dev",
        );
        assert_eq!(
            hint.lead,
            "Cloudflare API token, Zone DNS edit on homelab.dev."
        );
        assert_eq!(
            hint.steps,
            [
                "[dash.cloudflare.com/profile/api-tokens](https://dash.cloudflare.com/profile/api-tokens)",
                "Create Token",
                "Edit zone DNS",
                // A later step is a name to click, even one that reads as a domain.
                "homelab.dev",
            ]
        );
        let numbered = Hint::new("An npm token. 1. Open npmjs.com 2. Click Access Tokens");
        assert_eq!(numbered.lead, "An npm token.");
        assert_eq!(numbered.steps, ["Open npmjs.com", "Click Access Tokens"]);
        let colon = Hint::new("Where: https://x.dev/keys -> New key");
        assert_eq!(colon.lead, "Where");
        assert_eq!(colon.steps, ["https://x.dev/keys", "New key"]);
        let plain = Hint::new("npm automation token");
        assert_eq!(plain.lead, "npm automation token");
        assert!(plain.steps.is_empty());
        assert!(Hint::new("  ").is_empty());
    }

    #[test]
    fn bare_urls_link() {
        // A link already is one.
        assert_eq!(
            linked("[x.dev](https://x.dev)"),
            "<a href=\"https://x.dev\">x.dev</a>"
        );
        assert_eq!(
            linked("see https://x.dev/a"),
            "see <a href=\"https://x.dev/a\">https://x.dev/a</a>"
        );
    }

    #[test]
    fn the_card_says_where_and_whether_it_replaces() {
        assert_eq!(destination("homelab", None), "homelab");
        assert_eq!(destination("homelab", Some("hub-0")), "homelab · hub-0");
        let mut secret = requested("");
        assert!(!replaces(&secret, "homelab", None));
        secret.replaces = true;
        assert!(replaces(&secret, "homelab", None));
        assert!(!replaces(&secret, "other", None));
        let held = vec![SecretInfo {
            set: "other".to_owned(),
            name: "CF_TOKEN".to_owned(),
            description: "Old token".to_owned(),
            updated_at: herder_protocol::Timestamp::UNIX_EPOCH,
        }];
        assert!(!replaces(&secret, "homelab", Some(&held)));
        assert!(replaces(&secret, "other", Some(&held)));
        assert_eq!(description(&secret, "other", &held), "Old token");
        assert_eq!(description(&requested("New"), "other", &held), "New");
        assert_eq!(
            choices("homelab", &["personal".to_owned()]),
            ["homelab", "personal"]
        );
        assert_eq!(choices("personal", &["personal".to_owned()]), ["personal"]);
    }

    #[test]
    fn values_are_checked_and_pasted_ones_described() {
        assert_eq!(problem(""), Some("Enter or paste the value."));
        assert_eq!(problem("abc"), None);
        assert!(problem("a\0b").is_some());
        assert!(problem(&"a".repeat(64 * 1024 + 1)).is_some());
        assert!(is_multiline("a\nb"));
        assert!(!is_multiline("ab"));
        assert_eq!(pasted("one\ntwo\n"), "Pasted 8 B, 2 lines");
    }

    #[test]
    fn the_store_ask_reads_as_a_question() {
        let secret = SecretStoreRequest {
            path: "~/Downloads/AuthKey_X.p8".to_owned(),
            bytes: 257,
            fingerprint: "1a2b3c4d".to_owned(),
            set: "personal".to_owned(),
            name: "ASC_PRIVATE_KEY".to_owned(),
            description: String::new(),
            delete_file_after: true,
        };
        assert_eq!(
            question(&secret, Some("hub-0")),
            "Store ASC_PRIVATE_KEY on hub-0?"
        );
        assert_eq!(question(&secret, None), "Store ASC_PRIVATE_KEY on its hub?");
        assert_eq!(file_after(&secret), "Deleted once stored");
    }
}
