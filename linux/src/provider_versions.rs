//! Each provider CLI's version on each machine that runs sessions, against the newest any of
//! them has and the newest its vendor publishes, as the Mac app's `ProviderVersions`: what is
//! behind, what is missing, and what herder can install or update there.

use herder_client_core::{ConnectionState, Machine};
use herder_protocol::{HostId, Provider, Role};

/// How a provider's CLI stands on one machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellState {
    /// Installed, as new as any machine has.
    Current,
    /// Installed, older than another machine's or than its vendor's newest release.
    Outdated,
    /// Installed, with a version herder cannot read.
    Unknown,
    Missing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Install,
    Update,
}

/// A provider's CLI on one machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub host_id: HostId,
    pub machine: String,
    pub provider: Provider,
    /// The version the CLI printed, trimmed to its number where it has one.
    pub version: Option<String>,
    pub state: CellState,
    /// The version an update brings, when outdated.
    pub available: Option<String>,
    /// What herder can run for it now, if anything.
    pub action: Option<Action>,
    /// Why the action cannot run, when there is one and it cannot.
    pub blocked: Option<String>,
}

/// The provider's name as people know it: "Claude", "Codex".
pub fn provider_name(provider: &Provider) -> String {
    herder_client_core::catalog_entry(provider).map_or_else(
        || provider.as_str().to_owned(),
        |entry| entry.display_name.to_owned(),
    )
}

/// The version's number, `2.1.14` of `2.1.14 (Claude Code)`; the line itself without one.
pub fn number(line: &str) -> String {
    let start = line
        .find(|c: char| c.is_ascii_digit())
        .unwrap_or(line.len());
    let digits: String = line[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let trimmed = digits.trim_matches('.');
    if trimmed.contains('.') {
        trimmed.to_owned()
    } else {
        line.trim().to_owned()
    }
}

fn parts(text: &str) -> Vec<u64> {
    let start = text
        .find(|c: char| c.is_ascii_digit())
        .unwrap_or(text.len());
    text[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect::<String>()
        .split('.')
        .filter_map(|part| part.parse().ok())
        .collect()
}

/// Whether `left` is a newer version than `right`.
pub fn is_newer(left: &str, right: &str) -> bool {
    parts(left) > parts(right)
}

/// Each provider's cells, over the machines that run sessions; a hub runs none.
pub fn cells(machines: &[Machine]) -> Vec<Cell> {
    let hosts: Vec<&Machine> = machines
        .iter()
        .filter(|m| m.hosts.is_empty() && m.role.is_some())
        .collect();
    let mut providers: Vec<Provider> = Vec::new();
    for provider in hosts.iter().flat_map(|m| {
        m.providers
            .iter()
            .filter(|p| p.installed)
            .map(|p| p.provider.clone())
            .chain(m.accounts.iter().map(|a| a.provider.clone()))
    }) {
        if !providers.contains(&provider) {
            providers.push(provider);
        }
    }
    providers
        .iter()
        .flat_map(|provider| {
            // The newest a machine has.
            let latest = hosts
                .iter()
                .filter_map(|m| m.providers.iter().find(|p| &p.provider == provider))
                .filter_map(|p| p.version.as_deref().map(number))
                .reduce(|a, b| if is_newer(&b, &a) { b } else { a });
            hosts
                .iter()
                .map(move |machine| cell(provider, machine, latest.as_deref()))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn cell(provider: &Provider, machine: &Machine, latest: Option<&str>) -> Cell {
    let status = machine.providers.iter().find(|p| &p.provider == provider);
    let version = status.and_then(|s| s.version.as_deref()).map(number);
    let mut available = None;
    let state = match (status, &version) {
        (None, _) => CellState::Missing,
        (Some(s), _) if !s.installed => CellState::Missing,
        (Some(s), Some(version))
            if !version.is_empty() && (latest.is_some() || s.latest_version.is_some()) =>
        {
            available = [
                s.latest_version.as_deref().map(number),
                latest.map(str::to_owned),
            ]
            .into_iter()
            .flatten()
            .reduce(|a, b| if is_newer(&b, &a) { b } else { a })
            .filter(|newest| is_newer(newest, version));
            if available.is_some() {
                CellState::Outdated
            } else {
                CellState::Current
            }
        }
        _ => CellState::Unknown,
    };
    let action = match state {
        CellState::Missing => Some(Action::Install),
        CellState::Outdated => Some(Action::Update),
        _ => None,
    };
    let name = provider_name(provider);
    let blocked = match action {
        None => None,
        Some(_) if machine.role != Some(Role::Owner) => {
            Some("Only the machine’s owner can install CLIs.".to_owned())
        }
        Some(_) if machine.connection != ConnectionState::Connected => {
            Some(format!("{} is not connected.", machine.name))
        }
        Some(Action::Install) if !status.is_some_and(|s| s.can_install) => Some(format!(
            "herder has no installer for {name} on {}’s OS.",
            machine.name
        )),
        Some(Action::Update) if !status.is_some_and(|s| s.can_update) => Some(format!(
            "herder has no updater for {name} on {}’s OS.",
            machine.name
        )),
        _ => None,
    };
    Cell {
        host_id: machine.host_id.clone(),
        machine: machine.name.clone(),
        provider: provider.clone(),
        version,
        state,
        available,
        action,
        blocked,
    }
}

/// Everything herder can update now, over every provider.
pub fn updatable(machines: &[Machine]) -> Vec<Cell> {
    cells(machines)
        .into_iter()
        .filter(|c| c.action == Some(Action::Update) && c.blocked.is_none())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_read_as_numbers() {
        assert_eq!(number("2.1.14 (Claude Code)"), "2.1.14");
        assert_eq!(number("codex-cli 0.98.0"), "0.98.0");
        assert!(is_newer("2.1.14", "2.1.9"));
        assert!(!is_newer("2.1", "2.1.0"));
    }
}
