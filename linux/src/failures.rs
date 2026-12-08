//! A failed turn, or the same failure repeated with no turn completed between, as the Mac's
//! `FailureCard`: while it stands the transcript shows it as a card with its fix, and once it
//! is over, as a quiet line.

use std::collections::HashSet;
use std::rc::Rc;

use adw::prelude::*;
use herder_protocol::{
    Account, AccountId, ErrorClass, Item, ItemBody, Provider, SessionStatus, Timestamp,
};

use crate::session::Entry;
use crate::transcript::{hbox, vbox};

/// How a failure came to be over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// A later turn completed.
    Resumed,
    /// A later prompt started another turn.
    Retried,
    /// The user closed the card.
    Dismissed,
    /// The session moved to another account or provider.
    Switched,
    /// A different failure came after it.
    Superseded,
}

/// A failure as the transcript shows it, at the last of its repeats.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub class: ErrorClass,
    pub message: String,
    /// How many turns failed this way in a row.
    pub count: usize,
    /// What the last of those turns was asked, to send again.
    pub prompt: Option<String>,
    pub resolution: Option<Resolution>,
}

/// A failure's message in a line, as the Mac's `TurnFailure.summary`.
pub fn summary(class: ErrorClass, message: &str) -> String {
    let parts: Vec<&str> = message.split(" · ").map(str::trim).collect();
    match class {
        ErrorClass::LimitReached => {
            let reset = parts.iter().find_map(|part| {
                part.to_lowercase()
                    .find("resets ")
                    .map(|at| part[at..].to_owned())
            });
            ["usage limit reached".to_owned()]
                .into_iter()
                .chain(reset)
                .collect::<Vec<_>>()
                .join(" · ")
        }
        ErrorClass::Auth => "the account needs signing in again".to_owned(),
        ErrorClass::Unreachable => "the account's endpoint could not be reached".to_owned(),
        ErrorClass::Transient | ErrorClass::Fatal => {
            let first = parts.first().copied().unwrap_or(message);
            let sentence = first.lines().next().unwrap_or(first);
            if sentence.chars().count() > 100 {
                format!("{}…", sentence.chars().take(99).collect::<String>())
            } else {
                sentence.to_owned()
            }
        }
    }
}

/// The failure the entry at `at` shows, if it is a failure: `None` too for one a later repeat
/// folds in. `dismissed` when the user closed its card.
pub fn failure(entries: &[Entry], at: usize, dismissed: bool) -> Option<Failure> {
    let Entry::TurnFailed { class, message } = entries.get(at)? else {
        return None;
    };
    let repeats = |entry: &Entry| match entry {
        Entry::TurnFailed {
            class: c,
            message: m,
        } => c == class && summary(*c, m) == summary(*class, message),
        _ => false,
    };
    // A repeat after it, with no turn completed between, carries it.
    for entry in &entries[at + 1..] {
        match entry {
            Entry::TurnEnded { .. } => break,
            entry if repeats(entry) => return None,
            Entry::TurnFailed { .. } => break,
            _ => {}
        }
    }
    let mut count = 1;
    for entry in entries[..at].iter().rev() {
        match entry {
            Entry::TurnEnded { .. } => break,
            entry if repeats(entry) => count += 1,
            Entry::TurnFailed { .. } => break,
            _ => {}
        }
    }
    let prompt = entries[..at].iter().rev().find_map(|entry| match entry {
        Entry::Item(Item {
            body: ItemBody::UserMessage { text, .. },
            ..
        }) => Some(text.clone()),
        _ => None,
    });
    let later = entries[at + 1..].iter().find_map(|entry| match entry {
        Entry::TurnEnded { .. } => Some(Resolution::Resumed),
        Entry::Switch(_) => Some(Resolution::Switched),
        Entry::TurnFailed { .. } => Some(Resolution::Superseded),
        Entry::Item(Item {
            body: ItemBody::UserMessage { .. },
            ..
        }) => Some(Resolution::Retried),
        _ => None,
    });
    Some(Failure {
        class: *class,
        message: message.clone(),
        count,
        prompt,
        resolution: later.or(dismissed.then_some(Resolution::Dismissed)),
    })
}

impl Failure {
    /// The quiet line the failure reads as once it is over, "×N" when it repeated.
    pub fn line(&self) -> String {
        let summary = summary(self.class, &self.message);
        let text = match (self.class, self.resolution) {
            (ErrorClass::Auth, Some(Resolution::Resumed)) => "Signed in again · resumed".to_owned(),
            (_, Some(Resolution::Switched)) => {
                format!("Turn failed: {summary} · continued on another account")
            }
            (_, Some(Resolution::Retried)) => format!("Turn failed: {summary} · retried"),
            _ => format!("Turn failed: {summary}"),
        };
        if self.count > 1 {
            format!("{text} ×{}", self.count)
        } else {
            text
        }
    }
}

/// Where the session stands, as far as a card goes.
#[derive(Clone, Debug)]
pub struct Situation {
    pub status: SessionStatus,
    /// When the machine runs the turn again, while it waits for a limit to reset.
    pub retry_at: Option<Timestamp>,
    /// The accounts on the session's machine.
    pub accounts: Vec<Account>,
    pub machine: String,
    /// The provider and account the session runs on.
    pub provider: Option<Provider>,
    pub account_id: Option<AccountId>,
    /// The failures, by entry, whose card the user closed.
    pub dismissed: HashSet<usize>,
    /// The failures, by entry, the user chose to wait out.
    pub waiting: HashSet<usize>,
}

/// What a card offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Moves the session to the provider's account with the most room.
    ContinueOn(AccountId, String),
    /// The machine runs the turn again once the limit resets.
    Wait(Timestamp),
    /// Sends the failed turn's prompt again.
    Retry,
    /// Shows the error as the provider said it.
    Details,
}

/// What a standing failure's card says and offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    /// Whether it is a usage limit, drawn with an hourglass rather than as an error.
    pub limit: bool,
    /// Whether it is the agent's problem rather than the account's, drawn in red.
    pub problem: bool,
    pub title: String,
    pub message: String,
    pub actions: Vec<Action>,
}

/// The provider's other account with the most room: not used up, a fallback one only when no
/// other has room.
pub fn alternative<'a>(
    account_id: Option<&AccountId>,
    provider: Option<&Provider>,
    accounts: &'a [Account],
) -> Option<&'a Account> {
    let busiest = |a: &Account| a.usage.iter().map(|w| w.used_percent).fold(0.0, f64::max);
    let candidates: Vec<&Account> = accounts
        .iter()
        .filter(|a| {
            Some(&a.provider) == provider
                && Some(&a.account_id) != account_id
                && a.needs_login.is_none()
                && busiest(a) < 100.0
        })
        .collect();
    let rotating: Vec<&Account> = candidates.iter().copied().filter(|a| !a.fallback).collect();
    let pool = if rotating.is_empty() {
        candidates
    } else {
        rotating
    };
    pool.into_iter()
        .min_by(|a, b| busiest(a).total_cmp(&busiest(b)))
}

/// A local time, with the date unless it is today.
pub fn time(at: Timestamp) -> String {
    let (Ok(then), Ok(now)) = (
        gtk::glib::DateTime::from_unix_local(at.as_second()),
        gtk::glib::DateTime::now_local(),
    ) else {
        return String::new();
    };
    let format = if then.ymd() == now.ymd() {
        "%-H:%M"
    } else {
        "%b %-d, %-H:%M"
    };
    then.format(format)
        .map(|t| t.to_string())
        .unwrap_or_default()
}

impl Card {
    pub fn new(failure: &Failure, cx: &Situation) -> Self {
        let provider = cx.provider.as_ref().map_or_else(
            || "The provider".to_owned(),
            |provider| {
                herder_client_core::catalog_entry(provider).map_or_else(
                    || provider.as_str().to_owned(),
                    |entry| entry.display_name.to_owned(),
                )
            },
        );
        let account = cx
            .accounts
            .iter()
            .find(|a| Some(&a.account_id) == cx.account_id.as_ref());
        let name = account.map_or_else(
            || {
                cx.account_id
                    .as_ref()
                    .map_or("its", |id| id.as_str())
                    .to_owned()
            },
            |a| {
                if a.label.is_empty() {
                    a.account_id.as_str().to_owned()
                } else {
                    a.label.clone()
                }
            },
        );
        let other =
            alternative(cx.account_id.as_ref(), cx.provider.as_ref(), &cx.accounts).map(|a| {
                let label = if a.label.is_empty() {
                    a.account_id.as_str().to_owned()
                } else {
                    a.label.clone()
                };
                Action::ContinueOn(a.account_id.clone(), label)
            });
        // The other account by name, in the message, which wraps: its button says "Switch account".
        let other_name = other.as_ref().map(|action| match action {
            Action::ContinueOn(_, label) => label.clone(),
            _ => String::new(),
        });
        let retry = failure.prompt.as_ref().map(|_| Action::Retry);
        let summary = summary(failure.class, &failure.message);
        let (limit, problem, title, message, actions) = match failure.class {
            ErrorClass::Auth => (
                false,
                false,
                format!("{provider} signed out the {name} account on {}", cx.machine),
                format!(
                    "Messages you send now wait until the account works again.{} Ask the machine’s owner to sign it in again.",
                    other_name
                        .as_ref()
                        .map_or(String::new(), |name| format!(" Or continue on {name} now."))
                ),
                [other, Some(Action::Details)]
                    .into_iter()
                    .flatten()
                    .collect(),
            ),
            ErrorClass::LimitReached => {
                let title = format!("{provider} usage limit reached on the {name} account");
                match cx.retry_at {
                    Some(at) if cx.status == SessionStatus::WaitingForCapacity => (
                        true,
                        false,
                        title,
                        format!(
                            "It resets at {}. Your message sends then{}",
                            time(at),
                            other_name.as_ref().map_or(".".to_owned(), |name| format!(
                                ", or continue on {name} now."
                            ))
                        ),
                        [Some(Action::Wait(at)), other, Some(Action::Details)]
                            .into_iter()
                            .flatten()
                            .collect(),
                    ),
                    _ => (
                        true,
                        false,
                        title,
                        summary.split(" · ").nth(1).map_or_else(
                            || "It resets later; the provider did not say when.".to_owned(),
                            |reset| format!("It {reset}."),
                        ) + &other_name
                            .as_ref()
                            .map_or(String::new(), |name| format!(" Or continue on {name} now.")),
                        [retry, other, Some(Action::Details)]
                            .into_iter()
                            .flatten()
                            .collect(),
                    ),
                }
            }
            ErrorClass::Unreachable => (
                false,
                true,
                format!("The {name} account’s endpoint could not be reached"),
                format!(
                    "Check that the server it points at is running and reachable from {}{}",
                    cx.machine,
                    other_name
                        .as_ref()
                        .map_or(".".to_owned(), |name| format!(", or continue on {name}."))
                ),
                [retry, other, Some(Action::Details)]
                    .into_iter()
                    .flatten()
                    .collect(),
            ),
            ErrorClass::Transient | ErrorClass::Fatal => (
                false,
                true,
                if failure.class == ErrorClass::Transient {
                    "The turn failed, for now".to_owned()
                } else {
                    "The turn failed".to_owned()
                },
                summary
                    .split_once(". ")
                    .map_or(summary.clone(), |(first, _)| format!("{first}.")),
                [retry, Some(Action::Details)]
                    .into_iter()
                    .flatten()
                    .collect(),
            ),
        };
        Self {
            limit,
            problem,
            title,
            message,
            actions,
        }
    }
}

/// What a card's buttons ask of the session view.
pub enum Asked {
    Close,
    Wait,
    ContinueOn(AccountId, Option<String>),
    Retry(String),
}

/// A standing failure's card: what happened, then its fixes as buttons.
// screen: failure-card
pub fn card(failure: &Failure, card: &Card, ask: Rc<dyn Fn(Asked)>) -> gtk::Box {
    let frame = vbox(10);
    frame.add_css_class("failure-card");
    frame.add_css_class("card");
    frame.add_css_class("ds-callout");
    let top = hbox(10);
    let icon = gtk::Image::from_icon_name(if card.limit {
        "alarm-symbolic"
    } else {
        "dialog-error-symbolic"
    });
    icon.set_valign(gtk::Align::Start);
    icon.add_css_class(if card.problem { "danger" } else { "warning" });
    top.append(&icon);
    let texts = vbox(3);
    texts.set_hexpand(true);
    let heading = hbox(6);
    heading.append(
        &gtk::Label::builder()
            .label(&card.title)
            .wrap(true)
            .xalign(0.0)
            .css_classes(["heading"])
            .build(),
    );
    if failure.count > 1 {
        heading.append(
            &gtk::Label::builder()
                .label(format!("×{}", failure.count))
                .css_classes(["dim-label", "caption", "numeric"])
                .build(),
        );
    }
    texts.append(&heading);
    texts.append(
        &gtk::Label::builder()
            .label(&card.message)
            .wrap(true)
            .xalign(0.0)
            .css_classes(["dim-label"])
            .build(),
    );
    top.append(&texts);
    let close = gtk::Button::builder()
        .icon_name("window-close-symbolic")
        .tooltip_text("Close; it stays in the transcript as a line")
        .css_classes(["flat", "circular"])
        .valign(gtk::Align::Start)
        .build();
    let asked = Rc::clone(&ask);
    close.connect_clicked(move |_| asked(Asked::Close));
    top.append(&close);
    frame.append(&top);

    let details = gtk::Label::builder()
        .label(&failure.message)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .selectable(true)
        .xalign(0.0)
        .css_classes(["failure-details", "monospace", "caption"])
        .visible(false)
        .build();
    let buttons = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .column_spacing(8)
        .row_spacing(8)
        .homogeneous(false)
        .max_children_per_line(6)
        .build();
    for (at, action) in card.actions.iter().enumerate() {
        let (label, prominent) = match action {
            Action::ContinueOn(..) => ("Switch account".to_owned(), false),
            Action::Wait(_) => ("Wait".to_owned(), true),
            Action::Retry => ("Retry".to_owned(), true),
            Action::Details => ("Details".to_owned(), false),
        };
        let kind = match action {
            Action::Details => crate::design::Kind::Ghost,
            _ if prominent && at == 0 => crate::design::Kind::Primary,
            _ => crate::design::Kind::Secondary,
        };
        let button = crate::design::button(&label, kind);
        button.set_halign(gtk::Align::Start);
        let ask = Rc::clone(&ask);
        let details = details.clone();
        let prompt = failure.prompt.clone();
        let limit = card.limit;
        let action = action.clone();
        button.connect_clicked(move |button| match &action {
            Action::ContinueOn(account, _) => {
                // The switch drops the turn waiting for the reset; it runs on the new account.
                ask(Asked::ContinueOn(
                    account.clone(),
                    prompt.clone().filter(|_| limit),
                ));
            }
            Action::Wait(_) => ask(Asked::Wait),
            Action::Retry => {
                if let Some(prompt) = &prompt {
                    ask(Asked::Retry(prompt.clone()));
                }
            }
            Action::Details => {
                let shown = !details.get_visible();
                details.set_visible(shown);
                button.set_label(if shown { "Hide details" } else { "Details" });
            }
        });
        buttons.append(&button);
    }
    frame.append(&buttons);
    frame.append(&details);
    frame
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed(class: ErrorClass, message: &str) -> Entry {
        Entry::TurnFailed {
            class,
            message: message.to_owned(),
        }
    }

    fn ended() -> Entry {
        Entry::TurnEnded {
            took: None,
            interrupted: false,
            account: String::new(),
            model: String::new(),
        }
    }

    #[test]
    fn a_repeated_failure_shows_once_with_its_count_until_a_turn_completes() {
        let limit = "Claude usage limit · your limit resets 11:20pm (Europe/Vilnius)";
        let entries = [
            failed(ErrorClass::LimitReached, limit),
            Entry::Notice {
                text: "retrying".to_owned(),
                attention: false,
            },
            failed(ErrorClass::LimitReached, limit),
        ];
        assert_eq!(failure(&entries, 0, false), None);
        let last = failure(&entries, 2, false).expect("the failure");
        assert_eq!(last.count, 2);
        assert_eq!(last.resolution, None);
        assert_eq!(
            summary(last.class, &last.message),
            "usage limit reached · resets 11:20pm (Europe/Vilnius)"
        );
        let mut over = entries.to_vec();
        over.push(ended());
        let resolved = failure(&over, 2, false).expect("the failure");
        assert_eq!(resolved.resolution, Some(Resolution::Resumed));
        assert_eq!(
            resolved.line(),
            "Turn failed: usage limit reached · resets 11:20pm (Europe/Vilnius) ×2"
        );
        assert_eq!(
            failure(&entries, 2, true).and_then(|f| f.resolution),
            Some(Resolution::Dismissed)
        );
    }

    #[test]
    fn a_limit_card_offers_the_account_with_the_most_room() {
        let account = |id: &str, used: f64| -> Account {
            serde_json::from_value(serde_json::json!({
                "account_id": id, "provider": "claude", "label": id,
                "usage": [{ "window": "five_hour", "used_percent": used }],
            }))
            .expect("an account")
        };
        let failure = Failure {
            class: ErrorClass::LimitReached,
            message: "limit · resets 5pm".to_owned(),
            count: 1,
            prompt: Some("go on".to_owned()),
            resolution: None,
        };
        let cx = Situation {
            status: SessionStatus::Idle,
            accounts: vec![
                account("work", 100.0),
                account("home", 30.0),
                account("spare", 10.0),
            ],
            machine: "box".to_owned(),
            provider: Some(Provider::Claude),
            account_id: Some(AccountId::new("work")),
            retry_at: None,
            dismissed: HashSet::new(),
            waiting: HashSet::new(),
        };
        let card = Card::new(&failure, &cx);
        assert_eq!(card.title, "Claude usage limit reached on the work account");
        assert_eq!(card.message, "It resets 5pm. Or continue on spare now.");
        assert_eq!(
            card.actions,
            [
                Action::Retry,
                Action::ContinueOn(AccountId::new("spare"), "spare".to_owned()),
                Action::Details
            ]
        );
    }
}
