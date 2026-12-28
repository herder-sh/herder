//! `herder service`: run the daemon as a service that starts with the machine: a systemd user
//! service on Linux, a launchd LaunchAgent on macOS.

use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use clap::Subcommand;
use herder_daemon::auth::control::{self, Request, Response};
use herder_daemon::service::{self, Service};

/// How long `install` waits for the new service to answer on its control socket.
const STARTUP: Duration = Duration::from_secs(15);

#[derive(Subcommand)]
pub enum Action {
    /// Install and start the service for this herder binary, so it starts at boot (Linux) or
    /// login (macOS).
    Install,
    /// Stop and remove the service.
    Uninstall,
    /// Show the service status.
    Status,
    /// Restart the service.
    Restart,
}

pub fn run(action: Action) -> Result<ExitCode> {
    match action {
        Action::Install => {
            service::install(&Service::daemon())?;
            offer_ownership()?;
        }
        Action::Uninstall => service::uninstall(&Service::daemon())?,
        Action::Status => {
            // The service manager's exit code is the answer, so pass it on.
            let status = service::status()?;
            return Ok(ExitCode::from(
                u8::try_from(status.code().unwrap_or(1)).unwrap_or(1),
            ));
        }
        Action::Restart => service::restart(&Service::daemon())?,
    }
    Ok(ExitCode::SUCCESS)
}

/// Once the service answers, shows how to become its owner if it has none yet; a daemon that
/// has an owner says nothing more.
fn offer_ownership() -> Result<()> {
    let config = herder_daemon::Config::load(None)?;
    match ask_own(&config.data_dir, STARTUP) {
        Ok(Response::Own(info)) => crate::pair::print_own(&info),
        Ok(_) => Ok(()),
        Err(err) => {
            eprintln!("{err:#}");
            Ok(())
        }
    }
}

/// The service's answer to [`Request::Own`], asked until `wait` is up: it may be starting.
/// Each try waits for its answer only as long as is left of `wait`.
fn ask_own(data_dir: &Path, wait: Duration) -> Result<Response> {
    let deadline = Instant::now() + wait;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match control::request_within(data_dir, &Request::Own, left) {
            Ok(response) => return Ok(response),
            Err(_) if Instant::now() < deadline => std::thread::sleep(
                Duration::from_millis(250).min(deadline.saturating_duration_since(Instant::now())),
            ),
            // Asking again only opens another claim window, so that is the one advice.
            Err(err) if err.is::<control::NoAnswer>() => bail!(
                "the service did not answer within {} s: this machine may be busy; run `herder \
                 service install` again to claim it",
                wait.as_secs()
            ),
            Err(err) => bail!(
                "the service did not answer within {} s ({err:#}); run `herder service install` \
                 again to claim it",
                wait.as_secs()
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_that_never_answers_is_given_up_on_after_the_wait() {
        let tmp = tempfile::tempdir().unwrap();
        // It takes the connection, as a loaded daemon's socket does, and never answers.
        let _listener =
            std::os::unix::net::UnixListener::bind(tmp.path().join(control::SOCKET)).unwrap();
        let started = Instant::now();
        let err = ask_own(tmp.path(), Duration::from_secs(1)).unwrap_err();
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "{:?}",
            started.elapsed()
        );
        let message = format!("{err:#}");
        assert!(message.contains("did not answer within 1 s"), "{message}");
        assert!(
            message.contains("run `herder service install` again"),
            "{message}"
        );
        assert!(!message.contains("check before"), "{message}");
    }
}
