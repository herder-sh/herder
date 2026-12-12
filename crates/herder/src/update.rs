//! `herder update`: replace this binary with a release from GitHub
//! ([`herder_daemon::update::release`]).

use std::io::{IsTerminal, Write};
use std::path::Path;

use anyhow::{Context, Result, bail};
use herder_daemon::update::release;
use semver::Version;

use herder_daemon::service::{self, Service};

pub struct Args {
    pub version: Option<String>,
    pub yes: bool,
    pub allow_downgrade: bool,
}

pub fn run(args: Args) -> Result<()> {
    let exe = std::env::current_exe().context("finding the herder binary")?;
    refuse_package_managed(&exe)?;
    // Run through the Mac app's /usr/local/bin/herder symlink, macOS reports the link.
    refuse_app_bundle(&std::fs::canonicalize(&exe).context("finding the herder binary")?)?;
    let current = release::current()?;
    let target = release::this_target()?;
    let base = release::download_base();

    let wanted = match &args.version {
        Some(version) => release::parse_version(version)?,
        None => release::latest(&base)?,
    };
    if !should_install(&current, &wanted, args.allow_downgrade)? {
        println!("herder {current} is already installed");
        return Ok(());
    }

    let url = release::asset_url(&base, &wanted, target);
    println!("downloading {url}");
    let binary = release::download(&url, &wanted, target)?;

    release::replace_exe(&exe, &binary)?;
    println!("updated {} from {current} to {wanted}", exe.display());

    let hub = crate::hub::installed_service();
    let services = to_restart(service::is_active(), hub);
    if services.is_empty() {
        return Ok(());
    }
    let names: Vec<&str> = services.iter().map(|service| service.name).collect();
    let question = match names.as_slice() {
        [name] => format!("the {name} is running the old version; restart it now?"),
        names => format!(
            "the {} are running the old version; restart them now?",
            names.join(" and the ")
        ),
    };
    if args.yes || confirm(&question)? {
        for service in &services {
            service::restart(service)?;
        }
    } else {
        for service in &services {
            println!(
                "restart the {} later with: {}",
                service.name, service.installer
            );
        }
    }
    Ok(())
}

/// Fails for a binary a package manager installed: the package manager updates it, and
/// replacing it under it would leave the package's files wrong.
fn refuse_package_managed(exe: &Path) -> Result<()> {
    if release::package_managed(exe) {
        bail!(release::PACKAGE_MANAGED);
    }
    Ok(())
}

/// The Mac app's own message for `herder update` run on the binary it bundles.
const APP_MANAGED: &str =
    "this herder comes with the herder app and updates with it; use herder › Check for Updates…";

/// Fails for the binary the direct-download Mac app bundles: Sparkle updates it with the app,
/// and replacing it would break the app's signature.
fn refuse_app_bundle(exe: &Path) -> Result<()> {
    if service::in_app_bundle(exe) {
        bail!(APP_MANAGED);
    }
    Ok(())
}

/// The services running this binary that an update restarts onto the new one: the daemon's
/// while it runs, and an installed hub's, so the hub never runs another version than the
/// daemon next to it.
fn to_restart(daemon_active: bool, hub: Option<Service>) -> Vec<Service> {
    daemon_active
        .then(Service::daemon)
        .into_iter()
        .chain(hub)
        .collect()
}

/// Whether to install `wanted` over `current`: newer installs, equal is a no-op, older needs
/// `allow_downgrade`.
fn should_install(current: &Version, wanted: &Version, allow_downgrade: bool) -> Result<bool> {
    if wanted == current {
        return Ok(false);
    }
    if wanted < current && !allow_downgrade {
        bail!(
            "{wanted} is older than the installed {current}; \
             pass --allow-downgrade to install it anyway"
        );
    }
    Ok(true)
}

fn confirm(question: &str) -> Result<bool> {
    if !std::io::stdin().is_terminal() {
        return Ok(false);
    }
    print!("{question} [y/N] ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_managed_binary_is_not_updated() {
        let err = refuse_package_managed(Path::new("/usr/bin/herder")).unwrap_err();
        assert_eq!(
            err.to_string(),
            "herder was installed by your package manager; update it with it (e.g. `yay -Syu`, `sudo apt upgrade` or `sudo dnf upgrade`)"
        );
        refuse_package_managed(Path::new("/home/me/.local/bin/herder")).unwrap();
    }

    #[test]
    fn the_mac_apps_binary_is_not_updated() {
        let bundled = Path::new("/Applications/herder.app/Contents/Helpers/herder");
        if cfg!(target_os = "macos") {
            assert_eq!(
                refuse_app_bundle(bundled).unwrap_err().to_string(),
                APP_MANAGED
            );
        } else {
            refuse_app_bundle(bundled).unwrap();
        }
        refuse_app_bundle(Path::new("/usr/local/bin/herder")).unwrap();
    }

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn an_update_restarts_an_installed_hub_with_the_daemon() {
        let hub = || Some(herder_daemon::hub::install::service(Path::new("/v")));
        let labels = |services: Vec<Service>| -> Vec<&str> {
            services.iter().map(|service| service.label).collect()
        };
        assert_eq!(
            labels(to_restart(true, hub())),
            ["sh.herder.daemon", "sh.herder.hub"]
        );
        assert_eq!(labels(to_restart(false, hub())), ["sh.herder.hub"]);
        assert_eq!(labels(to_restart(true, None)), ["sh.herder.daemon"]);
        assert!(to_restart(false, None).is_empty());
    }

    #[test]
    fn newer_installs_equal_skips_older_needs_flag() {
        assert!(should_install(&v("0.1.0"), &v("0.2.0"), false).unwrap());
        assert!(should_install(&v("0.9.0"), &v("0.10.0"), false).unwrap());
        assert!(!should_install(&v("0.2.0"), &v("0.2.0"), false).unwrap());
        assert!(should_install(&v("0.2.0-rc.1"), &v("0.2.0"), false).unwrap());

        let err = should_install(&v("0.2.0"), &v("0.1.0"), false).unwrap_err();
        assert!(err.to_string().contains("--allow-downgrade"), "{err}");
        assert!(should_install(&v("0.2.0"), &v("0.1.0"), true).unwrap());
    }
}
