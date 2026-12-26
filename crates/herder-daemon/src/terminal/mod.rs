//! Terminals: programs on a pseudo-terminal, for the daemon's owners.
//!
//! A shell terminal runs the user's login shell (`$SHELL -l`, or `/bin/sh -l`) in a session's
//! worktree; a login terminal runs a provider's own login for an account being added
//! ([`crate::login`]), an install terminal a provider's installer, its first line the command
//! it runs (`$ npm install -g …`) so the owner can tell what failed. All get `TERM=xterm-256color`. A terminal outlives the clients that use it: detaching, or disconnecting,
//! leaves the shell running. Everything it writes is kept in a scrollback ring of the last
//! [`SCROLLBACK`] bytes; attaching replays the scrollback as one `terminal_output` message,
//! then streams live output. The bytes are ephemeral: never journaled, and gone once the
//! terminal closes.
//!
//! Any attached client may type into a terminal or resize it; the latest resize wins. A client
//! more than [`TERMINAL_BACKLOG`](crate::fanout::TERMINAL_BACKLOG) messages behind is disconnected
//! rather than buffered without bound; it reconnects and re-attaches to get the scrollback.
//!
//! A terminal closes when its shell exits, or when an owner closes it ([`Terminals::close`]),
//! its session is archived ([`KillOnArchive`]) or the daemon stops ([`Terminals::close_all`]),
//! which hang the shell up. A job the shell left in the background runs on, its output read but
//! no longer kept or sent. The owners' terminal list ([`Fanout::terminals_changed`]) is updated
//! on every open and close; a close is announced first with the shell's exit code
//! ([`Fanout::terminal_closed`]).
//!
//! Owner-only access is enforced before commands get here, by [`crate::auth::authorize`].

use std::collections::{BTreeMap, VecDeque};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};

use herder_protocol::{
    Account, AccountId, Bytes, ErrorCode, ErrorInfo, Event, EventBody, Item, ItemId, Provider,
    ServerMessage, SessionHead, SessionId, SessionStatus, Terminal, TerminalId, TerminalPurpose,
};
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use tracing::{debug, info, warn};

use crate::fanout::{Fanout, Outbox};
use crate::session::EventSink;

/// Bytes of output each terminal keeps for clients that attach later.
pub const SCROLLBACK: usize = 1024 * 1024;

/// Largest read from a terminal, and so the largest live `terminal_output` message.
const READ_CHUNK: usize = 16 * 1024;

/// The shell terminals run: `$SHELL`, or `/bin/sh` when it is unset.
pub fn login_shell() -> PathBuf {
    std::env::var_os("SHELL")
        .filter(|shell| !shell.is_empty())
        .map_or_else(|| PathBuf::from("/bin/sh"), PathBuf::from)
}

/// How long a terminal's last output is waited for once its program has exited. Only a job left
/// in the background, which may hold the terminal open for good, makes it take this long.
const DRAIN: std::time::Duration = std::time::Duration::from_secs(1);

/// Runs once a login terminal's program exits, with its exit code; returns a last line of
/// output for the terminal.
pub(crate) type OnExit = Box<dyn FnOnce(Option<i32>) -> String + Send>;

/// What runs alongside a terminal's program besides relaying it.
#[derive(Default)]
struct Hooks {
    on_exit: Option<OnExit>,
    /// Written to the terminal's output before anything its program prints.
    first: Vec<u8>,
}

/// What a login terminal does besides relaying the login.
pub(crate) struct LoginHooks {
    /// Whether the login has logged in; polled every [`LOGIN_POLL`] while it runs.
    pub done: Box<dyn Fn() -> bool + Send>,
    /// Gets the login's exit code once it exits, and returns a last line of output, shown
    /// before the terminal closes.
    pub on_exit: OnExit,
}

/// How often a running login is checked for having logged in.
const LOGIN_POLL: std::time::Duration = std::time::Duration::from_secs(3);

/// Every open terminal on this daemon. Cheap to clone.
#[derive(Clone)]
pub struct Terminals {
    inner: Arc<Inner>,
}

struct Inner {
    fanout: Arc<Fanout>,
    shell: PathBuf,
    /// Open terminals, ordered by id, which is a ULID: oldest first.
    open: Mutex<BTreeMap<TerminalId, Arc<Term>>>,
}

/// One open terminal.
struct Term {
    /// What it runs.
    purpose: TerminalPurpose,
    /// The pty's controlling side, for resizing.
    master: Mutex<Box<dyn MasterPty + Send>>,
    /// The shell's input.
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    /// Hangs the shell up; `None` once it exited, as its process id may then be another's.
    killer: Mutex<Option<Box<dyn ChildKiller + Send + Sync>>>,
    output: Mutex<Output>,
}

#[derive(Default)]
struct Output {
    scrollback: VecDeque<u8>,
    /// Clients streaming the output.
    attached: Vec<Arc<Outbox>>,
    /// Whether the last of the output is out: a background job's is dropped from then on.
    ended: bool,
}

impl Terminals {
    /// No terminals yet; new ones run `shell` and are announced through `fanout`.
    pub fn new(fanout: Arc<Fanout>, shell: PathBuf) -> Self {
        Self {
            inner: Arc::new(Inner {
                fanout,
                shell,
                open: Mutex::new(BTreeMap::new()),
            }),
        }
    }

    /// Every open terminal, oldest first.
    pub fn list(&self) -> Vec<Terminal> {
        list(&self.inner.lock())
    }

    /// Opens a shell of `cols` by `rows` in `cwd`, the worktree of `session_id`, and attaches
    /// `outbox`. The new terminal list is queued before any of its output.
    pub(crate) fn open(
        &self,
        session_id: SessionId,
        cwd: &Path,
        cols: u16,
        rows: u16,
        outbox: &Arc<Outbox>,
    ) -> Result<TerminalId, ErrorInfo> {
        let mut command = CommandBuilder::new(&self.inner.shell);
        command.arg("-l");
        command.cwd(cwd);
        let purpose = TerminalPurpose::Shell { session_id };
        self.spawn(purpose, command, cols, rows, outbox, Hooks::default())
    }

    /// Opens a terminal of `cols` by `rows` running `command`, the login of `account_id`, and
    /// attaches `outbox`. The new terminal list is queued before any of its output. Once
    /// `hooks.done` says the login has logged in, it is hung up; once it exits, `hooks.on_exit`
    /// runs.
    pub(crate) fn open_login(
        &self,
        account_id: AccountId,
        command: CommandBuilder,
        cols: u16,
        rows: u16,
        outbox: &Arc<Outbox>,
        hooks: LoginHooks,
    ) -> Result<TerminalId, ErrorInfo> {
        let LoginHooks { done, on_exit } = hooks;
        let purpose = TerminalPurpose::Login { account_id };
        let hooks = Hooks {
            on_exit: Some(on_exit),
            ..Hooks::default()
        };
        let terminal_id = self.spawn(purpose, command, cols, rows, outbox, hooks)?;
        let inner = Arc::clone(&self.inner);
        let id = terminal_id.clone();
        let watching = std::thread::Builder::new()
            .name(format!("login-{terminal_id}"))
            .spawn(move || {
                loop {
                    std::thread::sleep(LOGIN_POLL);
                    let Some(term) = inner.lock().get(&id).cloned() else {
                        return;
                    };
                    if done() {
                        info!(terminal_id = %id, "logged in; hanging up the login");
                        term.hang_up();
                        return;
                    }
                }
            });
        if let Err(err) = watching {
            warn!(%terminal_id, "cannot watch the login; it adds its account once it exits: {err}");
        }
        Ok(terminal_id)
    }

    /// Opens a terminal of `cols` by `rows` running `command`, the installer of `provider`.
    pub(crate) fn open_install(
        &self,
        provider: Provider,
        command: CommandBuilder,
        cols: u16,
        rows: u16,
        outbox: &Arc<Outbox>,
        on_exit: OnExit,
    ) -> Result<TerminalId, ErrorInfo> {
        let first = format!("$ {}\r\n", command_line(command.get_argv())).into_bytes();
        let hooks = Hooks {
            on_exit: Some(on_exit),
            first,
        };
        let purpose = TerminalPurpose::Install { provider };
        self.spawn(purpose, command, cols, rows, outbox, hooks)
    }

    fn spawn(
        &self,
        purpose: TerminalPurpose,
        mut command: CommandBuilder,
        cols: u16,
        rows: u16,
        outbox: &Arc<Outbox>,
        mut hooks: Hooks,
    ) -> Result<TerminalId, ErrorInfo> {
        let size = size(cols, rows)?;
        let pair = native_pty_system()
            .openpty(size)
            .map_err(|err| internal("cannot open a pseudo-terminal", &err))?;
        command.env("TERM", "xterm-256color");
        let child = pair
            .slave
            .spawn_command(command)
            .map_err(|err| internal("cannot start the terminal's program", &err))?;
        // The program holds the only other handle to its side, so reads end once it exits; on
        // Linux, once the jobs it started have too.
        drop(pair.slave);
        let reader = pair
            .master
            .try_clone_reader()
            .map_err(|err| internal("cannot read the pseudo-terminal", &err))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|err| internal("cannot write to the pseudo-terminal", &err))?;
        let terminal_id = TerminalId::new(ulid::Ulid::generate().to_string());
        let term = Arc::new(Term {
            purpose: purpose.clone(),
            master: Mutex::new(pair.master),
            writer: Arc::new(Mutex::new(writer)),
            killer: Mutex::new(Some(child.clone_killer())),
            output: Mutex::new(Output::default()),
        });
        {
            let mut open = self.inner.lock();
            open.insert(terminal_id.clone(), Arc::clone(&term));
            self.inner.fanout.terminals_changed(&list(&open));
        }
        lock(&term.output).attached.push(Arc::clone(outbox));
        // Before the reader starts, so it comes before the program's output.
        let first = std::mem::take(&mut hooks.first);
        if !first.is_empty() {
            term.publish(&terminal_id, &first);
        }
        info!(%terminal_id, ?purpose, "terminal opened");
        let terminals = self.clone();
        let opened = Arc::clone(&term);
        let id = terminal_id.clone();
        // The exit hook runs on the waiting thread: a login's adds its account, which pulls
        // the skill library on the runtime, and panicked there without one.
        let runtime = tokio::runtime::Handle::try_current().ok();
        let spawned = read_output(&terminal_id, &term, reader).and_then(|drained| {
            std::thread::Builder::new()
                .name(format!("terminal-{terminal_id}"))
                .spawn(move || {
                    let _runtime = runtime.as_ref().map(tokio::runtime::Handle::enter);
                    terminals.wait(&id, &term, child, &drained, hooks);
                })
        });
        if let Err(err) = spawned {
            // The reader may have started.
            opened.end(&terminal_id, &[]);
            if let Some(term) = self.inner.remove(&terminal_id) {
                term.hang_up();
            }
            return Err(internal("cannot start the terminal's threads", &err));
        }
        Ok(terminal_id)
    }

    /// Streams the terminal to `outbox`, starting with its scrollback. Attaching twice is a
    /// no-op.
    pub(crate) fn attach(
        &self,
        terminal_id: &TerminalId,
        outbox: &Arc<Outbox>,
    ) -> Result<(), ErrorInfo> {
        let term = self.get(terminal_id)?;
        let mut output = lock(&term.output);
        if output.ended {
            return Err(not_found(terminal_id));
        }
        if output.is_attached(outbox) {
            return Ok(());
        }
        if !output.scrollback.is_empty() {
            let data = output.scrollback.iter().copied().collect();
            outbox.push(ServerMessage::TerminalOutput {
                terminal_id: terminal_id.clone(),
                data: Bytes(data),
            });
        }
        output.attached.push(Arc::clone(outbox));
        Ok(())
    }

    /// Stops streaming the terminal to `outbox`; the shell keeps running.
    pub(crate) fn detach(
        &self,
        terminal_id: &TerminalId,
        outbox: &Arc<Outbox>,
    ) -> Result<(), ErrorInfo> {
        let term = self.get(terminal_id)?;
        lock(&term.output)
            .attached
            .retain(|other| !Arc::ptr_eq(other, outbox));
        Ok(())
    }

    /// Hangs the terminal's program up for an owner, attached or not; it closes once the
    /// program exits, running its exit hook as for any other exit.
    pub(crate) fn close(&self, terminal_id: &TerminalId) -> Result<(), ErrorInfo> {
        let term = self.get(terminal_id)?;
        info!(%terminal_id, "closing the terminal on request");
        term.hang_up();
        Ok(())
    }

    /// Resizes the terminal for a client attached to it.
    pub(crate) fn resize(
        &self,
        terminal_id: &TerminalId,
        outbox: &Arc<Outbox>,
        cols: u16,
        rows: u16,
    ) -> Result<(), ErrorInfo> {
        let size = size(cols, rows)?;
        let term = self.attached(terminal_id, outbox)?;
        lock(&term.master)
            .resize(size)
            .map_err(|err| internal("cannot resize the terminal", &err))
    }

    /// Writes `data` to the shell's input for a client attached to it.
    pub(crate) async fn input(
        &self,
        terminal_id: &TerminalId,
        outbox: &Arc<Outbox>,
        data: Vec<u8>,
    ) -> Result<(), ErrorInfo> {
        let writer = Arc::clone(&self.attached(terminal_id, outbox)?.writer);
        // A shell that is not reading fills the pty's buffer and blocks the write.
        tokio::task::spawn_blocking(move || {
            let mut writer = lock(&writer);
            writer.write_all(&data).and_then(|()| writer.flush())
        })
        .await
        .map_err(|err| internal("cannot write to the terminal", &err))?
        .map_err(|err| internal("cannot write to the terminal", &err))
    }

    /// Detaches `outbox` from every terminal, as its connection closed.
    pub(crate) fn disconnect(&self, outbox: &Arc<Outbox>) {
        for term in self.inner.lock().values() {
            lock(&term.output)
                .attached
                .retain(|other| !Arc::ptr_eq(other, outbox));
        }
    }

    /// Hangs up every terminal of `session_id`; each closes once its shell exits.
    pub fn close_session(&self, session_id: &SessionId) {
        for (terminal_id, term) in self.inner.lock().iter() {
            if matches!(&term.purpose, TerminalPurpose::Shell { session_id: id } if id == session_id)
            {
                info!(%terminal_id, %session_id, "closing the terminal of an archived session");
                term.hang_up();
            }
        }
    }

    /// Hangs up every terminal, as the daemon stops.
    pub fn close_all(&self) {
        for term in self.inner.lock().values() {
            term.hang_up();
        }
    }

    /// Waits for the shell to exit, then closes the terminal once its last output is `drained`.
    /// Runs on its own thread: the wait blocks.
    fn wait(
        &self,
        terminal_id: &TerminalId,
        term: &Term,
        mut child: Box<dyn portable_pty::Child + Send + Sync>,
        drained: &mpsc::Receiver<()>,
        hooks: Hooks,
    ) {
        let Hooks { on_exit, .. } = hooks;
        let exit_code = match child.wait() {
            Ok(status) => {
                info!(
                    %terminal_id,
                    purpose = ?term.purpose,
                    exit_code = status.exit_code(),
                    signal = status.signal(),
                    "terminal closed"
                );
                // portable-pty reports a signal death as exit code 1 with the signal's name.
                match status.signal() {
                    Some(_) => None,
                    None => i32::try_from(status.exit_code()).ok(),
                }
            }
            Err(err) => {
                warn!(%terminal_id, "cannot wait for the terminal's shell: {err}");
                None
            }
        };
        *lock(&term.killer) = None;
        // Reading ends with the shell, or goes on for as long as a background job holds the
        // terminal; the shell's own output comes first either way.
        let _ = drained.recv_timeout(DRAIN);
        let last = on_exit.map(|on_exit| on_exit(exit_code));
        term.end(terminal_id, last.unwrap_or_default().as_bytes());
        self.inner.close(terminal_id, exit_code);
    }

    fn get(&self, terminal_id: &TerminalId) -> Result<Arc<Term>, ErrorInfo> {
        self.inner
            .lock()
            .get(terminal_id)
            .cloned()
            .ok_or_else(|| not_found(terminal_id))
    }

    /// The terminal, if `outbox` is attached to it.
    fn attached(
        &self,
        terminal_id: &TerminalId,
        outbox: &Arc<Outbox>,
    ) -> Result<Arc<Term>, ErrorInfo> {
        let term = self.get(terminal_id)?;
        if !lock(&term.output).is_attached(outbox) {
            return Err(ErrorInfo {
                code: ErrorCode::Conflict,
                message: format!("attach to terminal {terminal_id} first"),
            });
        }
        Ok(term)
    }
}

impl Inner {
    /// Forgets a terminal whose shell exited, and announces it with the new list.
    fn close(&self, terminal_id: &TerminalId, exit_code: Option<i32>) {
        let mut open = self.lock();
        if open.remove(terminal_id).is_some() {
            self.fanout
                .terminal_closed(terminal_id, exit_code, &list(&open));
        }
    }

    /// Forgets a terminal and announces the new list.
    fn remove(&self, terminal_id: &TerminalId) -> Option<Arc<Term>> {
        let mut open = self.lock();
        let term = open.remove(terminal_id)?;
        self.fanout.terminals_changed(&list(&open));
        Some(term)
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<TerminalId, Arc<Term>>> {
        lock(&self.open)
    }
}

impl Term {
    /// Adds output to the scrollback and sends it to every attached client, letting go of
    /// clients that fell too far behind.
    fn publish(&self, terminal_id: &TerminalId, data: &[u8]) {
        lock(&self.output).publish(terminal_id, data);
    }

    /// Publishes `last`, the last of the output, and lets go of the clients and the scrollback:
    /// a background job may keep the reader, and with it this terminal, around.
    fn end(&self, terminal_id: &TerminalId, last: &[u8]) {
        let mut output = lock(&self.output);
        if !last.is_empty() {
            output.publish(terminal_id, last);
        }
        *output = Output {
            ended: true,
            ..Output::default()
        };
    }

    fn hang_up(&self) {
        if let Some(killer) = &mut *lock(&self.killer)
            && let Err(err) = killer.kill()
        {
            debug!("cannot hang up a terminal: {err}");
        }
    }
}

impl Output {
    fn publish(&mut self, terminal_id: &TerminalId, data: &[u8]) {
        if self.ended {
            return;
        }
        keep(&mut self.scrollback, data);
        self.attached.retain(|outbox| {
            outbox.terminal_output(ServerMessage::TerminalOutput {
                terminal_id: terminal_id.clone(),
                data: Bytes(data.to_vec()),
            })
        });
    }

    fn is_attached(&self, outbox: &Arc<Outbox>) -> bool {
        self.attached.iter().any(|other| Arc::ptr_eq(other, outbox))
    }
}

/// Publishes what `reader` reads, on a thread of its own: the reads block. Reading goes on for as
/// long as anything holds the terminal, or a background job would block on writing to it. The
/// returned channel disconnects once it ends.
fn read_output(
    terminal_id: &TerminalId,
    term: &Arc<Term>,
    mut reader: Box<dyn Read + Send>,
) -> std::io::Result<mpsc::Receiver<()>> {
    let (reading, drained) = mpsc::channel();
    let terminal_id = terminal_id.clone();
    let term = Arc::clone(term);
    std::thread::Builder::new()
        .name(format!("terminal-output-{terminal_id}"))
        .spawn(move || {
            let _reading: mpsc::Sender<()> = reading;
            let mut buf = vec![0; READ_CHUNK];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => term.publish(&terminal_id, &buf[..n]),
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                    // Linux reports EIO once the last process holding the shell's side exits.
                    Err(err) => {
                        debug!(%terminal_id, "terminal read ended: {err}");
                        break;
                    }
                }
            }
        })?;
    Ok(drained)
}

/// Forwards session events to `next`, closing a session's terminals once it is archived: its
/// worktree is gone.
pub struct KillOnArchive {
    /// Where every event goes on to.
    pub next: Arc<dyn EventSink>,
    /// The terminals to close.
    pub terminals: Terminals,
}

impl EventSink for KillOnArchive {
    fn event(&self, event: &Event) {
        if let EventBody::SessionStatusChanged {
            status: SessionStatus::Archived,
            ..
        } = event.body
        {
            self.terminals.close_session(&event.session_id);
        }
        self.next.event(event);
    }

    fn snapshot(&self, session_id: &SessionId, item: &Item) {
        self.next.snapshot(session_id, item);
    }

    fn delta(&self, session_id: &SessionId, item_id: &ItemId, text: &str) {
        self.next.delta(session_id, item_id, text);
    }

    fn sessions_changed(&self, sessions: &[SessionHead]) {
        self.next.sessions_changed(sessions);
    }

    fn accounts_changed(&self, accounts: &[Account]) {
        self.next.accounts_changed(accounts);
    }
}

/// Appends `data` to a scrollback ring, dropping the oldest bytes past [`SCROLLBACK`].
fn keep(scrollback: &mut VecDeque<u8>, data: &[u8]) {
    scrollback.extend(data);
    if let Some(excess) = scrollback.len().checked_sub(SCROLLBACK) {
        scrollback.drain(..excess);
    }
}

fn list(open: &BTreeMap<TerminalId, Arc<Term>>) -> Vec<Terminal> {
    open.iter()
        .map(|(terminal_id, term)| Terminal {
            terminal_id: terminal_id.clone(),
            purpose: term.purpose.clone(),
        })
        .collect()
}

/// `argv` as a shell would take it, each argument but plain words in single quotes.
fn command_line(argv: &[std::ffi::OsString]) -> String {
    argv.iter()
        .map(|arg| {
            let arg = arg.to_string_lossy();
            let plain = !arg.is_empty()
                && arg
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_./=:@+,".contains(c));
            if plain {
                arg.into_owned()
            } else {
                format!("'{}'", arg.replace('\'', "'\\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn size(cols: u16, rows: u16) -> Result<PtySize, ErrorInfo> {
    if cols == 0 || rows == 0 {
        return Err(ErrorInfo {
            code: ErrorCode::BadRequest,
            message: "a terminal is at least 1 column by 1 row".to_owned(),
        });
    }
    Ok(PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    })
}

fn not_found(terminal_id: &TerminalId) -> ErrorInfo {
    ErrorInfo {
        code: ErrorCode::NotFound,
        message: format!("terminal {terminal_id} does not exist"),
    }
}

fn internal(context: &str, err: &dyn std::fmt::Display) -> ErrorInfo {
    warn!("{context}: {err:#}");
    ErrorInfo {
        code: ErrorCode::Internal,
        message: format!("{context}: {err:#}"),
    }
}

fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Every update is a single insert, remove, retain or write, so a poisoned lock is still
    // consistent.
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
