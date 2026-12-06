//! What a removal says before it runs, in one place so every prompt reads alike: the exact
//! object, where it goes from, what is lost for good and what stays, and the key's label,
//! which names the action. An irreversible change on a hub, which every host granted it
//! loses, asks for the object's name to be typed first.

use herder_protocol::Account;

/// The wording of one removal prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removal {
    /// The question, naming the object: "Remove ana@acme.dev (work) from trash-can-01?".
    pub question: String,
    /// Where it goes from: "Only from trash-can-01. …".
    pub scope: String,
    /// What is lost for good and what stays, in plain words.
    pub consequence: String,
    /// The confirming key's label: "remove from trash-can-01".
    pub action: String,
    /// What to type before the action runs, for an irreversible hub-wide delete.
    pub typed: Option<String>,
}

impl Removal {
    /// Removing `account` from the machine `machine`: only that machine loses it.
    pub fn account(account: &Account, machine: &str) -> Self {
        let consequence = match (&account.endpoint, &account.key_secret) {
            (None, _) => format!(
                "Archive its sessions there first. The sign-in stays on {machine}'s disk, so \
                 adding it again is instant."
            ),
            (Some(_), Some(_)) => format!(
                "Archive its sessions there first. {machine} forgets its endpoint; the key \
                 stays on the hub."
            ),
            (Some(_), None) => format!(
                "Archive its sessions there first. {machine} forgets its endpoint and key; \
                 adding it again needs the key typed again."
            ),
        };
        Self {
            question: format!("Remove {} from {machine}?", identity(account)),
            scope: format!("Only from {machine}. Other machines and the hub keep theirs."),
            consequence,
            action: format!("remove from {machine}"),
            typed: None,
        }
    }

    /// Deleting the empty set `set` from the hub `hub`.
    pub fn secret_set(set: &str, hub: &str) -> Self {
        Self {
            question: format!("Delete the set {set}?"),
            scope: format!("From the hub {hub}, so from every host granted it."),
            consequence: "Its grants go with it. The hub keeps a set that holds secrets: \
                          delete them first."
                .to_owned(),
            action: "delete set".to_owned(),
            typed: None,
        }
    }

    /// Deleting the secret `name` of `set` from the hub `hub`: its value is gone for good, so
    /// its name is typed first.
    pub fn secret(set: &str, name: &str, hub: &str) -> Self {
        Self {
            question: format!("Delete the secret {set}/{name}?"),
            scope: format!("From the hub {hub}, so from every host granted {set}."),
            consequence: "Its value is gone for good: no one can read it back. Commands that \
                          need it fail once hosts' copies expire."
                .to_owned(),
            action: "delete secret".to_owned(),
            typed: Some(name.to_owned()),
        }
    }

    /// Forgetting the machine `name` on this device: the machine itself is not touched.
    pub fn forget_machine(name: &str) -> Self {
        Self {
            question: format!("Forget {name} on this device?"),
            scope: format!("Only on this device. {name} keeps running, with its sessions."),
            consequence: "Pair again to get it back.".to_owned(),
            action: "forget on this device".to_owned(),
            typed: None,
        }
    }

    /// Whether `text` is what [`Removal::typed`] asks for; true when nothing is asked.
    pub fn confirmed(&self, text: &str) -> bool {
        self.typed
            .as_deref()
            .is_none_or(|typed| text.trim() == typed)
    }
}

/// An account as a person tells it apart: its email, with its label beside it when that says
/// more, or its label alone.
pub fn identity(account: &Account) -> String {
    match &account.email {
        Some(email) if !email.eq_ignore_ascii_case(&account.label) => {
            format!("{email} ({})", account.label)
        }
        Some(email) => email.clone(),
        None => account.label.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use herder_protocol::SecretRef;

    fn account(email: Option<&str>) -> Account {
        let mut account = crate::fake::account("claude-work", "work");
        account.email = email.map(str::to_owned);
        account
    }

    #[test]
    fn an_account_removal_names_the_login_and_only_its_machine() {
        let removal = Removal::account(&account(Some("ana@acme.dev")), "trash-can-01");
        assert_eq!(
            removal.question,
            "Remove ana@acme.dev (work) from trash-can-01?"
        );
        assert!(removal.scope.starts_with("Only from trash-can-01."));
        assert!(
            removal
                .consequence
                .contains("The sign-in stays on trash-can-01's disk")
        );
        assert_eq!(removal.action, "remove from trash-can-01");
        assert!(removal.confirmed(""));
    }

    #[test]
    fn an_endpoint_account_says_what_its_machine_forgets() {
        let mut typed = account(None);
        typed.endpoint = Some("http://proxy:8317".into());
        let removal = Removal::account(&typed, "devbox");
        assert_eq!(removal.question, "Remove work from devbox?");
        assert!(removal.consequence.contains("needs the key typed again"));

        typed.key_secret = Some(SecretRef {
            set: Some("hub".into()),
            name: "KEY".into(),
        });
        assert!(
            Removal::account(&typed, "devbox")
                .consequence
                .contains("the key stays on the hub")
        );
    }

    #[test]
    fn deleting_a_secret_is_hub_wide_and_asks_for_its_name() {
        let removal = Removal::secret("coingate-prod", "DB_URL", "herder-vault-0");
        assert_eq!(
            removal.scope,
            "From the hub herder-vault-0, so from every host granted coingate-prod."
        );
        assert!(removal.consequence.contains("gone for good"));
        assert!(!removal.confirmed(""));
        assert!(!removal.confirmed("DB_UR"));
        assert!(removal.confirmed("DB_URL"));
    }

    #[test]
    fn no_prompt_uses_jargon() {
        let mut endpoint = account(Some("ana@acme.dev"));
        endpoint.endpoint = Some("http://proxy:8317".into());
        for removal in [
            Removal::account(&account(Some("ana@acme.dev")), "m"),
            Removal::account(&endpoint, "m"),
            Removal::secret_set("prod", "hub"),
            Removal::secret("prod", "KEY", "hub"),
            Removal::forget_machine("m"),
        ] {
            let all = format!(
                "{} {} {}",
                removal.question, removal.scope, removal.consequence
            );
            // No message: the prompt names secrets, which a test log should not print.
            assert!(!all.contains("CLIProxyAPI") && !all.contains("token"));
        }
    }
}
