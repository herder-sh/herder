//! `herder update` for the direct-download Mac app's herder, which the app bundles in
//! `Contents/Helpers`: replacing only that binary would break the app's signature, so the whole
//! app is updated, by Sparkle, which updates it from the app too.
//!
//! The app bundles Sparkle's own command-line updater, `sparkle-cli`, in
//! `Contents/Helpers/sparkle.app` (`apple/scripts/build-mac-release.sh`). It runs the updater
//! the app runs, without its windows: it reads the feed and the EdDSA key from the app's
//! Info.plist, verifies the download's signature and the new app's code signature against the
//! installed one, and installs with Sparkle's installer, which leaves the old app in place on a
//! failure. herder only runs it and reports what it did.

use std::io::{BufRead, BufReader, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use herder_daemon::service;
use herder_daemon::update::release;
use semver::Version;

use super::Args;

/// `sparkle-cli`'s executable, in the app.
const SPARKLE: &str = "Contents/Helpers/sparkle.app/Contents/MacOS/sparkle";
/// The herder binary, in the app.
const HELPER: &str = "Contents/Helpers/herder";
/// Names herder to the feed's server, as `sparkle-cli` asks automated callers to.
const USER_AGENT: &str = "herder update";

/// The message for a herder in an app that cannot update it this way: one without
/// `sparkle-cli`, as an App Store or TestFlight build.
pub const APP_MANAGED: &str =
    "this herder comes with the herder app and updates with it; use herder › Check for updates…";

/// The app `exe` sits in: the direct-download app, whose helper it is.
pub fn bundle(exe: &Path) -> Option<&Path> {
    if !service::in_app_bundle(exe) {
        return None;
    }
    exe.ancestors()
        .find(|dir| dir.extension().is_some_and(|ext| ext == "app"))
}

/// Updates the app at `app`, the one this herder is the helper of.
pub fn update(app: &Path, args: &Args) -> Result<()> {
    if args.version.is_some() {
        bail!(
            "the herder app installs only the newest release; run `herder update` without --version"
        );
    }
    let sparkle = app.join(SPARKLE);
    if !sparkle.is_file() {
        bail!(APP_MANAGED);
    }
    let current = release::current()?;

    let open = is_open(app);
    let mode = if open {
        // Sparkle quits the app to replace it: only ask when there is something to install.
        if !probe(&sparkle, app)? {
            println!("herder {current} is already installed");
            return Ok(());
        }
        if args.yes
            || super::confirm("the herder app is open; quit and reopen it to install the update?")?
        {
            Mode::Now
        } else {
            Mode::OnQuit
        }
    } else {
        Mode::Now
    };

    println!("updating {} with its updater", app.display());
    match run(&sparkle, app, mode, std::io::stdin().is_terminal())? {
        Outcome::Installed => {}
        Outcome::UpToDate => {
            println!("herder {current} is already installed");
            return Ok(());
        }
        Outcome::Failed(why) => bail!("{why}; herder {current} is still installed"),
    }
    if mode == Mode::OnQuit {
        println!("the update is ready and installs when you quit the herder app");
        return Ok(());
    }

    let installed = installed_version(app)?;
    if installed == current {
        bail!("the herder app's updater finished, but herder {current} is still installed");
    }
    println!("updated {} from {current} to {installed}", app.display());
    if open {
        // Sparkle reopened the app, which restarts its daemon onto the new binary.
        println!("the herder app reopened and restarts its daemon");
    }
    let daemon = !open && service::is_active();
    super::restart(
        super::to_restart(daemon, crate::hub::installed_service()),
        args.yes,
    )
}

/// When Sparkle installs what it finds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Now, quitting the app and reopening it if it is open.
    Now,
    /// Once the app quits; it is downloaded and verified now.
    OnQuit,
}

/// What `sparkle-cli` did.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Installed,
    UpToDate,
    /// Nothing was installed, for this reason.
    Failed(String),
}

/// Whether the feed offers a newer app than `app`: `sparkle-cli --probe` exits 0 if it does
/// and 4 if not.
fn probe(sparkle: &Path, app: &Path) -> Result<bool> {
    let status = Command::new(sparkle)
        .arg(app)
        .args(["--probe", "--user-agent-name", USER_AGENT])
        .stdin(Stdio::null())
        .status()
        .with_context(|| format!("running {}", sparkle.display()))?;
    match outcome(status.code()) {
        Outcome::Installed => Ok(true),
        Outcome::UpToDate => Ok(false),
        Outcome::Failed(why) => bail!("{why}"),
    }
}

/// Runs `sparkle-cli` to install the newest app over `app`, passing on its progress.
/// `terminal`: whether someone is there to give an administrator's password, should replacing
/// the app need one.
fn run(sparkle: &Path, app: &Path, mode: Mode, terminal: bool) -> Result<Outcome> {
    let mut child = Command::new(sparkle)
        .args(sparkle_args(app, mode, terminal))
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("running {}", sparkle.display()))?;
    // It reports on stderr; the percentages would be hundreds of lines.
    if let Some(stderr) = child.stderr.take() {
        for line in BufReader::new(stderr).lines() {
            let line = line.context("reading the updater's output")?;
            if shown(&line) {
                eprintln!("{line}");
            }
        }
    }
    let status = child.wait().context("waiting for the updater")?;
    Ok(outcome(status.code()))
}

fn sparkle_args(app: &Path, mode: Mode, terminal: bool) -> Vec<PathBuf> {
    let mut args: Vec<PathBuf> = vec![
        app.into(),
        "--check-immediately".into(),
        "--verbose".into(),
        "--user-agent-name".into(),
        USER_AGENT.into(),
    ];
    if terminal {
        args.push("--interactive".into());
    }
    if mode == Mode::OnQuit {
        args.push("--defer-install".into());
    }
    args
}

/// Whether to pass on a line of `sparkle-cli`'s verbose output: all but the download and
/// extraction percentages and its goodbye.
fn shown(line: &str) -> bool {
    !(line.starts_with("Downloaded ")
        || line.starts_with("Extracting Update (")
        || line == "Exiting.")
}

/// What `sparkle-cli`'s exit status says (its `CLIErrorExitStatus`).
fn outcome(code: Option<i32>) -> Outcome {
    let why = match code {
        Some(0) => return Outcome::Installed,
        Some(4) => return Outcome::UpToDate,
        Some(3) => {
            "replacing the herder app needs an administrator's password; \
             run `herder update` in a terminal to be asked for it"
        }
        Some(5) => "the update was cancelled",
        Some(8) => {
            "macOS did not let the updater replace the herder app; allow your terminal under \
             System Settings › Privacy & Security › App Management, or use herder › Check for updates…"
        }
        Some(code) => {
            return Outcome::Failed(format!(
                "the herder app's updater failed (exit status {code})"
            ));
        }
        None => "the herder app's updater was killed",
    };
    Outcome::Failed(why.to_owned())
}

/// Whether the app at `app` is running: `ps` names each process's executable.
fn is_open(app: &Path) -> bool {
    Command::new("ps")
        .args(["-axo", "comm="])
        .stderr(Stdio::null())
        .output()
        .is_ok_and(|out| runs_from(&String::from_utf8_lossy(&out.stdout), app))
}

/// Whether one of the executables `ps` lists is the app's own, in `Contents/MacOS`.
fn runs_from(ps: &str, app: &Path) -> bool {
    let executables = app.join("Contents/MacOS");
    ps.lines()
        .map(|line| Path::new(line.trim()))
        .any(|exe| exe.parent() == Some(executables.as_path()))
}

/// The herder version the app at `app` bundles now.
fn installed_version(app: &Path) -> Result<Version> {
    let helper = app.join(HELPER);
    let out = Command::new(&helper)
        .arg("--version")
        .output()
        .with_context(|| format!("running {} --version", helper.display()))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let version = text.trim().strip_prefix("herder ").unwrap_or(text.trim());
    release::parse_version(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_is_the_bundle_the_helper_sits_in() {
        let helper = Path::new("/Applications/herder.app/Contents/Helpers/herder");
        if cfg!(target_os = "macos") {
            assert_eq!(bundle(helper), Some(Path::new("/Applications/herder.app")));
        } else {
            assert_eq!(bundle(helper), None);
        }
        assert_eq!(bundle(Path::new("/usr/local/bin/herder")), None);
    }

    #[test]
    fn sparkles_exit_status_says_what_it_did() {
        assert_eq!(outcome(Some(0)), Outcome::Installed);
        assert_eq!(outcome(Some(4)), Outcome::UpToDate);
        for code in [Some(1), Some(2), Some(3), Some(5), Some(6), Some(8), None] {
            assert!(
                matches!(outcome(code), Outcome::Failed(_)),
                "{code:?} is a failure"
            );
        }
        let Outcome::Failed(why) = outcome(Some(3)) else {
            unreachable!()
        };
        assert!(why.contains("administrator"), "{why}");
        let Outcome::Failed(why) = outcome(Some(1)) else {
            unreachable!()
        };
        assert!(why.contains("exit status 1"), "{why}");
    }

    #[test]
    fn progress_drops_the_percentages() {
        assert!(shown("Found new update! (0.33.1)"));
        assert!(shown("Downloading 53763542 bytes..."));
        assert!(shown("Installing Update..."));
        assert!(shown("Error: Update has failed due to error 4005"));
        assert!(!shown("Downloaded 8259 out of 53763542 bytes (0%)"));
        assert!(!shown("Extracting Update (42%)"));
        assert!(!shown("Exiting."));
    }

    #[test]
    fn sparkle_asks_for_a_password_only_with_a_terminal_and_defers_only_when_told() {
        let app = Path::new("/Applications/herder.app");
        let args = |mode, terminal| {
            sparkle_args(app, mode, terminal)
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            args(Mode::Now, false),
            [
                "/Applications/herder.app",
                "--check-immediately",
                "--verbose",
                "--user-agent-name",
                "herder update"
            ]
        );
        assert!(args(Mode::Now, true).contains(&"--interactive".to_owned()));
        assert!(!args(Mode::Now, true).contains(&"--defer-install".to_owned()));
        assert!(args(Mode::OnQuit, false).contains(&"--defer-install".to_owned()));
        assert!(!args(Mode::OnQuit, false).contains(&"--interactive".to_owned()));
    }

    #[test]
    fn the_app_is_open_when_its_own_executable_runs() {
        let app = Path::new("/Applications/herder.app");
        let ps = "/sbin/launchd\n/Applications/herder.app/Contents/Helpers/herder\n";
        assert!(!runs_from(ps, app), "the daemon is not the app");
        let ps = format!("{ps}/Applications/herder.app/Contents/MacOS/herder\n");
        assert!(runs_from(&ps, app));
        assert!(!runs_from(
            &ps,
            Path::new("/Users/me/Applications/herder.app")
        ));
    }

    /// A stand-in app whose `sparkle-cli` exits with `code` after printing `stderr`, and whose
    /// helper says it is `version`.
    #[cfg(unix)]
    fn fake_app(dir: &Path, code: i32, stderr: &str, version: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let app = dir.join("herder.app");
        let script = |path: &Path, body: String| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        script(
            &app.join(SPARKLE),
            format!("echo \"$@\" > \"$(dirname \"$0\")/args\"\nprintf '{stderr}' >&2\nexit {code}"),
        );
        script(&app.join(HELPER), format!("echo 'herder {version}'"));
        app
    }

    #[cfg(unix)]
    #[test]
    fn sparkle_is_run_on_the_app_and_its_status_and_the_new_version_read() {
        let dir = tempfile::tempdir().unwrap();
        let app = fake_app(
            dir.path(),
            0,
            "Downloaded 1 out of 2 bytes (50%%)\\nInstalling Update...\\n",
            "9.9.9",
        );
        let sparkle = app.join(SPARKLE);
        assert_eq!(
            run(&sparkle, &app, Mode::Now, false).unwrap(),
            Outcome::Installed
        );
        let args = std::fs::read_to_string(sparkle.with_file_name("args")).unwrap();
        assert_eq!(
            args.trim(),
            format!(
                "{} --check-immediately --verbose --user-agent-name herder update",
                app.display()
            )
        );
        assert_eq!(installed_version(&app).unwrap(), Version::new(9, 9, 9));
        assert!(probe(&sparkle, &app).unwrap());

        let app = fake_app(dir.path(), 4, "", "9.9.9");
        assert_eq!(
            run(&app.join(SPARKLE), &app, Mode::Now, false).unwrap(),
            Outcome::UpToDate
        );
        assert!(!probe(&app.join(SPARKLE), &app).unwrap());

        let app = fake_app(dir.path(), 1, "", "9.9.9");
        assert!(matches!(
            run(&app.join(SPARKLE), &app, Mode::Now, false).unwrap(),
            Outcome::Failed(_)
        ));
        assert!(probe(&app.join(SPARKLE), &app).is_err());
    }

    #[test]
    fn an_app_without_sparkle_or_a_version_asked_for_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("herder.app");
        let args = |version: Option<&str>| Args {
            version: version.map(str::to_owned),
            yes: true,
            allow_downgrade: false,
        };
        assert_eq!(
            update(&app, &args(None)).unwrap_err().to_string(),
            APP_MANAGED
        );
        let err = update(&app, &args(Some("0.1.0"))).unwrap_err();
        assert!(err.to_string().contains("--version"), "{err}");
    }
}
