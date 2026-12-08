//! The one way the app asks before removing something, as the Mac and iPhone apps'
//! `DestructiveConfirmation` does: the question names the object and where it goes from, the
//! body says what that reaches, what else is lost and whether it can be undone, and the button
//! names the action and the scope again. What cannot be undone, or reaches more than one
//! machine, asks for its name typed first.

use adw::prelude::*;

/// The response that carries a removal out.
pub const CONFIRM: &str = "confirm";

/// Where something lives, and so what removing it reaches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    /// On each of the user's machines.
    // Skills and MCP servers, its only users, now ask through `design::DestructiveAction`
    // (DS.14); this stays for its tests until DS.1 folds the two removal APIs into one.
    #[allow(dead_code)]
    AllMachines,
    /// On one machine; its name.
    Machine(String),
    /// On this device only.
    Device,
    /// On one session; its title.
    Session(String),
}

impl Scope {
    /// Whether a change here reaches more than one machine.
    pub fn is_fleet_wide(&self) -> bool {
        matches!(self, Self::AllMachines)
    }

    /// The place, after "from" or "on": "hub studio", "trash-can-01".
    pub fn place(&self) -> String {
        match self {
            Self::AllMachines => "all your machines".to_owned(),
            Self::Machine(name) => name.clone(),
            Self::Device => "this device".to_owned(),
            Self::Session(title) if title.is_empty() => "this session".to_owned(),
            Self::Session(title) => format!("the session {title}"),
        }
    }

    /// What a change here reaches: "every machine on hub studio", "only trash-can-01".
    pub fn reach(&self) -> String {
        match self {
            Self::AllMachines => "every machine you own".to_owned(),
            Self::Machine(name) => format!("only {name}"),
            Self::Device => "only this device".to_owned(),
            Self::Session(_) => "only this session".to_owned(),
        }
    }
}

/// A removal stated in full.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removal {
    /// "Remove", "Delete", "Forget", "Unlink".
    pub verb: &'static str,
    /// What kind of thing it is, lowercase: "Claude login", "machine", "skill".
    pub object: String,
    /// The thing itself, as the user knows it; the name typed to confirm.
    pub identity: String,
    /// A second name that tells it apart from a namesake, such as its email.
    pub detail: String,
    /// Where it is removed from.
    pub scope: Scope,
    /// "from" or "on".
    pub preposition: &'static str,
    /// What else goes with it, a plain sentence each.
    pub consequences: Vec<String>,
    /// How to get it back; none when it cannot be undone.
    pub recovery: Option<String>,
}

impl Removal {
    /// `verb` `object` `identity` from `scope`, with nothing else said yet.
    pub fn new(verb: &'static str, object: &str, identity: &str, scope: Scope) -> Self {
        Self {
            verb,
            object: object.to_owned(),
            identity: identity.to_owned(),
            detail: String::new(),
            scope,
            preposition: "from",
            consequences: Vec::new(),
            recovery: None,
        }
    }

    pub fn detail(mut self, detail: &str) -> Self {
        detail.clone_into(&mut self.detail);
        self
    }

    pub fn on(mut self) -> Self {
        self.preposition = "on";
        self
    }

    pub fn also(mut self, consequence: impl Into<String>) -> Self {
        self.consequences.push(consequence.into());
        self
    }

    pub fn undo(mut self, recovery: impl Into<String>) -> Self {
        self.recovery = Some(recovery.into());
        self
    }

    /// "Remove Claude login ana@acme.dev from trash-can-01?"
    pub fn title(&self) -> String {
        format!(
            "{} {} {} {} {}?",
            self.verb,
            self.object,
            self.identity,
            self.preposition,
            self.scope.place()
        )
    }

    /// The button: "Remove from trash-can-01", "Delete from hub studio".
    pub fn confirm_title(&self) -> String {
        format!("{} {} {}", self.verb, self.preposition, self.scope.place())
    }

    /// The body: the detail, what it reaches, what else is lost, and whether it can be undone.
    pub fn body(&self) -> String {
        let mut lines = Vec::new();
        if !self.detail.is_empty() {
            lines.push(self.detail.clone());
        }
        lines.push(format!("Reaches {}.", self.scope.reach()));
        lines.extend(self.consequences.iter().cloned());
        lines.push(
            self.recovery
                .clone()
                .unwrap_or_else(|| "This can’t be undone.".to_owned()),
        );
        lines.join("\n")
    }

    /// Whether the user types `identity` first: when it cannot be undone, or reaches more
    /// than one machine.
    pub fn needs_typing(&self) -> bool {
        self.recovery.is_none() || self.scope.is_fleet_wide()
    }

    /// Whether `typed` confirms it: `identity`, ignoring case and surrounding spaces.
    pub fn confirms(&self, typed: &str) -> bool {
        !self.needs_typing() || typed.trim().eq_ignore_ascii_case(&self.identity)
    }
}

/// Asks `removal` over `anchor`, and runs `perform` once confirmed.
pub fn confirm(anchor: &impl IsA<gtk::Widget>, removal: &Removal, perform: impl Fn() + 'static) {
    let dialog = adw::AlertDialog::builder()
        .heading(removal.title())
        .body(removal.body())
        .default_response("cancel")
        .close_response("cancel")
        .build();
    dialog.add_responses(&[("cancel", "Cancel"), (CONFIRM, &removal.confirm_title())]);
    dialog.set_response_appearance(CONFIRM, adw::ResponseAppearance::Destructive);
    if removal.needs_typing() {
        let entry = gtk::Entry::builder()
            .placeholder_text(&removal.identity)
            .build();
        entry.add_css_class("mono");
        let field = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let ask = gtk::Label::builder()
            .label(format!("To confirm, type {}", removal.identity))
            .xalign(0.0)
            .wrap(true)
            .build();
        ask.add_css_class("meta");
        field.append(&ask);
        field.append(&entry);
        dialog.set_extra_child(Some(&field));
        dialog.set_response_enabled(CONFIRM, false);
        let (asking, removal) = (dialog.clone(), removal.clone());
        entry.connect_changed(move |entry| {
            asking.set_response_enabled(CONFIRM, removal.confirms(&entry.text()));
        });
    }
    dialog.connect_response(None, move |_, response| {
        if response == CONFIRM {
            perform();
        }
    });
    dialog.present(Some(anchor));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_removal_names_its_object_and_reaches_only_that_machine() {
        let removal = Removal::new(
            "Remove",
            "Claude login",
            "ana@acme.dev",
            Scope::Machine("box".into()),
        )
        .detail("Work")
        .also("Other machines and the hub are not changed.")
        .undo("The sign-in stays on box’s disk, so adding it again is instant.");
        assert_eq!(
            removal.title(),
            "Remove Claude login ana@acme.dev from box?"
        );
        assert_eq!(removal.confirm_title(), "Remove from box");
        assert_eq!(
            removal.body(),
            "Work\nReaches only box.\nOther machines and the hub are not changed.\n\
             The sign-in stays on box’s disk, so adding it again is instant."
        );
        assert!(!removal.needs_typing());
        assert!(removal.confirms(""));
    }

    #[test]
    fn what_cannot_be_undone_or_reaches_several_machines_is_typed_first() {
        let skill = Removal::new("Delete", "skill", "deploy", Scope::AllMachines);
        assert!(skill.needs_typing());
        assert!(!skill.confirms("dep"));
        assert!(skill.confirms(" Deploy "));
        assert!(skill.body().ends_with("This can’t be undone."));
        let mcp = Removal::new("Remove", "MCP server", "linear", Scope::AllMachines)
            .undo("Add it again.");
        assert_eq!(
            mcp.title(),
            "Remove MCP server linear from all your machines?"
        );
        assert!(mcp.needs_typing());
        let forget = Removal::new("Forget", "machine", "box", Scope::Device)
            .on()
            .undo("Pair again.");
        assert_eq!(forget.title(), "Forget machine box on this device?");
        assert_eq!(forget.confirm_title(), "Forget on this device");
        assert!(!forget.needs_typing());
    }
}
