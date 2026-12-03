//! What each of a hub's logins was used for over a period, on every machine, as the Mac app's
//! `HubUsageReport` and `HubUsageSection`: the hub adds it up from the sessions its hosts
//! replicate. One row per login, with what it used next to what is left of its limits; a row
//! opens to its machines, models and days.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use herder_protocol::{
    CommandBody, CommandResult, HostId, HubFailoverTotal, HubUsageTotal, Provider, ProviderLogin,
    Timestamp, UsagePeriod, UsageTotal,
};

use crate::hub_logins::{HubLogins, latest};
use crate::session_view::Sender;

/// What was used: turns, tokens and what they cost.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Amount {
    pub turns: u64,
    pub tokens: u64,
    pub cost_usd: f64,
    pub estimated: bool,
}

impl Amount {
    fn add(&mut self, total: &UsageTotal) {
        self.turns += total.turns;
        self.tokens += total.input + total.output + total.cache_read + total.cache_write;
        self.cost_usd += total.cost_usd;
        self.estimated |= total.cost_estimated;
    }

    /// "1.2M".
    pub fn tokens(&self) -> String {
        let value = self.tokens as f64;
        match self.tokens {
            ..1_000 => self.tokens.to_string(),
            1_000..1_000_000 => format!("{:.1}K", value / 1e3),
            1_000_000..1_000_000_000 => format!("{:.1}M", value / 1e6),
            _ => format!("{:.1}B", value / 1e9),
        }
    }

    /// Dollars to the cent, "≈" in front when estimated.
    pub fn dollars(&self) -> String {
        let value = if self.cost_usd > 0.0 && self.cost_usd < 0.01 {
            "<$0.01".to_owned()
        } else {
            format!("${:.2}", self.cost_usd)
        };
        if self.estimated {
            format!("≈ {value}")
        } else {
            value
        }
    }
}

/// A machine, model or day of a login, with what it used there.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub id: String,
    pub name: String,
    pub amount: Amount,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Login {
    pub pin: String,
    pub provider: Provider,
    /// The owner's name for it, else its name; its pin once the hub no longer holds it.
    pub title: String,
    /// The login as the hub lists it now; `None` for one it no longer holds.
    pub login: Option<ProviderLogin>,
    pub amount: Amount,
    pub limit_hits: u64,
    pub failovers_out: u64,
    pub failovers_in: u64,
    /// Most expensive first.
    pub machines: Vec<Part>,
    pub models: Vec<Part>,
    /// Newest first.
    pub days: Vec<Part>,
}

impl Login {
    /// "3 limit hits · 1 failover off it": what stood out; `None` when nothing did.
    pub fn limits(&self) -> Option<String> {
        let mut parts = Vec::new();
        if self.limit_hits > 0 {
            let s = if self.limit_hits == 1 { "" } else { "s" };
            parts.push(format!("{} limit hit{s}", self.limit_hits));
        }
        if self.failovers_out > 0 {
            let s = if self.failovers_out == 1 { "" } else { "s" };
            parts.push(format!("{} failover{s} off it", self.failovers_out));
        }
        if self.failovers_in > 0 {
            parts.push(format!("{} onto it", self.failovers_in));
        }
        (!parts.is_empty()).then(|| parts.join(" · "))
    }
}

/// A UTC day, `2026-11-26`, as "Thu 26 Nov".
pub fn day(day: &str) -> String {
    format!("{day}T00:00:00Z")
        .parse::<Timestamp>()
        .map(|at| at.strftime("%a %-d %b").to_string())
        .unwrap_or_else(|_| day.to_owned())
}

fn costliest(parts: HashMap<String, Part>) -> Vec<Part> {
    let mut parts: Vec<Part> = parts.into_values().collect();
    parts.sort_by(|a, b| {
        b.amount
            .cost_usd
            .total_cmp(&a.amount.cost_usd)
            .then(b.amount.tokens.cmp(&a.amount.tokens))
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    parts
}

/// Every login the hub holds, and any other with usage in the period; most expensive first,
/// then by title.
pub fn report(
    totals: &[HubUsageTotal],
    failovers: &[HubFailoverTotal],
    logins: &[ProviderLogin],
    host_names: &HashMap<HostId, String>,
) -> Vec<Login> {
    let mut rows: HashMap<String, Login> = HashMap::new();
    let row = |pin: &str, provider: &Provider, login: Option<&ProviderLogin>| Login {
        pin: pin.to_owned(),
        provider: provider.clone(),
        title: login.map_or(pin.to_owned(), |l| {
            l.label.clone().unwrap_or(l.name.clone())
        }),
        login: login.cloned(),
        amount: Amount::default(),
        limit_hits: 0,
        failovers_out: 0,
        failovers_in: 0,
        machines: Vec::new(),
        models: Vec::new(),
        days: Vec::new(),
    };
    for login in logins {
        rows.insert(
            login.pin.clone(),
            row(&login.pin, &login.provider, Some(login)),
        );
    }
    let mut machines: HashMap<String, HashMap<String, Part>> = HashMap::new();
    let mut models: HashMap<String, HashMap<String, Part>> = HashMap::new();
    let mut days: HashMap<String, HashMap<String, Part>> = HashMap::new();
    let part = |id: &str, name: String| Part {
        id: id.to_owned(),
        name,
        amount: Amount::default(),
    };
    for total in totals {
        let pin = &total.pin;
        rows.entry(pin.clone())
            .or_insert_with(|| row(pin, &total.usage.provider, None))
            .amount
            .add(&total.usage);
        let host = total.host_id.to_string();
        machines
            .entry(pin.clone())
            .or_default()
            .entry(host.clone())
            .or_insert_with(|| {
                part(
                    &host,
                    host_names
                        .get(&total.host_id)
                        .cloned()
                        .unwrap_or(host.clone()),
                )
            })
            .amount
            .add(&total.usage);
        let model = if total.usage.model.is_empty() {
            "Default".to_owned()
        } else {
            total.usage.model.clone()
        };
        models
            .entry(pin.clone())
            .or_default()
            .entry(model.clone())
            .or_insert_with(|| part(&model, model.clone()))
            .amount
            .add(&total.usage);
        days.entry(pin.clone())
            .or_default()
            .entry(total.day.clone())
            .or_insert_with(|| part(&total.day, day(&total.day)))
            .amount
            .add(&total.usage);
    }
    for failover in failovers {
        if let Some(row) = rows.get_mut(&failover.pin) {
            row.limit_hits += failover.failovers.limit_hits;
            row.failovers_out += failover.failovers.failovers_out;
            row.failovers_in += failover.failovers.failovers_in;
        }
    }
    let mut logins: Vec<Login> = rows
        .into_values()
        .map(|mut row| {
            row.machines = costliest(machines.remove(&row.pin).unwrap_or_default());
            row.models = costliest(models.remove(&row.pin).unwrap_or_default());
            let mut by_day: Vec<Part> = days
                .remove(&row.pin)
                .unwrap_or_default()
                .into_values()
                .collect();
            by_day.sort_by(|a, b| b.id.cmp(&a.id));
            row.days = by_day;
            row
        })
        .collect();
    logins.sort_by(|a, b| {
        b.amount
            .cost_usd
            .total_cmp(&a.amount.cost_usd)
            .then(b.amount.tokens.cmp(&a.amount.tokens))
            .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    logins
}

/// The periods the Usage tab offers, as it says them.
const PERIODS: [(UsagePeriod, &str); 3] = [
    (UsagePeriod::Day, "24 h"),
    (UsagePeriod::Week, "7 d"),
    (UsagePeriod::ThirtyDays, "30 d"),
];

const ABOUT: &str = "What sessions on every machine used on each of this hub's logins, added up \
                     on the hub from the sessions they back up to it. Dollars are what the \
                     tokens cost at the provider's API prices. The limits are each login's own, \
                     as the provider last reported them.";

/// What a hub added up: each login's usage by host, day and model, and its failovers.
type Totals = (Vec<HubUsageTotal>, Vec<HubFailoverTotal>);

/// A hub's answer to what its logins used over a period. Cheap to clone.
#[derive(Clone)]
pub struct HubUsage {
    state: Rc<RefCell<State>>,
}

struct State {
    hub: HostId,
    sender: Option<Sender>,
    period: UsagePeriod,
    /// `None` while asking.
    answer: Option<Result<Totals, String>>,
    /// The logins opened to their machines, models and days, by pin.
    open: HashSet<String>,
    changed: Option<Rc<dyn Fn()>>,
}

impl HubUsage {
    pub fn new(hub: HostId, sender: Option<Sender>) -> Self {
        Self {
            state: Rc::new(RefCell::new(State {
                hub,
                sender,
                period: UsagePeriod::Week,
                answer: None,
                open: HashSet::new(),
                changed: None,
            })),
        }
    }

    pub fn set_changed(&self, changed: Rc<dyn Fn()>) {
        self.state.borrow_mut().changed = Some(changed);
    }

    /// What is drawn, to draw it again when it changes.
    pub fn key(&self) -> String {
        let state = self.state.borrow();
        format!("{:?} {:?}", state.period, state.answer)
    }

    /// Asks the hub to add its logins' usage up over the period.
    pub fn reload(&self) {
        let (sender, hub, period) = {
            let state = self.state.borrow();
            (state.sender.clone(), state.hub.clone(), state.period)
        };
        let Some(sender) = sender else {
            return;
        };
        let usage = self.clone();
        glib::spawn_future_local(async move {
            let answer = match sender(hub, CommandBody::GetHubUsage { period }).await {
                Ok(CommandResult::HubUsage {
                    totals, failovers, ..
                }) => Ok((totals, failovers)),
                Ok(_) => Err("the hub did not add its logins' usage up".to_owned()),
                Err(err) => Err(err),
            };
            usage.state.borrow_mut().answer = Some(answer);
            let changed = usage.state.borrow().changed.clone();
            if let Some(changed) = changed {
                changed();
            }
        });
    }

    /// Usage by login: the period picker, and a row per login that opens to its machines,
    /// models and days.
    pub fn section(&self, logins: &HubLogins, host_names: &HashMap<HostId, String>) -> gtk::Widget {
        let state = self.state.borrow();
        let group = adw::PreferencesGroup::builder()
            .title("Usage by login")
            .description(ABOUT)
            .build();
        let periods = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        periods.add_css_class("linked");
        periods.set_valign(gtk::Align::Center);
        let mut first: Option<gtk::ToggleButton> = None;
        for (period, label) in PERIODS {
            let button = gtk::ToggleButton::builder()
                .label(label)
                .active(state.period == period)
                .build();
            if let Some(first) = &first {
                button.set_group(Some(first));
            } else {
                first = Some(button.clone());
            }
            let usage = self.clone();
            button.connect_toggled(move |button| {
                if button.is_active() && usage.state.borrow().period != period {
                    {
                        let mut state = usage.state.borrow_mut();
                        state.period = period;
                        state.answer = None;
                    }
                    usage.reload();
                }
            });
            periods.append(&button);
        }
        group.set_header_suffix(Some(&periods));
        let list = logins.list();
        match (&state.answer, &list) {
            (Some(Err(why)), _) | (_, Some(Err(why))) => {
                let label = caption(why);
                label.add_css_class("error");
                group.add(&label);
            }
            (Some(Ok((totals, failovers))), Some(Ok(list))) => {
                let report = report(totals, failovers, list, host_names);
                if report.is_empty() {
                    group.add(&caption(
                        "No logins yet. Add one on the Logins tab, and what sessions use on it \
                         adds up here.",
                    ));
                }
                let now = Timestamp::now();
                for login in &report {
                    group.add(&self.row(login, state.open.contains(&login.pin), now));
                }
            }
            _ => group.add(&gtk::Spinner::builder().spinning(true).build()),
        }
        group.upcast()
    }

    fn row(&self, login: &Login, open: bool, now: Timestamp) -> adw::ExpanderRow {
        let mut title = login.title.clone();
        if login.login.as_ref().is_some_and(|l| l.fallback) {
            title.push_str(" · Fallback");
        }
        if login.login.is_none() {
            title.push_str(" · Removed");
        }
        let mut limits: Vec<String> = Vec::new();
        if let Some(l) = &login.login {
            for (name, label) in [("5-hour", "Session"), ("Weekly", "Weekly")] {
                if let Some(w) = latest(label, &l.usage, now) {
                    let mut said = format!("{name} {}% left", w.percent_left().round());
                    if !w.resets.is_empty() {
                        said.push_str(&format!(" · {}", w.resets));
                    }
                    limits.push(said);
                }
            }
        }
        if limits.is_empty() {
            limits.push(
                if login.login.is_none() {
                    "No longer on the hub"
                } else {
                    "No limits reported"
                }
                .to_owned(),
            );
        }
        limits.extend(login.limits());
        let row = adw::ExpanderRow::builder()
            .title(glib::markup_escape_text(&title))
            .subtitle(glib::markup_escape_text(&format!(
                "{} · {}",
                crate::provider_versions::provider_name(&login.provider),
                limits.join("    ")
            )))
            .expanded(open)
            .build();
        let amount = gtk::Label::new(Some(&if login.amount.turns == 0 {
            "—".to_owned()
        } else {
            format!("{}   {}", login.amount.tokens(), login.amount.dollars())
        }));
        amount.add_css_class("numeric");
        row.add_suffix(&amount);
        for (name, parts) in [
            ("Machines", &login.machines),
            ("Models", &login.models),
            ("Days", &login.days),
        ] {
            let lines = if parts.is_empty() {
                "None in this period".to_owned()
            } else {
                parts
                    .iter()
                    .map(|p| {
                        format!(
                            "{}   {}   {}",
                            p.name,
                            p.amount.tokens(),
                            p.amount.dollars()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            row.add_row(
                &adw::ActionRow::builder()
                    .title(name)
                    .subtitle(glib::markup_escape_text(&lines))
                    .subtitle_lines(0)
                    .build(),
            );
        }
        let (usage, pin) = (self.clone(), login.pin.clone());
        row.connect_expanded_notify(move |row| {
            let mut state = usage.state.borrow_mut();
            if row.is_expanded() {
                state.open.insert(pin.clone());
            } else {
                state.open.remove(&pin);
            }
        });
        row
    }
}

fn caption(text: &str) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .build();
    label.add_css_class("dim-label");
    label
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_adds_up_per_login_most_expensive_first() {
        let total = |pin: &str, host: &str, day: &str, model: &str, cost: f64| -> HubUsageTotal {
            serde_json::from_value(serde_json::json!({
                "pin": pin, "host_id": host, "day": day,
                "usage": { "account_id": "a", "provider": "claude", "model": model, "turns": 2,
                           "input": 1000, "output": 500, "cache_read": 0, "cache_write": 0,
                           "cost_usd": cost, "cost_estimated": false },
            }))
            .expect("a total")
        };
        let totals = [
            total("p1", "work", "2026-11-26", "opus", 1.5),
            total("p1", "can", "2026-11-27", "opus", 2.0),
            total("gone", "work", "2026-11-27", "", 9.0),
        ];
        let names = HashMap::from([(HostId::new("work"), "work-mbp".to_owned())]);
        let logins = report(&totals, &[], &[], &names);
        assert_eq!(
            logins.iter().map(|l| l.title.as_str()).collect::<Vec<_>>(),
            ["gone", "p1"]
        );
        let p1 = &logins[1];
        assert_eq!(p1.amount.dollars(), "$3.50");
        assert_eq!(p1.amount.tokens(), "3.0K");
        assert_eq!(p1.machines[0].name, "can");
        assert_eq!(p1.machines[1].name, "work-mbp");
        assert_eq!(p1.days[0].name, "Fri 27 Nov");
        assert_eq!(logins[0].models[0].name, "Default");
    }
}
