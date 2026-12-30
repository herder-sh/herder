//! `herder doctor`: checks that this machine is ready to run herder, one line per check, with
//! how to fix each one that does not pass. Run it until it passes.
//!
//! Logins are checked with each provider's own status command, run under the account's config
//! dir, as the login flow does ([`herder_daemon::login`]); herder never reads the dir.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{self, ErrorKind};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Output, Stdio};
use std::time::{Duration, Instant};

use herder_daemon::Config;
use herder_daemon::auth::control::{self, NoAnswer, Request, Response};
use herder_daemon::config::HubConfig;
use herder_daemon::hub::cliproxyapi;
use herder_daemon::hub::install::cliproxyapi as local_cliproxyapi;
use herder_daemon::hub::route::{LinkState, Way};
use herder_daemon::login::{self, LoginProgram};
use herder_daemon::providers::{self, Target};
use herder_daemon::session::AccountConfig;
use herder_protocol::{AccountId, Provider};

use herder_daemon::service;

/// How long a CLI's `--version` or `gh auth status` may take.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a TCP connect to the daemon or the hub may take.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

/// How a check came out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Pass,
    Warn,
    Fail,
}

/// One line of the checklist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub status: Status,
    /// What was checked, such as `git` or `account claude-main`.
    pub subject: String,
    /// What was found.
    pub detail: String,
    /// How to fix it, when it did not pass.
    pub hint: Option<String>,
}

impl Check {
    fn pass(subject: impl Into<String>, detail: impl Into<String>) -> Self {
        Self::new(Status::Pass, subject, detail, None)
    }

    fn warn(subject: impl Into<String>, detail: impl Into<String>, hint: String) -> Self {
        Self::new(Status::Warn, subject, detail, Some(hint))
    }

    fn fail(subject: impl Into<String>, detail: impl Into<String>, hint: String) -> Self {
        Self::new(Status::Fail, subject, detail, Some(hint))
    }

    fn new(
        status: Status,
        subject: impl Into<String>,
        detail: impl Into<String>,
        hint: Option<String>,
    ) -> Self {
        Self {
            status,
            subject: subject.into(),
            detail: detail.into(),
            hint,
        }
    }
}

/// The programs checked on `PATH`; tests point them at fakes.
struct Tools {
    git: PathBuf,
    gh: PathBuf,
}

impl Default for Tools {
    fn default() -> Self {
        Self {
            git: PathBuf::from("git"),
            gh: PathBuf::from("gh"),
        }
    }
}

/// Runs every check against the config at `explicit`, else the daemon's default, and prints
/// them; exits with 1 when one failed.
pub fn run(explicit: Option<PathBuf>) -> ExitCode {
    let mut checks = checks(explicit.as_deref(), &Tools::default(), service::state());
    if let (Some(home), Some(path)) = (std::env::var_os("HOME"), std::env::var_os("PATH")) {
        let local = Path::new(&home).join(".local/bin/herder");
        checks.extend(installs_check(&local, Path::new(PACKAGED), &path));
    }
    print!("{}", render(&checks));
    exit_code(&checks)
}

/// Every check, in order. Those that need the config are left out when it cannot be read.
fn checks(explicit: Option<&Path>, tools: &Tools, service: Option<service::State>) -> Vec<Check> {
    let (check, config) = config_check(explicit);
    let mut checks = vec![check];
    if let Some(config) = &config {
        checks.extend(provider_checks(config));
    }
    checks.extend(tool_checks(tools));
    checks.push(service_check(service));
    if let Some(config) = &config {
        checks.extend(config.listen.iter().map(|&address| listen_check(address)));
        checks.extend(
            config
                .hub
                .as_ref()
                .map(|hub| hub_check(hub, &config.data_dir)),
        );
        checks.extend(config.cliproxyapi.as_deref().map(|url| {
            cliproxyapi_check(url, local_cliproxyapi::management(url, &config.data_dir))
        }));
    }
    checks
}

/// 1 when a check failed, else 0: warnings do not fail.
fn exit_code(checks: &[Check]) -> ExitCode {
    if checks.iter().any(|check| check.status == Status::Fail) {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// One line per check, then a summary line.
fn render(checks: &[Check]) -> String {
    let mut out = String::new();
    for check in checks {
        let marker = match check.status {
            Status::Pass => '✓',
            Status::Warn => '!',
            Status::Fail => '✗',
        };
        let _ = write!(out, "{marker} {}: {}", check.subject, check.detail);
        if let Some(hint) = &check.hint {
            let _ = write!(out, " — {hint}");
        }
        out.push('\n');
    }
    let count = |status| checks.iter().filter(|c| c.status == status).count();
    let (failed, warned) = (count(Status::Fail), count(Status::Warn));
    if failed == 0 && warned == 0 {
        let _ = writeln!(out, "all {} checks passed", checks.len());
    } else {
        let plural = if warned == 1 { "" } else { "s" };
        let _ = writeln!(out, "{failed} failed, {warned} warning{plural}");
    }
    out
}

/// The config file exists and parses. Without `explicit`, a missing default file is a failure,
/// as no account is set up yet, but the defaults the daemon runs on are returned for the
/// checks that follow.
fn config_check(explicit: Option<&Path>) -> (Check, Option<Config>) {
    const SUBJECT: &str = "config";
    if let Some(path) = explicit
        && !path.exists()
    {
        let check = Check::fail(
            SUBJECT,
            format!("{} not found", path.display()),
            "create it, or pass the daemon's config file with --config".into(),
        );
        return (check, None);
    }
    let config = match Config::load(explicit) {
        Ok(config) => config,
        Err(err) => {
            let check = Check::fail(
                SUBJECT,
                format!("does not parse: {err:#}"),
                "fix the file; `herder daemon` refuses to start on it too".into(),
            );
            return (check, None);
        }
    };
    let path = config.path.display().to_string();
    let check = if config.path.is_file() {
        let accounts = config.accounts.len();
        let plural = if accounts == 1 { "" } else { "s" };
        Check::pass(SUBJECT, format!("{path}, {accounts} account{plural}"))
    } else {
        Check::fail(
            SUBJECT,
            format!("{path} not found"),
            "claim this machine from the herder app (run: herder claim) and add an account \
             from it, which writes the file"
                .into(),
        )
    };
    (check, Some(config))
}

/// For each provider with accounts, its CLI runs; then each of its accounts is logged in. The
/// accounts of a provider whose CLI does not run are not checked: fix the CLI first.
fn provider_checks(config: &Config) -> Vec<Check> {
    let providers: BTreeMap<&str, &Provider> = config
        .accounts
        .values()
        .map(|account| (account.provider.as_str(), &account.provider))
        .collect();
    let logins = login::programs(&config.binaries, &config.clis);
    let mut checks = Vec::new();
    for (name, provider) in providers {
        let cli = cli_check(config, provider);
        let runs = cli.status == Status::Pass;
        checks.push(cli);
        if !runs {
            continue;
        }
        let accounts = config
            .accounts
            .iter()
            .filter(|(_, a)| a.provider == *provider);
        for (id, account) in accounts {
            checks.push(match &account.endpoint {
                Some(endpoint) => endpoint_check(id, &endpoint.url, name),
                None => account_check(id, account, logins.get(provider), name),
            });
        }
    }
    checks
}

/// `provider`'s CLI is found and `<binary> --version` runs.
fn cli_check(config: &Config, provider: &Provider) -> Check {
    let name = provider.as_str();
    let subject = format!("{name} CLI");
    let Some(program) = herder_daemon::accounts::program(provider, &config.binaries) else {
        return Check::fail(
            subject,
            format!("herder cannot run {name} sessions"),
            format!("remove the {name} accounts from {}", config.path.display()),
        );
    };
    let shown = program.display();
    // The binary a version manager's shim selects, never a shim of a tool not installed, which
    // could install it.
    let probed = match providers::resolve(&program) {
        Target::Uninstalled { shim, manager } => {
            return Check::fail(
                subject,
                format!(
                    "{} is a {manager} shim of a tool that is not installed",
                    shim.display()
                ),
                format!(
                    "install {name}'s CLI with {manager}, or remove it from {manager}'s config"
                ),
            );
        }
        Target::Binary(binary) => binary,
        Target::Missing => program.clone(),
    };
    match output(&probed, &["--version"]) {
        Ok(out) if out.status.success() => {
            Check::pass(subject, format!("{shown} {}", first_line(&out)))
        }
        Ok(out) => Check::fail(
            subject,
            format!(
                "`{shown} --version` failed ({}): {}",
                out.status,
                first_line(&out)
            ),
            format!("reinstall {name}'s CLI"),
        ),
        Err(err) if err.kind() == ErrorKind::NotFound => {
            let configured = config.binaries.contains_key(provider);
            let detail = if configured {
                format!("{shown} not found")
            } else {
                format!("{shown} not found on PATH")
            };
            let hint = if configured {
                format!(
                    "install it there, or fix [providers.{name}] binary in {}",
                    config.path.display()
                )
            } else {
                format!(
                    "install {name}'s CLI, or set [providers.{name}] binary in {}",
                    config.path.display()
                )
            };
            Check::fail(subject, detail, hint)
        }
        Err(err) => Check::fail(
            subject,
            format!("cannot run `{shown} --version`: {err}"),
            format!("reinstall {name}'s CLI"),
        ),
    }
}

/// The account is logged in, as its provider's own status check reports.
fn account_check(
    id: &AccountId,
    account: &AccountConfig,
    login: Option<&LoginProgram>,
    provider: &str,
) -> Check {
    let subject = format!("account {id} ({provider})");
    let dir = account.config_dir.as_deref();
    let location = dir.map_or_else(
        || "the CLI's default config dir".to_owned(),
        |dir| dir.display().to_string(),
    );
    let Some(login) = login else {
        return Check::warn(
            subject,
            format!("herder cannot check {provider} logins"),
            format!("make sure {provider} is logged in in {location}"),
        );
    };
    let relogin = || {
        format!(
            "log in again from a herder client (log in again on the account), or run: {}",
            login_command(login, dir)
        )
    };
    if let Some(dir) = dir
        && !dir.is_dir()
    {
        return Check::fail(
            subject,
            format!("config dir {} does not exist", dir.display()),
            format!(
                "create it and log in, run: mkdir -p {} && {}",
                quote(&dir.display().to_string()),
                login_command(login, Some(dir))
            ),
        );
    }
    match login::logged_in(login, dir) {
        Ok(true) => Check::pass(subject, format!("logged in, {location}")),
        Ok(false) => Check::fail(subject, format!("not logged in, {location}"), relogin()),
        Err(err) => Check::fail(subject, format!("cannot tell: {err}"), relogin()),
    }
}

/// An endpoint account needs no login: its endpoint `url` accepts TCP connections.
fn endpoint_check(id: &AccountId, url: &str, provider: &str) -> Check {
    let subject = format!("account {id} ({provider})");
    let hint = || {
        format!(
            "start the API server at {url}, or check that this machine can reach it (network, \
             firewall)"
        )
    };
    let target = url::Url::parse(url)
        .ok()
        .and_then(|url| Some((url.host_str()?.to_owned(), url.port_or_known_default()?)));
    let Some((host, port)) = target else {
        return Check::fail(
            subject,
            format!("endpoint {url} is not an http or https URL"),
            "fix its endpoint in the account's settings".into(),
        );
    };
    // An IPv6 host comes bracketed, which name resolution does not take.
    let host = host.trim_start_matches('[').trim_end_matches(']');
    match connect((host, port)) {
        Ok(()) => Check::pass(subject, format!("endpoint {url} reachable")),
        Err(detail) => Check::fail(subject, format!("endpoint {url} {detail}"), hint()),
    }
}

/// Whether some address `target` resolves to accepts a TCP connection; why not otherwise.
fn connect(target: impl ToSocketAddrs) -> Result<(), String> {
    let addresses = target
        .to_socket_addrs()
        .map_err(|err| format!("cannot be resolved: {err}"))?;
    let mut last = None;
    for address in addresses {
        match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
            Ok(_) => return Ok(()),
            Err(err) => last = Some(err),
        }
    }
    Err(last.map_or_else(
        || "resolves to no address".to_owned(),
        |err| format!("unreachable: {err}"),
    ))
}

/// The shell command that runs `login` in `dir`: the provider's own login, which herder runs
/// when it adds an account.
fn login_command(login: &LoginProgram, dir: Option<&Path>) -> String {
    let mut words = Vec::new();
    if let Some(dir) = dir {
        let dir = quote(&dir.display().to_string());
        words.extend(login.config_env.iter().map(|var| format!("{var}={dir}")));
    }
    words.push(quote(&login.program.display().to_string()));
    words.extend(login.args.iter().map(|arg| quote(arg)));
    words.join(" ")
}

/// `word` quoted for a POSIX shell when it needs it.
fn quote(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-~+=:,@%".contains(c));
    if plain {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

/// git is on `PATH`; `gh`, which herder tracks pull requests with, is too and logged in. A
/// missing or logged-out `gh` only warns, as herder runs sessions without it.
fn tool_checks(tools: &Tools) -> Vec<Check> {
    let git = match output(&tools.git, &["--version"]) {
        Ok(out) if out.status.success() => Check::pass("git", first_line(&out)),
        Ok(out) => Check::fail(
            "git",
            format!("`git --version` failed ({})", out.status),
            "reinstall git".into(),
        ),
        Err(err) if err.kind() == ErrorKind::NotFound => {
            Check::fail("git", "not found on PATH", "install git".into())
        }
        Err(err) => Check::fail(
            "git",
            format!("cannot run it: {err}"),
            "reinstall git".into(),
        ),
    };
    let gh = match output(&tools.gh, &["--version"]) {
        Ok(out) if out.status.success() => {
            let version = first_line(&out);
            match output(&tools.gh, &["auth", "status"]) {
                Ok(auth) if auth.status.success() => {
                    Check::pass("gh", format!("{version}, logged in"))
                }
                _ => Check::warn(
                    "gh",
                    format!("{version}, not logged in; herder cannot track pull requests"),
                    "run: gh auth login".into(),
                ),
            }
        }
        Ok(_) | Err(_) => Check::warn(
            "gh",
            "not found on PATH; herder cannot track pull requests",
            "install the GitHub CLI, then run: gh auth login".into(),
        ),
    };
    vec![git, gh]
}

/// Where the AUR package installs herder.
const PACKAGED: &str = "/usr/bin/herder";

/// A warning when both the installer's herder (`local`, in `~/.local/bin`) and the package's
/// (`packaged`) are installed, naming the one `herder` runs: the first on `path`. The other
/// one goes stale, as each only updates itself.
fn installs_check(local: &Path, packaged: &Path, path: &std::ffi::OsStr) -> Option<Check> {
    if !local.is_file() || !packaged.is_file() {
        return None;
    }
    let runs = std::env::split_paths(path)
        .map(|dir| dir.join("herder"))
        .find(|candidate| candidate == local || candidate == packaged);
    let detail = match runs {
        Some(runs) => format!(
            "both {} and {} are installed; `herder` runs {}",
            local.display(),
            packaged.display(),
            runs.display()
        ),
        None => format!(
            "both {} and {} are installed; neither is on PATH",
            local.display(),
            packaged.display()
        ),
    };
    Some(Check::warn(
        "herder binary",
        detail,
        format!(
            "keep the package's: rm {}, then run: herder service install",
            local.display()
        ),
    ))
}

/// The herder service (systemd on Linux, launchd on macOS) is installed, enabled and running.
/// On Linux without systemd it only warns: the daemon then runs under whatever this machine
/// starts it with.
fn service_check(state: Option<service::State>) -> Check {
    const SUBJECT: &str = "service";
    let Some(state) = state else {
        return Check::warn(
            SUBJECT,
            "no systemd on this machine",
            "start the daemon some other way, such as: herder daemon".into(),
        );
    };
    if !state.installed {
        Check::fail(
            SUBJECT,
            "not installed",
            "run: herder service install".into(),
        )
    } else if !state.enabled {
        Check::fail(
            SUBJECT,
            "installed but not enabled, so it does not start at boot",
            "run: herder service install".into(),
        )
    } else if !state.active {
        Check::fail(
            SUBJECT,
            "installed and enabled but not running",
            stopped_hint(cfg!(target_os = "macos")),
        )
    } else {
        Check::pass(SUBJECT, "installed, enabled and running")
    }
}

/// How to start a stopped service and find out why it stopped.
fn stopped_hint(macos: bool) -> String {
    format!(
        "run: herder service restart; see why it stopped {}",
        daemon_log(macos)
    )
}

/// Where to read the daemon's log: launchd logs it to a file on macOS, systemd to the journal
/// on Linux.
fn daemon_log(macos: bool) -> &'static str {
    if macos {
        "in ~/Library/Logs/herder/daemon.log"
    } else {
        "with: journalctl --user -u herder.service"
    }
}

/// The daemon accepts TCP connections on `address`, or on loopback when it listens on every
/// interface.
fn listen_check(address: SocketAddr) -> Check {
    let subject = format!("daemon on {address}");
    let mut target = address;
    if target.ip().is_unspecified() {
        target.set_ip(match address {
            SocketAddr::V4(_) => std::net::Ipv4Addr::LOCALHOST.into(),
            SocketAddr::V6(_) => std::net::Ipv6Addr::LOCALHOST.into(),
        });
    }
    match TcpStream::connect_timeout(&target, CONNECT_TIMEOUT) {
        Ok(_) => Check::pass(subject, "answers"),
        Err(err) => Check::fail(
            subject,
            format!("does not answer: {err}"),
            "start the daemon, run: herder service install (or herder daemon)".into(),
        ),
    }
}

/// The daemon is linked to the hub this host replicates to, as the running daemon on
/// `data_dir` says: by any of its ways there, the hub's address or a WireGuard
/// (`herder_daemon::hub::route`). Without a daemon to ask, whether the hub's address accepts
/// TCP connections from here.
fn hub_check(hub: &HubConfig, data_dir: &Path) -> Check {
    let why = match control::request_within(data_dir, &Request::HubLink, CONNECT_TIMEOUT) {
        Ok(Response::HubLink { connects, link }) => {
            return link_check(hub, connects, link, cfg!(target_os = "macos"));
        }
        Ok(Response::Error { message }) => format!("the daemon did not say: {message}"),
        Ok(_) => "the daemon gave another answer".to_owned(),
        Err(err) if not_running(&err) => "the daemon is not running".to_owned(),
        Err(err) if err.is::<NoAnswer>() => "the daemon did not answer".to_owned(),
        Err(err) => format!("the daemon did not answer: {err:#}"),
    };
    direct_hub_check(hub, &why)
}

/// Whether the control request failed with `err` because no daemon listens on the socket.
fn not_running(err: &anyhow::Error) -> bool {
    err.downcast_ref::<io::Error>().is_some_and(|err| {
        matches!(
            err.kind(),
            ErrorKind::NotFound | ErrorKind::ConnectionRefused
        )
    })
}

/// What the daemon says of its `link` to `hub`, and whether it `connects` to it at all.
fn link_check(hub: &HubConfig, connects: bool, link: Option<LinkState>, macos: bool) -> Check {
    let subject = format!("hub {}", hub.address);
    if !connects {
        return Check::warn(
            subject,
            "the daemon does not connect to it: it links to no hub, or with backup and secrets \
             both off",
            "turn backup or secrets on to connect; after changing the config, run: herder \
             service restart"
                .into(),
        );
    }
    let Some(link) = link else {
        return Check::warn(
            subject,
            "the daemon has not tried to connect yet",
            format!(
                "run herder doctor again in a moment; if this stays, see why {}",
                daemon_log(macos)
            ),
        );
    };
    match link.connected {
        Some(Way::Address) => Check::pass(subject, "connected at its address"),
        Some(way) => Check::pass(
            subject,
            format!(
                "connected {} (its address did not answer from this network when last tried)",
                way_name(&way)
            ),
        ),
        None if link.tried.is_empty() => Check::fail(
            subject,
            format!(
                "not connected: {}",
                link.error.as_deref().unwrap_or("no reason given")
            ),
            format!("see why {}", daemon_log(macos)),
        ),
        None => {
            let tried: Vec<String> = link
                .tried
                .iter()
                .map(|tried| format!("{}: {}", way_name(&tried.way), tried.error))
                .collect();
            Check::fail(
                subject,
                format!("not connected; tried {}", tried.join("; ")),
                "check the hub's daemon runs and that this machine can reach it: its address \
                 on its network (firewall), the hub's WireGuard, or a WireGuard imported with \
                 herder vpn import"
                    .to_owned(),
            )
        }
    }
}

/// How `way` reads in a check.
fn way_name(way: &Way) -> String {
    match way {
        Way::Address => "at its address".to_owned(),
        Way::HubWireguard => "through the hub's WireGuard".to_owned(),
        Way::Imported { name: Some(name) } => format!("through the imported WireGuard {name}"),
        Way::Imported { name: None } => "through an imported WireGuard".to_owned(),
    }
}

/// Whether `hub`'s address accepts TCP connections from here, which is all doctor can tell
/// without the daemon, and `why` it is all.
fn direct_hub_check(hub: &HubConfig, why: &str) -> Check {
    let subject = format!("hub {}", hub.address);
    match connect(hub.address.as_str()) {
        Ok(()) => Check::pass(
            subject,
            format!("reachable at its address (a direct check only, as {why})"),
        ),
        Err(detail) => Check::fail(
            subject,
            format!("{detail} (a direct check only, as {why})"),
            "check the hub's daemon runs and that this machine can reach its address (network, \
             firewall); the daemon can also reach it through WireGuard"
                .to_owned(),
        ),
    }
}

/// A hub's CLIProxyAPI at `url` answers its management API, `management`, and holds provider
/// credentials for the hosts' sessions.
fn cliproxyapi_check(url: &str, management: anyhow::Result<cliproxyapi::Management>) -> Check {
    let subject = format!("CLIProxyAPI {url}");
    let management = match management {
        Ok(management) => management,
        Err(err) => {
            return Check::fail(
                subject,
                format!("{err:#}"),
                "give the hub the proxy's management secret (see deploy/README.md)".into(),
            );
        }
    };
    match management.credentials() {
        Ok(0) => Check::warn(
            subject,
            "answers, and holds no provider credentials",
            "log the proxy in to a provider (see deploy/README.md); until then hosts' sessions \
             on it fail"
                .into(),
        ),
        Ok(count) => Check::pass(subject, format!("answers, and holds {count} credentials")),
        Err(err) => Check::fail(
            subject,
            format!("{err:#}"),
            "start the CLIProxyAPI next to the hub, with its management API on".into(),
        ),
    }
}

/// Runs `program` with `args` to completion, or kills it after [`COMMAND_TIMEOUT`].
fn output(program: &Path, args: &[&str]) -> io::Result<Output> {
    let mut child = Command::new(program)
        .args(args)
        .envs(providers::NO_AUTO_INSTALL)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let deadline = Instant::now() + COMMAND_TIMEOUT;
    loop {
        if child.try_wait()?.is_some() {
            return child.wait_with_output();
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(
                ErrorKind::TimedOut,
                format!("no answer within {} s", COMMAND_TIMEOUT.as_secs()),
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The first non-empty line `out` printed, on stdout, else on stderr.
fn first_line(out: &Output) -> String {
    [&out.stdout, &out.stderr]
        .into_iter()
        .flat_map(|bytes| {
            String::from_utf8_lossy(bytes)
                .lines()
                .map(str::trim)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .find(|line| !line.is_empty())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use herder_daemon::hub::route::Tried;

    /// Installs `script` as the executable `to` through `cp`, so no file this process holds
    /// open for writing is run (see `tests/release.rs`: that fails with "Text file busy").
    fn install(dir: &Path, name: &str, script: &str) -> PathBuf {
        let source = dir.join(format!("{name}.source"));
        std::fs::write(&source, script).unwrap();
        std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o755)).unwrap();
        let to = dir.join(name);
        let status = Command::new("cp").arg(&source).arg(&to).status().unwrap();
        assert!(status.success());
        to
    }

    /// A claude that answers `--version`, and `auth status --json` from whether its config
    /// dir holds `logged-in`.
    const FAKE_CLAUDE: &str = r#"#!/bin/sh
case "$1" in
  --version) echo "2.1.0 (Claude Code)" ;;
  auth) if [ -e "$CLAUDE_CONFIG_DIR/logged-in" ]; then v=true; else v=false; fi
        echo "{\"loggedIn\": $v}" ;;
esac
"#;

    fn check(status: Status, subject: &str) -> Check {
        Check::new(status, subject, "detail", None)
    }

    fn statuses(checks: &[Check]) -> Vec<(Status, &str)> {
        checks
            .iter()
            .map(|c| (c.status, c.subject.as_str()))
            .collect()
    }

    #[test]
    fn two_installs_warn_naming_the_one_on_path_first() {
        let tmp = tempfile::tempdir().unwrap();
        let local_dir = tmp.path().join("home/.local/bin");
        let usr_bin = tmp.path().join("usr/bin");
        let local = local_dir.join("herder");
        let packaged = usr_bin.join("herder");
        std::fs::create_dir_all(&local_dir).unwrap();
        std::fs::create_dir_all(&usr_bin).unwrap();
        std::fs::write(&packaged, "").unwrap();
        let path = |dirs: &[&Path]| std::env::join_paths(dirs).unwrap();

        assert_eq!(
            installs_check(&local, &packaged, &path(&[&local_dir, &usr_bin])),
            None
        );

        std::fs::write(&local, "").unwrap();
        let check = installs_check(&local, &packaged, &path(&[&local_dir, &usr_bin])).unwrap();
        assert_eq!(check.status, Status::Warn);
        assert!(
            check
                .detail
                .ends_with(&format!("`herder` runs {}", local.display())),
            "{}",
            check.detail
        );
        let check = installs_check(&local, &packaged, &path(&[&usr_bin, &local_dir])).unwrap();
        assert!(
            check
                .detail
                .ends_with(&format!("`herder` runs {}", packaged.display())),
            "{}",
            check.detail
        );
        assert!(
            check
                .hint
                .unwrap()
                .contains(&format!("rm {}", local.display()))
        );
    }

    #[test]
    fn exits_non_zero_only_when_a_check_failed() {
        let pass = check(Status::Pass, "a");
        let warn = check(Status::Warn, "b");
        let fail = check(Status::Fail, "c");
        assert_eq!(exit_code(&[pass.clone(), warn.clone()]), ExitCode::SUCCESS);
        assert_eq!(exit_code(&[pass, warn, fail]), ExitCode::FAILURE);
    }

    #[test]
    fn renders_a_line_per_check_with_hints_and_a_summary() {
        let checks = [
            Check::pass("git", "git version 2.47.0"),
            Check::warn("gh", "not found on PATH", "install it".into()),
            Check::fail(
                "service",
                "not installed",
                "run: herder service install".into(),
            ),
        ];
        assert_eq!(
            render(&checks),
            "✓ git: git version 2.47.0\n\
             ! gh: not found on PATH — install it\n\
             ✗ service: not installed — run: herder service install\n\
             1 failed, 1 warning\n"
        );
        assert_eq!(
            render(&[Check::pass("git", "ok")]),
            "✓ git: ok\nall 1 checks passed\n"
        );
    }

    #[test]
    fn a_missing_config_fails_and_skips_the_checks_that_need_it() {
        let dir = tempfile::tempdir().unwrap();
        let tools = Tools {
            git: install(dir.path(), "git", "#!/bin/sh\necho 'git version 2.47.0'\n"),
            gh: dir.path().join("no-gh"),
        };
        let missing = dir.path().join("daemon.toml");
        let checks = checks(Some(&missing), &tools, None);
        assert_eq!(
            statuses(&checks),
            [
                (Status::Fail, "config"),
                (Status::Pass, "git"),
                (Status::Warn, "gh"),
                (Status::Warn, "service"),
            ]
        );
        assert!(checks[0].detail.contains("not found"), "{:?}", checks[0]);
        assert_eq!(exit_code(&checks), ExitCode::FAILURE);
    }

    #[test]
    fn a_config_that_does_not_parse_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("daemon.toml");
        std::fs::write(&path, "listen = 7\n").unwrap();
        let (check, config) = config_check(Some(&path));
        assert_eq!(check.status, Status::Fail);
        assert!(check.detail.starts_with("does not parse"), "{check:?}");
        assert!(config.is_none());
    }

    /// A config with two claude accounts, one logged in, and a codex account whose CLI is
    /// missing.
    fn accounts_config(dir: &Path) -> Config {
        let claude = install(dir, "claude", FAKE_CLAUDE);
        let (logged_in, logged_out) = (dir.join("in"), dir.join("out"));
        std::fs::create_dir_all(&logged_in).unwrap();
        std::fs::create_dir_all(&logged_out).unwrap();
        std::fs::write(logged_in.join("logged-in"), "").unwrap();
        let path = dir.join("daemon.toml");
        std::fs::write(
            &path,
            format!(
                r#"
data_dir = "{dir}/data"

[[accounts]]
id = "claude-in"
provider = "claude"
config_dir = "{dir}/in"

[[accounts]]
id = "claude-out"
provider = "claude"
config_dir = "{dir}/out"

[[accounts]]
id = "claude-gone"
provider = "claude"
config_dir = "{dir}/gone"

[[accounts]]
id = "codex-main"
provider = "codex"

[providers.claude]
binary = "{claude}"

[providers.codex]
binary = "{dir}/no-codex"
"#,
                dir = dir.display(),
                claude = claude.display(),
            ),
        )
        .unwrap();
        let (check, config) = config_check(Some(&path));
        assert_eq!(check.status, Status::Pass, "{check:?}");
        assert!(check.detail.ends_with("4 accounts"), "{check:?}");
        config.unwrap()
    }

    #[test]
    fn an_endpoint_account_is_checked_by_reaching_its_endpoint_not_by_a_login() {
        let dir = tempfile::tempdir().unwrap();
        let claude = install(dir.path(), "claude", FAKE_CLAUDE);
        let codex = install(dir.path(), "codex", "#!/bin/sh\necho 'codex-cli 0.166.0'\n");
        let up = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let down = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let down_port = down.local_addr().unwrap().port();
        drop(down);
        let path = dir.path().join("daemon.toml");
        std::fs::write(
            &path,
            format!(
                r#"
[[accounts]]
id = "fleet-up"
provider = "claude"
endpoint = "http://{up}"
key = "cpa-client-key"

[[accounts]]
id = "fleet-down"
provider = "claude"
endpoint = "http://127.0.0.1:{down_port}/v1"
key = "cpa-client-key"

[[accounts]]
id = "codex-fleet"
provider = "codex"
endpoint = "http://{up}"
key = "cpa-client-key"

[providers.claude]
binary = "{claude}"

[providers.codex]
binary = "{codex}"
"#,
                up = up.local_addr().unwrap(),
                claude = claude.display(),
                codex = codex.display(),
            ),
        )
        .unwrap();
        let (_, config) = config_check(Some(&path));
        let checks = provider_checks(&config.unwrap());
        assert_eq!(
            statuses(&checks),
            [
                (Status::Pass, "claude CLI"),
                (Status::Fail, "account fleet-down (claude)"),
                (Status::Pass, "account fleet-up (claude)"),
                (Status::Pass, "codex CLI"),
                (Status::Pass, "account codex-fleet (codex)"),
            ]
        );
        assert!(checks[4].detail.contains("reachable"), "{:?}", checks[4]);
        assert!(checks[1].detail.contains("unreachable"), "{:?}", checks[1]);
        assert!(checks[2].detail.contains("reachable"), "{:?}", checks[2]);
        for check in &checks {
            assert!(!format!("{check:?}").contains("cpa-client-key"));
        }
    }

    #[test]
    fn a_mise_shim_of_an_uninstalled_cli_is_not_run() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = accounts_config(dir.path());
        // A fake mise that names no installed tool; run as a shim, it would start an install.
        let marker = dir.path().join("installing");
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let mise = install(
            &bin,
            "mise",
            &format!(
                "#!/bin/sh\n[ \"$1\" = which ] && exit 1\ntouch '{}'\n",
                marker.display()
            ),
        );
        let shims = dir.path().join("mise/shims");
        std::fs::create_dir_all(&shims).unwrap();
        std::os::unix::fs::symlink(&mise, shims.join("claude")).unwrap();
        config
            .binaries
            .insert(Provider::Claude, shims.join("claude"));
        let check = cli_check(&config, &Provider::Claude);
        assert_eq!(check.status, Status::Fail);
        assert!(
            check
                .detail
                .ends_with("is a mise shim of a tool that is not installed"),
            "{check:?}"
        );
        assert!(!marker.exists());
    }

    #[test]
    fn checks_each_providers_cli_and_each_accounts_login() {
        let dir = tempfile::tempdir().unwrap();
        let config = accounts_config(dir.path());
        let checks = provider_checks(&config);
        assert_eq!(
            statuses(&checks),
            [
                (Status::Pass, "claude CLI"),
                (Status::Fail, "account claude-gone (claude)"),
                (Status::Pass, "account claude-in (claude)"),
                (Status::Fail, "account claude-out (claude)"),
                (Status::Fail, "codex CLI"),
            ]
        );
        assert!(
            checks[0].detail.ends_with("2.1.0 (Claude Code)"),
            "{:?}",
            checks[0]
        );
        let claude = config.binaries[&Provider::Claude].display().to_string();
        let out = dir.path().join("out");
        assert_eq!(
            checks[3].hint.as_deref(),
            Some(
                format!(
                    "log in again from a herder client (log in again on the account), or run: \
                     CLAUDE_CONFIG_DIR={} {claude}",
                    out.display()
                )
                .as_str()
            )
        );
        assert!(
            checks[1].detail.contains("does not exist"),
            "{:?}",
            checks[1]
        );
        assert!(
            checks[4].detail.ends_with("no-codex not found"),
            "{:?}",
            checks[4]
        );
        assert!(
            checks[4]
                .hint
                .as_deref()
                .is_some_and(|h| h.contains("[providers.codex] binary")),
            "{:?}",
            checks[4]
        );
    }

    #[test]
    fn login_commands_quote_what_the_shell_would_split() {
        let login = &login::programs(&Default::default(), &Default::default())[&Provider::Codex];
        assert_eq!(
            login_command(login, Some(Path::new("/home/ann/my codex"))),
            "CODEX_HOME='/home/ann/my codex' codex login --device-auth"
        );
        assert_eq!(login_command(login, None), "codex login --device-auth");
        assert_eq!(quote("it's"), r"'it'\''s'");
    }

    #[test]
    fn gh_missing_or_logged_out_only_warns() {
        let dir = tempfile::tempdir().unwrap();
        let git = install(dir.path(), "git", "#!/bin/sh\necho 'git version 2.47.0'\n");
        let logged_out = install(
            dir.path(),
            "gh",
            "#!/bin/sh\n[ \"$1\" = --version ] && { echo 'gh version 2.60.0'; exit 0; }\nexit 1\n",
        );
        let checks = tool_checks(&Tools {
            git: git.clone(),
            gh: logged_out,
        });
        assert_eq!(
            statuses(&checks),
            [(Status::Pass, "git"), (Status::Warn, "gh")]
        );
        assert_eq!(checks[1].hint.as_deref(), Some("run: gh auth login"));
        let logged_in = install(dir.path(), "gh-ok", "#!/bin/sh\necho 'gh version 2.60.0'\n");
        let checks = tool_checks(&Tools { git, gh: logged_in });
        assert_eq!(checks[1].status, Status::Pass);
        assert_eq!(checks[1].detail, "gh version 2.60.0, logged in");
        let checks = tool_checks(&Tools {
            git: dir.path().join("no-git"),
            gh: dir.path().join("no-gh"),
        });
        assert_eq!(
            statuses(&checks),
            [(Status::Fail, "git"), (Status::Warn, "gh")]
        );
    }

    #[test]
    fn service_fails_until_installed_enabled_and_running_and_warns_without_systemd() {
        let state = |installed, enabled, active| {
            service_check(Some(service::State {
                installed,
                enabled,
                active,
            }))
        };
        assert_eq!(state(true, true, true).status, Status::Pass);
        for (check, hint) in [
            (state(false, false, false), "run: herder service install"),
            (state(true, false, true), "run: herder service install"),
        ] {
            assert_eq!(check.status, Status::Fail);
            assert_eq!(check.hint.as_deref(), Some(hint));
        }
        let stopped = state(true, true, false);
        assert_eq!(stopped.status, Status::Fail);
        assert!(
            stopped
                .hint
                .unwrap()
                .starts_with("run: herder service restart")
        );
        assert_eq!(service_check(None).status, Status::Warn);
    }

    #[test]
    fn a_stopped_service_points_to_its_own_log() {
        assert_eq!(
            stopped_hint(true),
            "run: herder service restart; see why it stopped in ~/Library/Logs/herder/daemon.log"
        );
        assert!(!stopped_hint(true).contains("journalctl"));
        assert_eq!(
            stopped_hint(false),
            "run: herder service restart; see why it stopped with: journalctl --user -u herder.service"
        );
    }

    #[test]
    fn listen_and_hub_checks_connect() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let open = listener.local_addr().unwrap();
        // Nothing can listen on port 0, so no parallel test can take it the way it could a
        // freed port.
        let closed = SocketAddr::from(([127, 0, 0, 1], 0));
        assert_eq!(listen_check(open).status, Status::Pass);
        assert_eq!(listen_check(closed).status, Status::Fail);
        let every = SocketAddr::from(([0, 0, 0, 0], open.port()));
        assert_eq!(listen_check(every).status, Status::Pass);
        // No daemon runs on this data dir: only the hub's address is checked, and says so.
        let data_dir = tempfile::tempdir().unwrap();
        let hub = |address: SocketAddr| {
            hub_check(
                &HubConfig::new(address.to_string(), "ab".into(), None),
                data_dir.path(),
            )
        };
        let reachable = hub(open);
        assert_eq!(reachable.status, Status::Pass);
        assert_eq!(
            reachable.detail,
            "reachable at its address (a direct check only, as the daemon is not running)"
        );
        let unreachable = hub(closed);
        assert_eq!(unreachable.status, Status::Fail);
        assert!(
            unreachable
                .detail
                .ends_with("(a direct check only, as the daemon is not running)"),
            "{}",
            unreachable.detail
        );
    }

    /// A daemon on `data_dir`'s control socket that answers one request with `response`.
    fn fake_daemon(data_dir: &Path, response: &Response) -> std::thread::JoinHandle<Request> {
        use std::io::{BufRead, Write};
        let listener =
            std::os::unix::net::UnixListener::bind(data_dir.join(control::SOCKET)).unwrap();
        let mut answer = serde_json::to_string(response).unwrap();
        answer.push('\n');
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            io::BufReader::new(&stream).read_line(&mut line).unwrap();
            (&stream).write_all(answer.as_bytes()).unwrap();
            serde_json::from_str(&line).unwrap()
        })
    }

    /// The hub's address does not answer from here, but the daemon is connected through
    /// WireGuard: the hub passes, saying how, and its address is never tried.
    #[test]
    fn the_hub_is_checked_by_asking_the_daemon_how_it_is_connected() {
        let data_dir = tempfile::tempdir().unwrap();
        let daemon = fake_daemon(
            data_dir.path(),
            &Response::HubLink {
                connects: true,
                link: Some(LinkState {
                    connected: Some(Way::HubWireguard),
                    tried: Vec::new(),
                    error: None,
                }),
            },
        );
        // Port 0 never answers.
        let hub = HubConfig::new("127.0.0.1:0".into(), "ab".into(), None);
        let check = hub_check(&hub, data_dir.path());
        assert_eq!(daemon.join().unwrap(), Request::HubLink);
        assert_eq!(
            check,
            Check::pass(
                "hub 127.0.0.1:0",
                "connected through the hub's WireGuard (its address did not answer from this \
                 network when last tried)"
            )
        );
    }

    #[test]
    fn a_hub_link_fails_only_when_no_way_connects_and_names_each_way_tried() {
        let hub = HubConfig::new("172.20.40.200:7447".into(), "ab".into(), None);
        let link = |connected, tried, error: Option<&str>| {
            Some(LinkState {
                connected,
                tried,
                error: error.map(str::to_owned),
            })
        };
        let at_address = link_check(
            &hub,
            true,
            link(Some(Way::Address), Vec::new(), None),
            false,
        );
        assert_eq!(
            at_address,
            Check::pass("hub 172.20.40.200:7447", "connected at its address")
        );
        let imported = Way::Imported {
            name: Some("Home".into()),
        };
        let through_imported =
            link_check(&hub, true, link(Some(imported), Vec::new(), None), false);
        assert_eq!(through_imported.status, Status::Pass);
        assert!(
            through_imported
                .detail
                .starts_with("connected through the imported WireGuard Home")
        );

        let tried = vec![
            Tried {
                way: Way::Address,
                error: "no answer in 5s".into(),
            },
            Tried {
                way: Way::HubWireguard,
                error: "not enrolled with this hub".into(),
            },
            Tried {
                way: Way::Imported { name: None },
                error: "none imported on this machine".into(),
            },
        ];
        let down = link_check(
            &hub,
            true,
            link(None, tried, Some("no answer in 5s")),
            false,
        );
        assert_eq!(down.status, Status::Fail);
        assert_eq!(
            down.detail,
            "not connected; tried at its address: no answer in 5s; through the hub's \
             WireGuard: not enrolled with this hub; through an imported WireGuard: none \
             imported on this machine"
        );
        // Connected, then refused: no way failed, the hub did.
        let refused = link_check(
            &hub,
            true,
            link(None, Vec::new(), Some("the hub refused: unknown device")),
            true,
        );
        assert_eq!(refused.status, Status::Fail);
        assert_eq!(
            refused.detail,
            "not connected: the hub refused: unknown device"
        );
        assert_eq!(
            refused.hint.as_deref(),
            Some("see why in ~/Library/Logs/herder/daemon.log")
        );

        // Not tried yet: each system's log.
        let mac = link_check(&hub, true, None, true);
        assert_eq!(mac.status, Status::Warn);
        assert!(
            mac.hint
                .unwrap()
                .ends_with("in ~/Library/Logs/herder/daemon.log")
        );
        let linux = link_check(&hub, true, None, false).hint.unwrap();
        assert!(linux.ends_with("with: journalctl --user -u herder.service"));

        // Linked with backup and secrets off, the daemon never connects, and says so rather
        // than what it last heard.
        let off = link_check(
            &hub,
            false,
            link(Some(Way::Address), Vec::new(), None),
            false,
        );
        assert_eq!(off.status, Status::Warn);
        assert!(off.detail.contains("backup and secrets"), "{}", off.detail);
    }

    /// A CLIProxyAPI management API answering every request with `answer`, a status line and
    /// JSON body, for as long as the test runs; its base URL.
    fn fake_cliproxyapi(answer: &'static str) -> String {
        use std::io::{Read, Write};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut request = [0u8; 4096];
                let read = stream.read(&mut request).unwrap();
                let request = String::from_utf8_lossy(&request[..read]);
                let (status, body) = if request.contains("Bearer management-secret")
                    && request.starts_with("GET /v8/management/credentials ")
                {
                    answer.split_once('\n').unwrap()
                } else {
                    ("401 Unauthorized", "{}")
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        url
    }

    #[test]
    fn a_hubs_cliproxyapi_is_checked_through_its_management_api() {
        let management = |url: &str, secret: &str| {
            Ok(cliproxyapi::Management::new(
                url,
                herder_protocol::SecretValue::new(secret).unwrap(),
            ))
        };
        let two = fake_cliproxyapi("200 OK\n{\"files\":[{\"id\":\"a\"},{\"id\":\"b\"}]}");
        let check = cliproxyapi_check(&two, management(&two, "management-secret"));
        assert_eq!(check.status, Status::Pass, "{}", check.detail);
        assert!(
            check.detail.contains("holds 2 credentials"),
            "{}",
            check.detail
        );
        // A wrong secret is refused, and said so.
        let check = cliproxyapi_check(&two, management(&two, "wrong"));
        assert_eq!(check.status, Status::Fail);
        assert!(
            check.detail.contains("refused the management secret"),
            "{}",
            check.detail
        );
        // No credentials: the hosts' sessions cannot run on it yet.
        let none = fake_cliproxyapi("200 OK\n{\"files\":[]}");
        let check = cliproxyapi_check(&none, management(&none, "management-secret"));
        assert_eq!(check.status, Status::Warn);
        // Nothing listening.
        let closed = "http://127.0.0.1:1";
        let check = cliproxyapi_check(closed, management(closed, "management-secret"));
        assert_eq!(check.status, Status::Fail);
        let check = cliproxyapi_check(closed, Err(anyhow::anyhow!("no secret")));
        assert_eq!(check.status, Status::Fail);
    }
}
