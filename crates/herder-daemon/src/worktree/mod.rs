//! Session worktrees: every session works in its own `git worktree`, on a branch it owns.
//! A folder that is not a git repository with a commit has nothing to branch from, so its
//! sessions work in the folder itself, without a worktree or branch ([`in_place`]).
//!
//! Everything goes through the `git` CLI, so the user's git config and hooks apply as they do
//! in their own checkouts.
//!
//! # Layout and naming
//!
//! A session's worktree is `<data_dir>/worktrees/<repo-name>-<slug>`, where `<repo-name>` is
//! the name of the repository's top-level directory and `<slug>` is the session's short id
//! (see [`slug`]): the task label and first prompt do not exist yet when a session is created.
//! The branch is the one the `create_session` command names, or `herder/<slug>` when it names
//! none.
//!
//! # Base
//!
//! The branch starts at the repository's default branch: the local branch `origin/HEAD` names
//! when it exists, else `origin/HEAD` itself, else the repository's `HEAD` when it has no
//! `origin/HEAD`. Nothing is fetched. The branch never tracks the base, so a plain `git push`
//! cannot land on the default branch.
//!
//! # Branches checked out
//!
//! [`branches`] lists every branch the worktree has had checked out, read from the worktree's
//! own `HEAD` reflog, which git writes on every checkout, switch and rename, whoever ran it
//! and whenever. It lives in the worktree's admin dir, so it survives daemon restarts and goes
//! away with the worktree; the session manager journals each new branch as `branch_checked_out`
//! at turn end and before removal, so the session keeps it.
//!
//! # Removal
//!
//! [`Worktrees::remove`] removes the worktree, whatever it holds, and keeps its branches. A
//! worktree git no longer knows, such as one whose `.git` link is gone, is deleted as a folder.
//! Files the daemon may not delete, such as ones a container wrote as root, stay; the rest goes.
//! Archive does not remove it: the session manager does, days later ([`crate::session`]), and
//! only once [`unsaved`] finds nothing in it to lose.

pub mod checkpoint;

use std::collections::HashSet;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use herder_protocol::SessionId;
use nix::dir::{Dir, Type};
use nix::fcntl::OFlag;
use nix::sys::stat::Mode;
use nix::unistd::{UnlinkatFlags, unlinkat};
use tokio::process::Command;

/// Why a worktree operation failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The request cannot work on this repository as given.
    #[error("{0}")]
    BadRequest(String),
    /// The repository's state is in the way.
    #[error("{0}")]
    Conflict(String),
    /// git failed, or could not be run.
    #[error("{0}")]
    Git(String),
}

/// Where a session works.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worktree {
    /// Absolute path of the worktree, or of the folder itself for a session without a branch.
    pub path: PathBuf,
    /// Branch created for the session and checked out in the worktree; `None` when the
    /// session works in the folder itself.
    pub branch: Option<String>,
}

/// The session worktrees under one directory, `<data_dir>/worktrees`.
#[derive(Clone, Debug)]
pub struct Worktrees {
    root: PathBuf,
}

/// The short form of a session id used in worktree and branch names: the last 8 characters of
/// its ULID, lowercased. They are random, where the leading ones are a timestamp that sessions
/// created close together share.
pub fn slug(session_id: &SessionId) -> String {
    let id = session_id.as_str();
    let start = id.char_indices().rev().nth(7).map_or(0, |(at, _)| at);
    id[start..].to_lowercase()
}

impl Worktrees {
    /// Worktrees under `root`, created when the first one is.
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// The folder the worktrees go under; it may not exist yet.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Adds a worktree of `repo` for the session `slug`, on a new branch: `branch`, or
    /// `herder/<slug>` when absent. A `repo` [`in_place`] is the session's folder itself, and
    /// refuses a `branch`.
    pub async fn create(
        &self,
        repo: &Path,
        slug: &str,
        branch: Option<String>,
    ) -> Result<Worktree, Error> {
        self.add(repo, slug, branch, None).await
    }

    /// Adds a worktree of `repo` for the session `slug`, forked from another session, on a new
    /// branch `herder/<slug>`: at the parent of the commit `checkpoint` (see [`checkpoint`]),
    /// with the checkpoint's files on disk as uncommitted changes, so the worktree is as the
    /// other session left it. Without a checkpoint it is as [`Self::create`] makes it.
    pub async fn restore(
        &self,
        repo: &Path,
        slug: &str,
        checkpoint: Option<&str>,
    ) -> Result<Worktree, Error> {
        let Some(checkpoint) = checkpoint else {
            return self.add(repo, slug, None, None).await;
        };
        let parent = format!("{checkpoint}^");
        let base = git(repo, ["rev-parse", "--verify", "--quiet", &parent])
            .await
            .ok();
        let worktree = self.add(repo, slug, None, base).await?;
        // No-overlay: files the checkpoint does not have are removed too.
        git(
            &worktree.path,
            [
                "restore",
                "--no-overlay",
                &format!("--source={checkpoint}"),
                "--worktree",
                "--",
                ".",
            ],
        )
        .await?;
        Ok(worktree)
    }

    /// Adds the worktree on a new branch starting at `base`, or the default base; or, for a
    /// `repo` [`in_place`], answers the folder itself.
    async fn add(
        &self,
        repo: &Path,
        slug: &str,
        branch: Option<String>,
        base: Option<String>,
    ) -> Result<Worktree, Error> {
        if !repo.is_absolute() || !repo.is_dir() {
            return Err(Error::BadRequest(format!(
                "{} is not an absolute path to a directory",
                repo.display()
            )));
        }
        if in_place(repo).await {
            if let Some(branch) = branch {
                return Err(Error::BadRequest(format!(
                    "{} is not a git repository with a commit, so it cannot have branch {branch}",
                    repo.display()
                )));
            }
            return Ok(Worktree {
                path: repo.to_path_buf(),
                branch: None,
            });
        }
        let toplevel = git(repo, ["rev-parse", "--show-toplevel"]).await?;
        let name = Path::new(&toplevel)
            .file_name()
            .and_then(OsStr::to_str)
            .unwrap_or("repo");
        let branch = branch.unwrap_or_else(|| format!("herder/{slug}"));
        if git(repo, ["check-ref-format", "--branch", &branch])
            .await
            .is_err()
        {
            return Err(Error::BadRequest(format!(
                "{branch} is not a valid branch name"
            )));
        }
        if is_branch(repo, &branch).await? {
            return Err(Error::Conflict(format!("branch {branch} already exists")));
        }
        let base = match base {
            Some(base) => base,
            None => default_base(repo).await?,
        };
        // One mkdir; not worth a blocking-pool hop.
        std::fs::create_dir_all(&self.root)
            .map_err(|err| Error::Git(format!("creating {}: {err}", self.root.display())))?;
        let path = self.root.join(format!("{name}-{slug}"));
        if path.exists() {
            return Err(Error::Conflict(format!(
                "{} already exists",
                path.display()
            )));
        }
        git(
            repo,
            [
                OsStr::new("worktree"),
                OsStr::new("add"),
                OsStr::new("--no-track"),
                OsStr::new("-b"),
                OsStr::new(&branch),
                path.as_os_str(),
                OsStr::new(&base),
            ],
        )
        .await?;
        Ok(Worktree {
            path,
            branch: Some(branch),
        })
    }

    /// Makes `path` a worktree of `repo` again: left as it is while it still is one, else
    /// added back on the existing branch `branch`, where [`Self::remove`] removed it. What is
    /// left at a path in this directory that is no worktree is deleted first. Refuses when the
    /// branch is gone or a path outside this directory is taken.
    pub async fn reopen(&self, repo: &Path, path: &Path, branch: &str) -> Result<(), Error> {
        if is_worktree(path).await {
            return Ok(());
        }
        if !is_branch(repo, branch).await? {
            return Err(Error::Conflict(format!(
                "branch {branch} no longer exists in {}",
                repo.display()
            )));
        }
        if path.exists() {
            if !self.holds(path) {
                return Err(Error::Conflict(format!(
                    "{} already exists",
                    path.display()
                )));
            }
            delete(path).await?;
        }
        if let Some(parent) = path.parent() {
            // One mkdir; not worth a blocking-pool hop.
            std::fs::create_dir_all(parent)
                .map_err(|err| Error::Git(format!("creating {}: {err}", parent.display())))?;
        }
        // Forgets the removed worktree, should git still list it.
        git(repo, ["worktree", "prune"]).await?;
        git(
            repo,
            [
                OsStr::new("worktree"),
                OsStr::new("add"),
                path.as_os_str(),
                OsStr::new(branch),
            ],
        )
        .await?;
        Ok(())
    }

    /// Removes the worktree at `path` of `repo` with whatever it holds, keeping every branch.
    /// When git cannot, as for a worktree whose `.git` link is gone, the folder is deleted and
    /// git forgets it. A path outside this directory, such as the repository itself, is left
    /// alone.
    pub async fn remove(&self, repo: &Path, path: &Path) -> Result<(), Error> {
        if !self.holds(path) {
            return Ok(());
        }
        if path.exists() {
            // `--force`: uncommitted, untracked and ignored files go too.
            let removed = git(
                repo,
                [
                    OsStr::new("worktree"),
                    OsStr::new("remove"),
                    OsStr::new("--force"),
                    path.as_os_str(),
                ],
            )
            .await;
            if removed.is_err() {
                delete(path).await?;
            }
        }
        // The repository may be gone too; then there is nothing to forget.
        let _ = git(repo, ["worktree", "prune"]).await;
        Ok(())
    }

    /// Whether `path` is in this directory, where only worktrees live.
    fn holds(&self, path: &Path) -> bool {
        path != self.root && path.starts_with(&self.root)
    }
}

/// Whether `path` is the top of a git worktree.
async fn is_worktree(path: &Path) -> bool {
    if !path.is_dir() {
        return false;
    }
    let Ok(toplevel) = git(path, ["rev-parse", "--show-toplevel"]).await else {
        return false;
    };
    // A folder git cannot read finds an enclosing repository's top instead.
    match (Path::new(&toplevel).canonicalize(), path.canonicalize()) {
        (Ok(toplevel), Ok(path)) => toplevel == path,
        _ => false,
    }
}

/// Deletes the folder at `path` and everything in it that can be deleted; the error names the
/// first that cannot, such as a file a container wrote as root.
async fn delete(path: &Path) -> Result<(), Error> {
    let dir = path.to_owned();
    let deleted = tokio::task::spawn_blocking(move || delete_all(&dir)).await;
    match deleted {
        Ok(Ok(())) => Ok(()),
        Ok(Err((at, err))) => Err(Error::Git(format!("deleting {}: {err}", at.display()))),
        Err(err) => Err(Error::Git(format!("deleting {}: {err}", path.display()))),
    }
}

/// Deletes the folder `dir`, going on past what cannot be deleted; the first of that and why.
fn delete_all(dir: &Path) -> Result<(), (PathBuf, std::io::Error)> {
    // It stops at the first entry it cannot delete.
    if std::fs::remove_dir_all(dir).is_ok() {
        return Ok(());
    }
    let mut left = None;
    match Dir::open(dir, FOLDER, Mode::empty()) {
        Ok(open) => delete_in(open, dir, &mut left),
        Err(err) => return Err((dir.to_owned(), err.into())),
    }
    match left {
        Some(left) => Err(left),
        None => std::fs::remove_dir(dir).map_err(|err| (dir.to_owned(), err)),
    }
}

/// How [`delete_in`] opens a folder: never through a link.
const FOLDER: OFlag = OFlag::O_DIRECTORY
    .union(OFlag::O_NOFOLLOW)
    .union(OFlag::O_CLOEXEC);

/// Deletes what it can in `dir`, the open folder at `path`, and puts the first entry it cannot
/// in `left`. Each entry is reached from the open folder it is in, so a folder that something
/// swaps for a link meanwhile leads nowhere else.
fn delete_in(mut dir: Dir, path: &Path, left: &mut Option<(PathBuf, std::io::Error)>) {
    // Up to an error, which would come again and again; what is left keeps the folder.
    let entries: Vec<_> = dir.iter().map_while(Result::ok).collect();
    for entry in entries {
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        let at = path.join(OsStr::from_bytes(name.to_bytes()));
        // Fails for anything but a folder, links to one among them.
        let deleted = if let Ok(folder) = Dir::openat(&dir, name, FOLDER, Mode::empty()) {
            delete_in(folder, &at, left);
            unlinkat(&dir, name, UnlinkatFlags::RemoveDir)
        } else if entry.file_type() == Some(Type::Directory) {
            // One it may not read may still be empty.
            unlinkat(&dir, name, UnlinkatFlags::RemoveDir)
        } else {
            unlinkat(&dir, name, UnlinkatFlags::NoRemoveDir)
        };
        if let Err(err) = deleted {
            left.get_or_insert((at, err.into()));
        }
    }
}

/// Puts the fresh worktree at `path` where the commit `checkpoint` (see [`checkpoint`]) left
/// another session: its branch at the checkpoint's parent, and the checkpoint's files on disk
/// as uncommitted changes, as [`Worktrees::restore`] makes a fork's.
pub async fn resume(path: &Path, checkpoint: &str) -> Result<(), Error> {
    let parent = format!("{checkpoint}^");
    if let Ok(base) = git(path, ["rev-parse", "--verify", "--quiet", &parent]).await {
        git(path, ["reset", "--hard", "--quiet", &base]).await?;
    }
    // No-overlay: files the checkpoint does not have are removed too.
    git(
        path,
        [
            "restore",
            "--no-overlay",
            &format!("--source={checkpoint}"),
            "--worktree",
            "--",
            ".",
        ],
    )
    .await?;
    Ok(())
}

/// Whether sessions of the folder `repo` work in it directly: it is not in a git repository,
/// the repository has no commit yet, or git cannot be run.
pub async fn in_place(repo: &Path) -> bool {
    git(repo, ["rev-parse", "--verify", "--quiet", "HEAD^{commit}"])
        .await
        .is_err()
}

/// Work in a worktree that removing it would lose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsaved {
    /// Changes to tracked files, staged or not.
    Uncommitted,
    /// Files git does not track and does not ignore.
    Untracked,
    /// Commits on `HEAD` that no remote-tracking branch, no other local branch and no pull
    /// request head holds.
    Unpushed,
}

impl std::fmt::Display for Unsaved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Uncommitted => "it has uncommitted changes",
            Self::Untracked => "it has untracked files",
            Self::Unpushed => "it has commits not pushed anywhere",
        })
    }
}

/// What the worktree at `path` holds that removing it would lose, if anything; see
/// [`Unsaved`]. `pushed` are commits known to be pushed elsewhere, such as the head commits of
/// the session's pull requests: a squash-merged branch is on no remote-tracking branch any
/// more. Ignored files, such as build output, are not work. One that is gone, or is no longer
/// a checkout of its own, holds nothing: asking git there would fail, or ask about whatever
/// repository encloses it.
pub async fn unsaved(path: &Path, pushed: &[String]) -> Result<Option<Unsaved>, Error> {
    if !is_checkout(path) {
        return Ok(None);
    }
    // Explicit, so a user's `status.showUntrackedFiles` or submodule `ignore` cannot hide work.
    let status = git(
        path,
        [
            "status",
            "--porcelain",
            "--untracked-files=normal",
            "--ignore-submodules=none",
        ],
    )
    .await?;
    if status.lines().any(|line| !line.starts_with("??")) {
        return Ok(Some(Unsaved::Uncommitted));
    }
    if !status.is_empty() {
        return Ok(Some(Unsaved::Untracked));
    }
    let Ok(head) = git(path, ["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]).await else {
        return Ok(None);
    };
    if pushed.contains(&head) {
        return Ok(None);
    }
    // Every other local branch counts, so a repository without a remote does not keep every
    // worktree: the commits of those branches are not lost with this worktree either.
    let mut args = vec![
        "rev-list".to_owned(),
        "-1".into(),
        "HEAD".into(),
        "--not".into(),
    ];
    let current = git(path, ["branch", "--show-current"]).await?;
    if !current.is_empty() {
        args.push(format!("--exclude={current}"));
    }
    args.extend(["--branches".into(), "--remotes".into()]);
    if !git(path, &args).await?.is_empty() {
        return Ok(Some(Unsaved::Unpushed));
    }
    Ok(None)
}

/// Whether `path` is the top of a checkout: a worktree has a `.git` file there, a repository a
/// `.git` dir.
pub(crate) fn is_checkout(path: &Path) -> bool {
    path.join(".git").exists()
}

/// Every branch the worktree at `path` has had checked out, in the order first checked out,
/// starting with `own`, the branch it was created on. Detached checkouts (of a commit, tag or
/// remote-tracking branch) are not branches and are left out; branches deleted since are kept.
/// Only `own` once the worktree is gone, and none for a session without a branch (`own` is
/// `None`): it works in a folder it does not own.
pub async fn branches(path: &Path, own: Option<&str>) -> Result<Vec<String>, Error> {
    let Some(own) = own else {
        return Ok(Vec::new());
    };
    let mut seen = vec![own.to_owned()];
    if !path.exists() {
        return Ok(seen);
    }
    // Newest first; `%gs` is the reflog subject.
    let reflog = git(path, ["reflog", "show", "--format=%gs", "HEAD"]).await?;
    let mut targets: Vec<&str> = reflog.lines().rev().filter_map(checked_out).collect();
    let current = git(path, ["branch", "--show-current"]).await?;
    targets.push(&current);
    let local = git(
        path,
        ["for-each-ref", "--format=%(refname:short)", "refs/heads/"],
    )
    .await?;
    let local: HashSet<&str> = local.lines().collect();
    for target in targets {
        if target.is_empty() || seen.iter().any(|branch| branch == target) {
            continue;
        }
        // Not a branch now: a deleted branch, unless it names a commit (a detached checkout).
        let is_branch = local.contains(target)
            || git(
                path,
                [
                    "rev-parse",
                    "--verify",
                    "--quiet",
                    "--end-of-options",
                    &format!("{target}^{{commit}}"),
                ],
            )
            .await
            .is_err();
        if is_branch {
            seen.push(target.to_owned());
        }
    }
    Ok(seen)
}

/// The name a reflog subject checked out, if it records a checkout or a rename of `HEAD`'s
/// branch.
fn checked_out(subject: &str) -> Option<&str> {
    if let Some(moved) = subject.strip_prefix("checkout: moving from ") {
        // Ref names cannot hold spaces, so the last " to " separates the two.
        return moved.rsplit_once(" to ").map(|(_, to)| to);
    }
    let renamed = subject.strip_prefix("Branch: renamed ")?;
    renamed.rsplit_once(" to ")?.1.strip_prefix("refs/heads/")
}

/// The commit-ish a session branch starts at; see the module docs.
async fn default_base(repo: &Path) -> Result<String, Error> {
    let Ok(remote) = git(
        repo,
        [
            "symbolic-ref",
            "--quiet",
            "--short",
            "refs/remotes/origin/HEAD",
        ],
    )
    .await
    else {
        return Ok("HEAD".to_owned());
    };
    if let Some(local) = remote.strip_prefix("origin/")
        && is_branch(repo, local).await?
    {
        return Ok(local.to_owned());
    }
    Ok(remote)
}

async fn is_branch(repo: &Path, name: &str) -> Result<bool, Error> {
    let status = command(
        repo,
        [
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{name}"),
        ],
    )
    .status()
    .await
    .map_err(|err| Error::Git(format!("running git: {err}")))?;
    Ok(status.success())
}

/// Runs git in `dir`, returning its trimmed stdout, or its stderr as the error.
pub(crate) async fn git<I, S>(dir: &Path, args: I) -> Result<String, Error>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let output = command(dir, args)
        .output()
        .await
        .map_err(|err| Error::Git(format!("running git: {err}")))?;
    if !output.status.success() {
        return Err(Error::Git(format!(
            "git failed in {}: {}",
            dir.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

pub(crate) fn command<I, S>(dir: &Path, args: I) -> Command
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    // Set when the daemon itself runs under a git hook; they would point git at that repo.
    for var in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
    ] {
        command.env_remove(var);
    }
    command
}
