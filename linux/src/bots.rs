//! A bot's sheets, as the Mac app's: a person's switches, opened from their row on the bot's
//! page, and the bot's instructions and memory.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use herder_protocol::{
    BotFact, BotId, BotKind, BotPlace, BotUser, CommandBody, CommandResult, FactId, HostId,
    MAX_BOT_INSTRUCTIONS_BYTES, SessionOrigin, Timestamp, UserId,
};

use crate::design::{DestructiveAction, Scope, confirm_destructive};
use crate::integrations::{BotRole, IntegrationsPage};

/// What clearing a bot's memory loses for good.
const CLEARING_LOSS: &str =
    "herder keeps no copy. The bot knows these facts again only if someone tells it.";

/// What a bot remembers, as last asked: `None` while asking.
pub type Facts = Option<Result<Vec<BotFact>, String>>;

/// Where its person wrote to the bot: "DM", or the channel, "#general" on Slack.
pub fn place_label(kind: BotKind, place: &BotPlace) -> String {
    match place {
        BotPlace::Direct => "DM".to_owned(),
        BotPlace::Channel { name } if kind == BotKind::Slack => format!("#{name}"),
        BotPlace::Channel { name } => name.clone(),
        BotPlace::Unknown => String::new(),
    }
}

/// What a bot's task row says before what the task is doing: who wrote, and where.
pub fn origin_line(origin: &SessionOrigin) -> String {
    [origin.by.clone(), place_label(origin.kind, &origin.place)]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The instructions' first line, or "None", for the bot page's Instructions row.
pub fn instructions_summary(instructions: Option<&str>) -> String {
    instructions
        .and_then(|text| text.lines().find(|line| !line.trim().is_empty()))
        .map_or_else(|| "None".to_owned(), |line| line.trim().to_owned())
}

/// "3 facts", for the bot page's Memory row; empty while it is asked.
pub fn memory_summary(facts: &Facts) -> String {
    match facts {
        None => String::new(),
        Some(Err(_)) => "Unavailable".to_owned(),
        Some(Ok(facts)) => match facts.len() {
            0 => "Nothing yet".to_owned(),
            1 => "1 fact".to_owned(),
            n => format!("{n} facts"),
        },
    }
}

/// How long ago `at` was, in words: "just now", "14 min. ago", "3 days ago".
fn ago(at: Timestamp, now: Timestamp) -> String {
    let seconds = now.as_second().saturating_sub(at.as_second()).max(0);
    match seconds {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{} min. ago", seconds / 60),
        3600..86_400 => format!("{} hr. ago", seconds / 3600),
        86_400..172_800 => "yesterday".to_owned(),
        172_800..604_800 => format!("{} days ago", seconds / 86_400),
        604_800..1_209_600 => "last wk.".to_owned(),
        _ => format!("{} wk. ago", seconds / 604_800),
    }
}

/// Where and when a fact was learned: "Learned from Ada in #general, 3 days ago".
pub fn learned(fact: &BotFact, now: Timestamp) -> String {
    let place = match &fact.place {
        Some(BotPlace::Channel { name }) => format!("in #{name}"),
        Some(BotPlace::Direct) => "in a direct message".to_owned(),
        None | Some(BotPlace::Unknown) => String::new(),
    };
    let what = if fact.thread.is_none() && fact.by.is_none() {
        "Added by an owner".to_owned()
    } else {
        let mut parts = vec!["Learned".to_owned()];
        if let Some(by) = &fact.by {
            parts.push(format!("from {by}"));
        }
        if !place.is_empty() {
            parts.push(place);
        }
        parts.join(" ")
    };
    format!("{what}, {}", ago(fact.learned_at, now))
}

/// What is wrong with instructions, if anything: that they are over the limit.
fn instructions_problem(text: &str) -> Option<String> {
    let bytes = text.len();
    (bytes > MAX_BOT_INSTRUCTIONS_BYTES).then(|| {
        format!(
            "{} bytes over the {} KB limit.",
            bytes - MAX_BOT_INSTRUCTIONS_BYTES,
            MAX_BOT_INSTRUCTIONS_BYTES / 1024
        )
    })
}

/// A sheet: a header with its title and subtitle, its content scrolling, and a bar of
/// buttons under it.
fn sheet(
    title: &str,
    subtitle: &str,
    content: &impl IsA<gtk::Widget>,
    bar: &gtk::Box,
) -> adw::Dialog {
    let header = adw::HeaderBar::builder()
        .title_widget(&adw::WindowTitle::new(title, subtitle))
        .build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(content));
    bar.set_margin_top(12);
    bar.set_margin_bottom(12);
    bar.set_margin_start(18);
    bar.set_margin_end(18);
    view.add_bottom_bar(bar);
    adw::Dialog::builder()
        .title(title)
        .content_width(520)
        .child(&view)
        .build()
}

/// A person's switches on a bot, the herder user they act as, and removing them. Each change
/// applies as made.
// screen: bot-person
pub fn person_sheet(
    page: &IntegrationsPage,
    host_id: &HostId,
    bot_id: &BotId,
    person: &str,
) -> Option<adw::Dialog> {
    let bot = page.bot(host_id, bot_id)?;
    let user = bot
        .allow
        .iter()
        .find(|u| u.external_user_id == person)?
        .clone();
    let name = user.display_name.clone();
    let current = {
        let page = page.clone();
        let (host, id, person) = (host_id.clone(), bot_id.clone(), person.to_owned());
        move || {
            page.bot(&host, &id)
                .and_then(|bot| bot.allow.into_iter().find(|u| u.external_user_id == person))
        }
    };
    let change = {
        let page = page.clone();
        let (host, id, person) = (host_id.clone(), bot_id.clone(), person.to_owned());
        move |apply: &dyn Fn(&mut BotUser)| {
            page.change(&host, &id, |bot| {
                if let Some(user) = bot.allow.iter_mut().find(|u| u.external_user_id == person) {
                    apply(user);
                }
            });
        }
    };
    let change = Rc::new(change);

    let role = gtk::Label::builder()
        .label(format!("Role: {}", BotRole::of(&user).label()))
        .xalign(0.0)
        .hexpand(true)
        .build();
    role.add_css_class("dim-label");
    role.add_css_class("caption");

    let switches = adw::PreferencesGroup::new();
    let rows = [
        (
            "Message the bot directly".to_owned(),
            format!("{name}’s DMs to {} start sessions", bot.name),
        ),
        (
            "Mention it in channels".to_owned(),
            format!("@{} in a channel starts a thread", bot.name),
        ),
        (
            "Approve requests".to_owned(),
            "May press Allow when an agent asks".to_owned(),
        ),
        (
            "Get notified".to_owned(),
            "A DM when a session waits for them or fails".to_owned(),
        ),
        (
            "Manage the bot".to_owned(),
            format!(
                "May bind channels to projects and change {}’s memory from chat",
                bot.name
            ),
        ),
    ];
    for (at, (title, subtitle)) in rows.into_iter().enumerate() {
        let row = adw::SwitchRow::builder()
            .title(glib::markup_escape_text(&title))
            .subtitle(glib::markup_escape_text(&subtitle))
            .active(*flag(&mut user.clone(), at))
            .build();
        let (change, current, role) = (change.clone(), current.clone(), role.clone());
        row.connect_active_notify(move |row| {
            let on = row.is_active();
            if current().is_some_and(|mut user| *flag(&mut user, at) == on) {
                return;
            }
            change(&|user| *flag(user, at) = on);
            if let Some(user) = current() {
                role.set_label(&format!("Role: {}", BotRole::of(&user).label()));
            }
        });
        switches.add(&row);
    }

    // The herder user they act as: none, or one of the machine's people.
    let linked = adw::PreferencesGroup::new();
    let people: Rc<RefCell<Vec<(UserId, String)>>> = Rc::default();
    if let Some(id) = &user.user_id {
        people.borrow_mut().push((id.clone(), id.to_string()));
    }
    let labels = || {
        let mut labels = vec!["None".to_owned()];
        labels.extend(people.borrow().iter().map(|(_, name)| name.clone()));
        labels
    };
    let names = labels();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let pick = adw::ComboRow::builder()
        .title("herder user")
        .subtitle(glib::markup_escape_text(&format!(
            "Agents run herder commands for {name}’s prompts with this user’s role"
        )))
        .subtitle_lines(0)
        .model(&gtk::StringList::new(&names))
        .selected(u32::from(user.user_id.is_some()))
        .build();
    let filling = Rc::new(Cell::new(false));
    {
        let (change, people, filling) = (change.clone(), people.clone(), filling.clone());
        pick.connect_selected_notify(move |pick| {
            if filling.get() {
                return;
            }
            let picked = (pick.selected() as usize)
                .checked_sub(1)
                .and_then(|at| people.borrow().get(at).map(|(id, _)| id.clone()));
            change(&|user| user.user_id = picked.clone());
        });
    }
    linked.add(&pick);
    if let Some(reply) = page.send(host_id, CommandBody::ListPeople) {
        let (pick, people, filling) = (pick.clone(), people.clone(), filling.clone());
        let linked_to = user.user_id.clone();
        glib::spawn_future_local(async move {
            let Ok(CommandResult::People { people: listed }) = reply.await else {
                return;
            };
            let mut found: Vec<(UserId, String)> = listed
                .into_iter()
                .map(|p| (UserId::new(p.person_id.as_str()), p.name))
                .collect();
            // One the machine no longer has keeps their id.
            if let Some(id) = &linked_to
                && !found.iter().any(|(known, _)| known == id)
            {
                found.push((id.clone(), id.to_string()));
            }
            let at = linked_to
                .as_ref()
                .and_then(|id| found.iter().position(|(known, _)| known == id))
                .map_or(0, |at| at + 1);
            *people.borrow_mut() = found;
            let mut labels = vec!["None".to_owned()];
            labels.extend(people.borrow().iter().map(|(_, name)| name.clone()));
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            filling.set(true);
            pick.set_model(Some(&gtk::StringList::new(&labels)));
            pick.set_selected(at as u32);
            filling.set(false);
        });
    }

    let content = gtk::Box::new(gtk::Orientation::Vertical, 18);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(18);
    content.set_margin_end(18);
    content.append(&switches);
    content.append(&linked);
    content.append(&role);

    let remove = gtk::Button::with_label("Remove…");
    remove.add_css_class("destructive-action");
    let done = gtk::Button::with_label("Done");
    done.add_css_class("suggested-action");
    let gap = gtk::Box::builder().hexpand(true).build();
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    bar.append(&remove);
    bar.append(&gap);
    bar.append(&done);
    let dialog = sheet(&name, person, &content, &bar);
    let closing = dialog.clone();
    done.connect_clicked(move |_| {
        closing.close();
    });
    let closing = dialog.clone();
    let page = page.clone();
    let (host, id, person) = (host_id.clone(), bot_id.clone(), person.to_owned());
    let bot_name = bot.name.clone();
    let machine = page.machine_name(host_id);
    remove.connect_clicked(move |button| {
        let removal = DestructiveAction {
            verb: "Remove".to_owned(),
            object: "person".to_owned(),
            identity: name.clone(),
            detail: person.clone(),
            scope: Scope::Bot(bot_name.clone(), machine.clone()),
            preposition: "from".to_owned(),
            consequences: vec![format!(
                "{name} can no longer start sessions or approve requests through {bot_name}."
            )],
            recovery: Some(format!("Add them again with member ID {person}.")),
            irreversible: None,
        };
        let (closing, page, host, id, person) = (
            closing.clone(),
            page.clone(),
            host.clone(),
            id.clone(),
            person.clone(),
        );
        confirm_destructive(button, &removal, move || {
            closing.close();
            page.change(&host, &id, |bot| {
                bot.allow.retain(|u| u.external_user_id != person);
            });
        });
    });
    Some(dialog)
}

/// One of a person's five switches, by its place on the sheet.
fn flag(user: &mut BotUser, at: usize) -> &mut bool {
    match at {
        0 => &mut user.dm,
        1 => &mut user.channels,
        2 => &mut user.approve,
        3 => &mut user.notify,
        _ => &mut user.owner,
    }
}

/// Asks the machine `command` about the bot's memory; what it holds after.
fn ask_memory(
    page: &IntegrationsPage,
    host_id: &HostId,
    command: CommandBody,
) -> Option<impl Future<Output = Result<Vec<BotFact>, String>> + use<>> {
    let reply = page.send(host_id, command)?;
    Some(async move {
        match reply.await? {
            CommandResult::BotMemory { memory, .. } => Ok(memory.facts),
            _ => Err("the machine did not say what the bot remembers".to_owned()),
        }
    })
}

/// Asks the machine what the bot remembers, for its page's row.
pub fn reload_memory(page: &IntegrationsPage, host_id: &HostId, bot_id: &BotId) {
    let Some(asked) = ask_memory(
        page,
        host_id,
        CommandBody::GetBotMemory {
            bot_id: bot_id.clone(),
        },
    ) else {
        return;
    };
    let page = page.clone();
    let (host, id) = (host_id.clone(), bot_id.clone());
    glib::spawn_future_local(async move {
        page.set_memory(&host, &id, Some(asked.await));
    });
}

/// A bot's instructions and memory, as one sheet: the instructions its owners write, then the
/// facts it keeps, each edited in place or deleted, with where it was learned.
// screen: bot-knowledge
#[derive(Clone)]
pub struct KnowledgeSheet {
    page: IntegrationsPage,
    host_id: HostId,
    bot_id: BotId,
    memory: adw::PreferencesGroup,
    rows: Rc<RefCell<Vec<gtk::Widget>>>,
    /// The fact being edited.
    editing: Rc<RefCell<Option<FactId>>>,
    error: gtk::Label,
    clear: gtk::Button,
}

impl KnowledgeSheet {
    pub fn open(page: &IntegrationsPage, host_id: &HostId, bot_id: &BotId) -> Option<adw::Dialog> {
        let bot = page.bot(host_id, bot_id)?;
        let saved = Rc::new(RefCell::new(bot.instructions.clone().unwrap_or_default()));

        // Instructions.
        let instructions = adw::PreferencesGroup::builder()
            .title("Instructions")
            .build();
        let text = gtk::TextView::builder()
            .wrap_mode(gtk::WrapMode::WordChar)
            .top_margin(10)
            .bottom_margin(10)
            .left_margin(12)
            .right_margin(12)
            .accepts_tab(false)
            .build();
        text.buffer().set_text(&saved.borrow());
        let field = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .min_content_height(110)
            .max_content_height(280)
            .propagate_natural_height(true)
            .child(&text)
            .build();
        field.add_css_class("card");
        field.set_overflow(gtk::Overflow::Hidden);
        instructions.add(&field);
        let hint = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .hexpand(true)
            .build();
        hint.add_css_class("caption");
        let revert = gtk::Button::with_label("Revert");
        let save = gtk::Button::with_label("Save");
        save.add_css_class("suggested-action");
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        line.set_margin_top(6);
        line.append(&hint);
        line.append(&revert);
        line.append(&save);
        instructions.add(&line);
        let show =
            {
                let (text, saved, hint, revert, save) = (
                    text.clone(),
                    saved.clone(),
                    hint.clone(),
                    revert.clone(),
                    save.clone(),
                );
                move || {
                    let buffer = text.buffer();
                    let now = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
                    let problem = instructions_problem(&now);
                    hint.set_label(problem.as_deref().unwrap_or(
                        "Markdown. Every new session the bot starts is told these first.",
                    ));
                    hint.set_css_classes(if problem.is_some() {
                        &["caption", "error"]
                    } else {
                        &["caption", "dim-label"]
                    });
                    let changed = now.as_str() != saved.borrow().as_str();
                    revert.set_visible(changed);
                    save.set_visible(changed);
                    save.set_sensitive(problem.is_none());
                }
            };
        show();
        let shown = show.clone();
        text.buffer().connect_changed(move |_| shown());
        {
            let (text, saved) = (text.clone(), saved.clone());
            revert.connect_clicked(move |_| text.buffer().set_text(&saved.borrow()));
        }
        {
            let (text, saved, page, show) =
                (text.clone(), saved.clone(), page.clone(), show.clone());
            let (host, id) = (host_id.clone(), bot_id.clone());
            save.connect_clicked(move |_| {
                let buffer = text.buffer();
                let now = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
                if instructions_problem(&now).is_some() {
                    return;
                }
                let trimmed = now.trim().to_owned();
                *saved.borrow_mut() = trimmed.clone();
                buffer.set_text(&trimmed);
                page.change(&host, &id, |bot| {
                    bot.instructions = (!trimmed.is_empty()).then_some(trimmed);
                });
                show();
            });
        }

        let memory = adw::PreferencesGroup::builder().title("Memory").build();
        let error = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .visible(false)
            .build();
        error.add_css_class("error");
        error.add_css_class("caption");

        let content = gtk::Box::new(gtk::Orientation::Vertical, 18);
        content.set_margin_top(12);
        content.set_margin_bottom(12);
        content.set_margin_start(18);
        content.set_margin_end(18);
        content.append(&instructions);
        content.append(&memory);
        content.append(&error);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&content)
            .build();

        let footnote = gtk::Label::builder()
            .label("People can also tell the bot to remember or forget things in chat.")
            .xalign(0.0)
            .wrap(true)
            .hexpand(true)
            .build();
        footnote.add_css_class("caption");
        footnote.add_css_class("dim-label");
        let clear = gtk::Button::with_label("Clear Memory…");
        clear.add_css_class("destructive-action");
        let done = gtk::Button::with_label("Done");
        done.add_css_class("suggested-action");
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        bar.append(&footnote);
        bar.append(&clear);
        bar.append(&done);
        let machine = page.machine_name(host_id);
        let dialog = sheet(
            "Instructions & memory",
            &format!("{} on {machine}", bot.name),
            &scroll,
            &bar,
        );
        dialog.set_content_height(680);
        let closing = dialog.clone();
        done.connect_clicked(move |_| {
            closing.close();
        });

        let this = Self {
            page: page.clone(),
            host_id: host_id.clone(),
            bot_id: bot_id.clone(),
            memory,
            rows: Rc::default(),
            editing: Rc::default(),
            error,
            clear: clear.clone(),
        };
        let clearing = this.clone();
        let name = bot.name.clone();
        clear.connect_clicked(move |button| {
            let count = match clearing.facts() {
                Some(Ok(facts)) => facts.len(),
                _ => 0,
            };
            let removal = DestructiveAction {
                verb: "Delete".to_owned(),
                object: "the memory of bot".to_owned(),
                identity: name.clone(),
                detail: String::new(),
                scope: Scope::Machine(machine.clone()),
                preposition: "from".to_owned(),
                consequences: vec![if count == 1 {
                    "The 1 fact it remembers. Its instructions stay.".to_owned()
                } else {
                    format!("All {count} facts it remembers. Its instructions stay.")
                }],
                recovery: None,
                irreversible: Some(CLEARING_LOSS.to_owned()),
            };
            let clearing = clearing.clone();
            confirm_destructive(button, &removal, move || {
                clearing.run(CommandBody::ClearBotMemory {
                    bot_id: clearing.bot_id.clone(),
                });
            });
        });
        this.draw();
        this.run(CommandBody::GetBotMemory {
            bot_id: bot_id.clone(),
        });
        Some(dialog)
    }

    fn facts(&self) -> Facts {
        self.page.memory(&self.host_id, &self.bot_id)
    }

    /// Sends a command about the memory, then draws what it holds after; a refusal shows
    /// under it, the memory as it was.
    fn run(&self, command: CommandBody) {
        let Some(asked) = ask_memory(&self.page, &self.host_id, command) else {
            return;
        };
        self.error.set_visible(false);
        let this = self.clone();
        glib::spawn_future_local(async move {
            match asked.await {
                Ok(facts) => {
                    this.editing.take();
                    this.page
                        .set_memory(&this.host_id, &this.bot_id, Some(Ok(facts)));
                }
                Err(why) => {
                    if this.facts().is_none() {
                        this.page
                            .set_memory(&this.host_id, &this.bot_id, Some(Err(why)));
                    } else {
                        this.error.set_label(&why);
                        this.error.set_visible(true);
                    }
                }
            }
            this.draw();
        });
    }

    /// Draws the memory afresh.
    fn draw(&self) {
        for row in self.rows.borrow_mut().drain(..) {
            self.memory.remove(&row);
        }
        let facts = self.facts();
        let list = match &facts {
            Some(Ok(facts)) => facts.as_slice(),
            _ => &[],
        };
        self.memory.set_title(&if list.is_empty() {
            "Memory".to_owned()
        } else {
            format!("Memory · {}", list.len())
        });
        self.clear.set_sensitive(!list.is_empty());
        let mut rows: Vec<gtk::Widget> = Vec::new();
        match &facts {
            None => {
                let row = adw::ActionRow::new();
                let spinner = gtk::Spinner::builder().spinning(true).build();
                row.add_prefix(&spinner);
                rows.push(row.upcast());
            }
            Some(Err(why)) => {
                let row = adw::ActionRow::builder()
                    .title(glib::markup_escape_text(why))
                    .title_lines(0)
                    .build();
                row.add_css_class("error");
                rows.push(row.upcast());
            }
            Some(Ok(facts)) => {
                if facts.is_empty() {
                    let row = adw::ActionRow::builder()
                        .title(
                            "Nothing yet. The bot saves what future conversations need as it \
                             learns it.",
                        )
                        .title_lines(0)
                        .build();
                    row.add_css_class("dim-label");
                    rows.push(row.upcast());
                }
                let now = Timestamp::now();
                let editing = self.editing.borrow().clone();
                for fact in facts {
                    rows.push(if editing.as_ref() == Some(&fact.id) {
                        self.editing_row(fact).upcast()
                    } else {
                        self.fact_row(fact, now).upcast()
                    });
                }
                let add = adw::EntryRow::builder()
                    .title("Add a fact, such as who leads a team")
                    .show_apply_button(true)
                    .build();
                let adding = self.clone();
                add.connect_apply(move |row| {
                    let text = row.text().trim().to_owned();
                    if text.is_empty() {
                        return;
                    }
                    adding.run(CommandBody::SetBotFact {
                        bot_id: adding.bot_id.clone(),
                        fact_id: None,
                        text,
                    });
                });
                rows.push(add.upcast());
            }
        }
        for row in &rows {
            self.memory.add(row);
        }
        *self.rows.borrow_mut() = rows;
    }

    fn fact_row(&self, fact: &BotFact, now: Timestamp) -> adw::ActionRow {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&fact.text))
            .title_lines(0)
            .subtitle(glib::markup_escape_text(&learned(fact, now)))
            .build();
        if let Some(url) = fact.thread.as_ref().and_then(|t| t.url.as_ref()) {
            let open = gtk::LinkButton::builder()
                .label("Open thread")
                .uri(url)
                .valign(gtk::Align::Center)
                .build();
            row.add_suffix(&open);
        }
        let edit = gtk::Button::builder()
            .icon_name("document-edit-symbolic")
            .tooltip_text("Edit")
            .valign(gtk::Align::Center)
            .build();
        edit.add_css_class("flat");
        let editing = self.clone();
        let id = fact.id.clone();
        edit.connect_clicked(move |_| {
            *editing.editing.borrow_mut() = Some(id.clone());
            editing.draw();
        });
        row.add_suffix(&edit);
        let delete = gtk::Button::builder()
            .icon_name("user-trash-symbolic")
            .tooltip_text("Delete")
            .valign(gtk::Align::Center)
            .build();
        delete.add_css_class("flat");
        let deleting = self.clone();
        let id = fact.id.clone();
        let text = fact.text.clone();
        delete.connect_clicked(move |button| {
            let Some(bot) = deleting.page.bot(&deleting.host_id, &deleting.bot_id) else {
                return;
            };
            let short = if text.chars().count() > 60 {
                format!("{}…", text.chars().take(60).collect::<String>().trim_end())
            } else {
                text.clone()
            };
            let removal = DestructiveAction {
                verb: "Delete".to_owned(),
                object: "fact".to_owned(),
                identity: format!("“{short}”"),
                detail: String::new(),
                scope: Scope::Bot(
                    bot.name.clone(),
                    deleting.page.machine_name(&deleting.host_id),
                ),
                preposition: "from".to_owned(),
                consequences: vec![format!(
                    "What new conversations with {} know of it.",
                    bot.name
                )],
                recovery: Some("Add it again under Memory, or tell the bot in chat.".to_owned()),
                irreversible: None,
            };
            let (deleting, id) = (deleting.clone(), id.clone());
            confirm_destructive(button, &removal, move || {
                deleting.run(CommandBody::DeleteBotFact {
                    bot_id: deleting.bot_id.clone(),
                    fact_id: id.clone(),
                });
            });
        });
        row.add_suffix(&delete);
        row
    }

    fn editing_row(&self, fact: &BotFact) -> adw::EntryRow {
        let row = adw::EntryRow::builder()
            .title("Fact")
            .text(&fact.text)
            .show_apply_button(true)
            .build();
        let cancel = gtk::Button::builder()
            .label("Cancel")
            .valign(gtk::Align::Center)
            .build();
        cancel.add_css_class("flat");
        let cancelling = self.clone();
        cancel.connect_clicked(move |_| {
            cancelling.editing.take();
            cancelling.draw();
        });
        row.add_suffix(&cancel);
        let saving = self.clone();
        let id = fact.id.clone();
        row.connect_apply(move |row| {
            saving.run(CommandBody::SetBotFact {
                bot_id: saving.bot_id.clone(),
                fact_id: Some(id.clone()),
                text: row.text().trim().to_owned(),
            });
        });
        row
    }
}

#[cfg(test)]
mod tests {
    use herder_protocol::ThreadLink;

    use super::*;

    fn fact(by: Option<&str>, place: Option<BotPlace>) -> BotFact {
        BotFact {
            id: FactId::new("f1"),
            text: "Ada leads payments".to_owned(),
            learned_at: Timestamp::from_second(1_000_000).expect("a time"),
            thread: by.map(|_| ThreadLink {
                kind: BotKind::Slack,
                bot_id: BotId::new("ops"),
                channel_id: "C1".to_owned(),
                thread_id: "1.2".to_owned(),
                url: None,
            }),
            place,
            by: by.map(str::to_owned),
        }
    }

    #[test]
    fn a_fact_says_where_and_when_it_was_learned() {
        let now = Timestamp::from_second(1_000_000 + 14 * 60).expect("a time");
        let channel = Some(BotPlace::Channel {
            name: "infra".to_owned(),
        });
        assert_eq!(
            learned(&fact(Some("Ada"), channel), now),
            "Learned from Ada in #infra, 14 min. ago"
        );
        assert_eq!(
            learned(&fact(Some("Sam"), Some(BotPlace::Direct)), now),
            "Learned from Sam in a direct message, 14 min. ago"
        );
        assert_eq!(
            learned(&fact(None, None), now),
            "Added by an owner, 14 min. ago"
        );
    }

    #[test]
    fn the_knowledge_rows_say_what_each_holds() {
        assert_eq!(instructions_summary(None), "None");
        assert_eq!(
            instructions_summary(Some("\nBe brief.\nAnswer in English.")),
            "Be brief."
        );
        assert_eq!(memory_summary(&None), "");
        assert_eq!(memory_summary(&Some(Ok(Vec::new()))), "Nothing yet");
        assert_eq!(memory_summary(&Some(Ok(vec![fact(None, None)]))), "1 fact");
        assert_eq!(memory_summary(&Some(Err("gone".to_owned()))), "Unavailable");
        assert_eq!(
            instructions_problem(&"x".repeat(MAX_BOT_INSTRUCTIONS_BYTES + 3)).as_deref(),
            Some("3 bytes over the 8 KB limit.")
        );
    }

    #[test]
    fn a_bot_session_says_who_wrote_and_where() {
        let origin = |kind, place| SessionOrigin {
            bot_id: BotId::new("ops"),
            kind,
            by: "Sam".to_owned(),
            place,
        };
        let general = BotPlace::Channel {
            name: "general".to_owned(),
        };
        assert_eq!(
            origin_line(&origin(BotKind::Slack, BotPlace::Direct)),
            "Sam · DM"
        );
        assert_eq!(
            origin_line(&origin(BotKind::Slack, general.clone())),
            "Sam · #general"
        );
        assert_eq!(
            origin_line(&origin(BotKind::Telegram, general)),
            "Sam · general"
        );
    }
}
