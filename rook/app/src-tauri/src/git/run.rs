//! The one place that starts `git`. The rules it keeps are in docs/rook-git.md.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs::File;
use std::io::{ErrorKind, Read, Seek, Write as _};
use std::os::fd::FromRawFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::hosts::Urls;
use super::repos::{common_dir, git_dir};
use super::rule::{No, Rule, Side, Write};
use crate::confirm::{Action, Confirmations, Refused, State};
use crate::group_signal::{exited, signal, still_runs};
use crate::random::random_hex;

/// Before 2.36, `core.fsmonitor=false` names a program called `false` instead
/// of switching the watcher off.
pub const MINIMUM: Version = Version(2, 36, 0);

/// The first Git with `--attr-source` and `GIT_ATTR_SOURCE`.
pub(super) const KNOWS_ATTR_SOURCE: Version = Version(2, 41, 0);

/// From here on an empty `pushurl` drops the ones before it, which `only_to`
/// needs. An older Git would push to all of them and to the empty one.
const PUSH_MINIMUM: Version = Version(2, 46, 0);

/// The first Git that takes a hook from a setting, which `MovesOnly` needs. An
/// older one runs only hook files, and says nothing about the setting.
pub(super) const KNOWS_CONFIG_HOOKS: Version = Version(2, 54, 0);

/// The hooks that Git can run for a change on this PC, for `in_a_jobs_copy`.
const CHANGE_HOOKS: [&str; 11] = [
    "applypatch-msg",
    "commit-msg",
    "post-checkout",
    "post-commit",
    "post-index-change",
    "post-merge",
    "post-rewrite",
    "pre-commit",
    "pre-merge-commit",
    "prepare-commit-msg",
    "reference-transaction",
];

/// What the hook of `MovesOnly` says when it refuses.
pub(super) const GUARD_REFUSES: &str = "Rook's guard refused this move of a branch";

/// A `reference-transaction` hook for `MovesOnly`. Git asks it with the refs
/// locked and gives up on a no, so this compares and swaps.
/// It holds only the Git that Rook started, which it knows by that Git's parent
/// (`$PPID` is the Git). Any other Git passes: a hook's, or one that a hook
/// left running. A parent that can't be read is a no, and so is a remote branch
/// that has the commit by now, or a failing check for one.
/// No value is part of the text: each comes from the environment. Git adds
/// `"$@"` to a hook command, so the text ends in the function that takes them.
/// `unpushed` asks what `held_by_server` in `commit/last.rs` asks first.
const MOVES_ONLY: &str = r#"unpushed() { holder=$(git for-each-ref --count=1 --format=held --contains="$ROOK_FROM" refs/remotes) && test -z "$holder"; }
allows() { test "$1" = prepared || return 0
parent=
while read -r key value; do
case $key in PPid:) parent=$value ;; esac
done < "/proc/$PPID/status"
test -n "$parent" || return 1
test "$parent" = "$ROOK_PID" || return 0
while read -r old _ name; do
case $name in
"$ROOK_REF") test "$old" = "$ROOK_FROM" && unpushed || return 1 ;;
refs/heads/*) return 1 ;;
esac
done
}
rook() { allows "$@" && return 0; echo "$ROOK_SAYS" >&2; return 1; }; rook"#;

/// How long a call may take unless the caller says otherwise.
pub const DEFAULT_TIME_LIMIT: Duration = Duration::from_secs(120);

/// The limit for Rook's own short lookups: the version, and the config check
/// before a read.
const LOOKUP_LIMIT: Duration = Duration::from_secs(10);

/// Options every call gets, before the subcommand. `core.fsmonitor` names a
/// program Git runs, and a repository's own config could set it.
const ALWAYS: [&str; 18] = [
    "--no-pager",
    "--literal-pathspecs",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "credential.interactive=never",
    "-c",
    "safe.bareRepository=explicit",
    "-c",
    "protocol.ext.allow=never",
    "-c",
    "protocol.fd.allow=never",
    // A backstop: `--ignore-submodules` below already keeps reads out.
    "-c",
    "submodule.recurse=false",
    // A repository's `diff.submodule = diff` makes `log -p` run `git diff`
    // inside the submodule, with the submodule's own config.
    "-c",
    "diff.submodule=short",
    "-c",
    "status.submoduleSummary=false",
];

/// Reads that can look into submodules, whose own config Rook does not check.
/// They get `--ignore-submodules=dirty` straight after the subcommand: unlike
/// `diff.ignoreSubmodules`, the command-line option beats a `.gitmodules`
/// that says `ignore = none`. `dirty` still shows a new commit in a
/// submodule, which needs only its HEAD, but never looks at its files.
const DIFFING_READS: &[&str] = &[
    "diff",
    "diff-files",
    "diff-index",
    "diff-tree",
    "log",
    "show",
    "status",
];

/// Options a read may not pass, because they would look into the working tree
/// of submodules (`describe --dirty` and `--broken` do, and take no
/// `--ignore-submodules`). They are matched by prefix; Git also accepts
/// abbreviations such as `--recurse-sub`, so Rook's code must always write
/// options in full.
const SUBMODULE_OPTIONS: &[&str] = &[
    "--submodule",
    "--ignore-submodules",
    "--recurse-submodules",
    "--dirty",
    "--broken",
];

/// Git's SSH command on every call. `GIT_SSH_COMMAND` beats `core.sshCommand`,
/// so a repository's own SSH command never runs; the owner's SSH setup lives
/// in `~/.ssh/config`, which still applies. On ssh's command line the first
/// value of an option wins over the config file. `ControlPath=none`: a shared
/// connection someone opened earlier could lead to another server than the one
/// `ssh -G` names, which is what the push rule goes by.
const SSH_COMMAND: &str = "ssh -o BatchMode=yes -o StrictHostKeyChecking=yes -o ControlPath=none";

/// Inherited variables that programs Rook starts don't get: with them, a
/// credential helper could open a terminal prompt or a window.
const ASKING_VARIABLES: [&str; 4] = ["SSH_ASKPASS", "GPG_TTY", "DISPLAY", "WAYLAND_DISPLAY"];

/// Those of them that a commit does get: `gpg` may ask for a passphrase in its
/// own window, as it does for a commit in a terminal.
const WINDOW_VARIABLES: [&str; 2] = ["DISPLAY", "WAYLAND_DISPLAY"];

/// The helpers that hold a sign-in to a host. `ssh` isn't one: `ssh -G` must
/// get the environment of the `ssh` that Git starts, to give the same answer.
const HOST_HELPERS: [&str; 2] = ["forgejo-api", "gh"];

/// For `gh`: no question, no request of its own (updates, usage data), and no
/// log of its requests in the error text.
const HOST_HELPER_SETTINGS: [(&str, &str); 4] = [
    ("GH_DEBUG", "0"),
    ("GH_NO_UPDATE_NOTIFIER", "1"),
    ("GH_PROMPT_DISABLED", "1"),
    ("GH_TELEMETRY", "false"),
];

/// `SHELLOPTS=xtrace`, or a file in `BASH_ENV` that sets it, makes
/// `forgejo-api`, a Bash script, write its token to the error text. The others
/// make `gh` colour its answer or open a pager.
const NOT_FOR_HOST_HELPERS: [&str; 4] = ["BASH_ENV", "CLICOLOR_FORCE", "GH_FORCE_TTY", "SHELLOPTS"];

/// How much of what hooks write is kept. Past this, the middle is left out.
const HOOK_OUTPUT: usize = 1024 * 1024;

/// The subcommands a read may use. Anything else is a change and takes the
/// repository's lock.
const READS: &[&str] = &[
    "blame",
    "cat-file",
    "check-attr",
    "check-ignore",
    "check-ref-format",
    "describe",
    "diff",
    "diff-files",
    "diff-index",
    "diff-tree",
    "for-each-ref",
    "log",
    "ls-files",
    "ls-remote",
    "ls-tree",
    "merge-base",
    "name-rev",
    "rev-list",
    "rev-parse",
    "show",
    "show-ref",
    "status",
];

/// Subcommands that are reads only in one form: the word straight after the
/// subcommand must be one of these. Their other forms change things
/// (`remote add`, `config --unset`), and Git refuses a second action word.
/// `hash-object` would take a `-w`, which stores the file: `is_read` refuses it.
const READ_FORMS: &[(&str, &str)] = &[
    ("config", "--get-regexp"),
    ("hash-object", "--no-filters"),
    ("remote", "get-url"),
    ("var", "GIT_AUTHOR_IDENT"),
    ("var", "GIT_COMMITTER_IDENT"),
];

/// Subcommands that can send commits or files to a server. None of them runs
/// but `push`, and that only from `Args::push_to`, after the push rule.
const SENDS: &[&str] = &[
    "cvsexportcommit",
    "http-push",
    "imap-send",
    "lfs",
    "p4",
    "push",
    "send-email",
    "send-pack",
    "subtree",
    "svn",
];

/// Subcommands that run the owner's hooks, which would inherit
/// `--literal-pathspecs`. A check such as `git diff --cached -- '*.py'` would
/// then find no file and pass.
const RUN_HOOKS: [&str; 4] = ["commit", "merge", "push", "switch"];

/// The only options a push may have, besides the one `Args::lease` adds.
const PUSH_OPTIONS: [&str; 4] = [
    "--no-follow-tags",
    "--progress",
    "--recurse-submodules=no",
    "--set-upstream",
];

const LEASE: &str = "--force-with-lease=refs/heads/";

/// Settings that name a program Git runs during a read. A read is refused
/// when the repository's own config (or a file it includes) sets one. The
/// owner's global config is theirs and is not checked. Settings that Rook
/// overrides on every call (`core.fsmonitor`, `core.sshCommand`,
/// `core.askPass`, `core.editor`, `core.pager`) are not listed.
const PROGRAM_SETTINGS: &str = concat!(
    r"^(diff\.external|diff\..+\.(command|textconv)",
    r"|filter\..+\.(clean|smudge|process)|merge\..+\.driver",
    r"|credential\.helper|credential\..+\.helper",
    r"|core\.gitproxy|core\.alternaterefscommand",
    r"|gpg\.program|gpg\..+\.(program|defaultkeycommand)",
    r"|remote\..+\.(uploadpack|receivepack|vcs)|uploadpack\.packobjectshook)$",
);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32, pub u32);

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

impl Version {
    /// Reads `git version 2.56.1` and variants such as `2.56.1.rc0`.
    fn parse(text: &str) -> Option<Version> {
        let rest = text.trim().strip_prefix("git version ")?;
        let mut parts = rest
            .split(|c: char| !c.is_ascii_digit())
            .map(|p| p.parse::<u32>());
        let major = parts.next()?.ok()?;
        let minor = parts.next()?.ok()?;
        let patch = parts.next().and_then(Result::ok).unwrap_or(0);
        Some(Version(major, minor, patch))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitError {
    Missing,
    TooOld(Version),
    /// Good enough for all but a push.
    TooOldToPush(Version),
    /// A name that would read as an option, a refspec or a transport, or that
    /// Git cannot take. Already redacted.
    BadName(String),
    /// A repository path Rook cannot fence in.
    BadPath(String),
    /// `read` was asked to run a subcommand that is not a read.
    NotARead(String),
    /// The repository's own config names a program Git would run on a read.
    RepositoryRunsPrograms(String),
    /// Another changing operation on this repository is still running.
    Busy,
    TimedOut,
    Cancelled,
    /// Git had to be killed and left its index lock behind.
    LeftLock(PathBuf),
    /// `TimedOut` or `Cancelled`, for a call that runs hooks: with everything
    /// they wrote until then.
    Stopped {
        why: Box<GitError>,
        output: String,
    },
    /// Another Git holds this index lock, or left it behind.
    IndexLocked(PathBuf),
    /// A dangerous action without a valid confirmation.
    Refused(Refused),
    /// The push rule said no.
    PushRefused(No),
    /// Git wanted a user name or password.
    SignInNeeded,
    /// SSH does not know the server's key yet.
    UnknownHostKey,
    /// The server has another key than the one SSH remembers.
    HostKeyChanged,
    /// The server refused the SSH key.
    KeyRefused,
    /// Git ran and failed. The text has any address with a token removed.
    Failed {
        code: Option<i32>,
        message: String,
    },
    /// The program never started.
    Start(String),
    /// It started, and how it ended is not known.
    Unfinished(String),
}

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GitError::Missing => write!(
                f,
                "Rook needs Git, which is not installed: install it with `sudo pacman -S git`."
            ),
            GitError::TooOldToPush(v) => write!(
                f,
                "Rook needs Git {PUSH_MINIMUM} or newer to push, and this PC has {v}: update Git."
            ),
            GitError::TooOld(v) => write!(
                f,
                "Rook needs Git {MINIMUM} or newer and found {v}: update it with `sudo pacman -Syu git`."
            ),
            GitError::BadName(name) => write!(
                f,
                "Rook refused the name {name:?}, because Git would read it as an option, a refspec or a transport, or reject it."
            ),
            GitError::BadPath(path) => write!(
                f,
                "Rook cannot work in {path:?}, because a `:` in the path above it stops Git's search from being fenced in."
            ),
            GitError::NotARead(sub) => write!(f, "`git {sub}` is not a read."),
            GitError::RepositoryRunsPrograms(key) => write!(
                f,
                "This repository's own config names a program Git would run ({key:?}), so Rook will not read it: check it with `git config --show-origin --get-regexp` in a terminal."
            ),
            GitError::Busy => write!(
                f,
                "Another change to this repository is still running; try again when it ends."
            ),
            GitError::TimedOut => write!(f, "Git took too long and was stopped."),
            GitError::Cancelled => write!(f, "Stopped."),
            GitError::LeftLock(lock) => write!(
                f,
                "Git had to be stopped hard and left {lock:?} behind: if no other Git is running in this repository, remove that file in a terminal."
            ),
            GitError::Stopped { why, output } => write!(f, "{why}\n{output}"),
            GitError::IndexLocked(lock) => write!(
                f,
                "Another Git is changing this repository, because {lock:?} exists: try again when that ends. If no other Git is running here, remove that file in a terminal."
            ),
            GitError::Refused(why) => write!(f, "{why}"),
            GitError::PushRefused(why) => write!(f, "{why}"),
            GitError::SignInNeeded => write!(
                f,
                "This remote wants a sign-in, which Rook never asks for: run `git fetch` once in a terminal in this repository, then try again."
            ),
            GitError::UnknownHostKey => write!(
                f,
                "SSH does not know this server yet, and Rook never accepts a new key: connect once with `ssh` in a terminal and check its fingerprint."
            ),
            GitError::HostKeyChanged => write!(
                f,
                "The server's key is not the one SSH remembers, so Rook did not connect: another machine may be answering in its place. Find out why it changed before you remove the old key from `~/.ssh/known_hosts`."
            ),
            GitError::KeyRefused => write!(
                f,
                "The server refused your SSH key: check `ssh-add -l` and the key on the server, in a terminal."
            ),
            GitError::Failed { message, .. } => {
                let line = message.lines().find(|l| !l.trim().is_empty());
                write!(f, "Git failed: {}", line.unwrap_or("no message").trim())
            }
            GitError::Start(why) => write!(f, "Rook could not start Git: {why}."),
            GitError::Unfinished(why) => {
                write!(f, "Git ran, and Rook did not learn how it ended: {why}.")
            }
        }
    }
}

impl std::error::Error for GitError {}

/// The arguments of one call. Options are fixed text in Rook's code; names
/// from outside (files, branches, remotes, addresses) are added so that none
/// can act as an option, a refspec or a transport.
#[derive(Clone, Debug)]
pub struct Args {
    /// Before the subcommand, after `ALWAYS`: only for a change.
    settings: Vec<OsString>,
    words: Vec<OsString>,
    paths: Vec<OsString>,
    bad: Option<String>,
    /// The remote a push goes to. Only `push_to` sets it.
    push_remote: Option<String>,
    /// It can remove commits from the server. Only `lease` sets it, and it
    /// runs only through `change_confirmed`.
    forces: bool,
}

impl Args {
    pub fn new(subcommand: &'static str) -> Args {
        Args {
            settings: Vec::new(),
            words: vec![subcommand.into()],
            paths: Vec::new(),
            bad: None,
            push_remote: None,
            forces: false,
        }
    }

    /// A setting for this call, as `-c <key>=<value>`.
    fn setting(mut self, setting: impl Into<OsString>) -> Args {
        self.settings.extend(["-c".into(), setting.into()]);
        self
    }

    /// A push to a configured remote: the only way to push. It takes no tags
    /// or submodules along. Add `same_branch` or `lease` after it, and pass
    /// `Options::push_rule`.
    pub fn push_to(remote: &str) -> Args {
        let mut args = Args::new("push")
            // An empty one drops the others. A server acts on them: Forgejo
            // makes a repository public on `repo.private=false`.
            .setting("push.pushOption=")
            // By default Git follows a redirect on its first request and then
            // pushes to wherever that led.
            .setting("http.followRedirects=false")
            // `sync.rs` reads what Git says about a refused branch.
            .setting("color.push=false")
            .setting("color.transport=false")
            .opt("--no-follow-tags")
            .opt("--recurse-submodules=no")
            .opt("--progress")
            .name(remote);
        args.push_remote = Some(remote.into());
        args
    }

    /// The refspec of a push: this local branch, to the branch of the same
    /// name on the server. Whole names, so no tag can be meant.
    pub(super) fn same_branch(mut self, branch: impl AsRef<OsStr>) -> Args {
        let branch = self.plain_branch(branch.as_ref());
        let mut word = OsString::from("refs/heads/");
        word.push(&branch);
        word.push(":refs/heads/");
        word.push(&branch);
        self.words.push(word);
        self
    }

    /// Replaces the server's branch with the commit `new`, but only while it is
    /// at `old`. Never `--force-with-lease` without a commit: that goes by the
    /// remote branch as last fetched, which any fetch moves along unseen. And
    /// never the branch here, which can move after the owner confirmed.
    pub(super) fn lease(mut self, branch: impl AsRef<OsStr>, old: &str, new: &str) -> Args {
        let branch = self.plain_branch(branch.as_ref());
        // An empty `old` would mean "there is no such branch", and an empty
        // `new` would delete it.
        for commit in [old, new] {
            if !is_commit(commit.as_bytes()) {
                self.refuse(OsStr::new(commit));
            }
        }
        let mut word = OsString::from(LEASE);
        word.push(&branch);
        word.push(":");
        word.push(old);
        self.words.push(word);
        let mut word = OsString::from(new);
        word.push(":refs/heads/");
        word.push(&branch);
        self.words.push(word);
        self.forces = true;
        self
    }

    /// For a change in a copy of a job: it runs no hook, neither a file nor one
    /// that the config holds, and the copy is whole where the owner's checkout is
    /// sparse.
    pub(super) fn in_a_jobs_copy(self) -> Args {
        let args = self
            .setting("core.hooksPath=/dev/null")
            .setting("core.sparseCheckout=false");
        let off = |args: Args, hook| args.setting(format!("hook.{hook}.enabled=false"));
        CHANGE_HOOKS.iter().fold(args, off)
    }

    /// For `worktree remove`: Git's own last look counts untracked files, though
    /// the owner's settings may hide them.
    pub(super) fn sees_untracked(self) -> Args {
        self.setting("status.showUntrackedFiles=all")
    }

    /// Fetches the branches of a configured remote into `refs/remotes/`, and
    /// nothing else, whatever the settings say. Run it as `Kind::Fetch`.
    pub(super) fn fetch_from(remote: &str) -> Args {
        let mut args = Args::new("fetch")
            // Rook fetches without being asked, so no hook runs. The second
            // setting is for hooks that the config itself holds.
            .setting("core.hooksPath=/dev/null")
            .setting("hook.reference-transaction.enabled=false")
            .opt("--no-tags")
            .opt("--no-prune")
            .opt("--no-prune-tags")
            .opt("--recurse-submodules=no")
            // Without this, `remote.<name>.fetch` still says where branches
            // are also stored, and `refs/heads/*` there would replace local ones.
            .opt("--refmap=")
            // It would go on in the background after Rook has closed.
            .opt("--no-auto-maintenance")
            .opt("--no-write-commit-graph")
            // That file belongs to the owner's own fetches.
            .opt("--no-write-fetch-head")
            .opt("--progress")
            .name(remote);
        let remote = args.plain_branch(OsStr::new(remote));
        let mut word = OsString::from("+refs/heads/*:refs/remotes/");
        word.push(remote);
        word.push("/*");
        args.words.push(word);
        args
    }

    /// Clones `url` into the new folder `name` below the folder it runs in,
    /// with `origin` as its only remote. Nothing of what is cloned runs.
    pub(super) fn clone_into(url: &str, name: &str) -> Args {
        let mut args = Args::new("clone")
            // A relative `core.hooksPath` of the owner's would find its hooks
            // among the files just cloned. The others are for hooks that the
            // config itself holds.
            .setting("core.hooksPath=/dev/null")
            .setting("hook.post-checkout.enabled=false")
            .setting("hook.post-index-change.enabled=false")
            .setting("hook.reference-transaction.enabled=false")
            .opt("--no-recurse-submodules")
            // `clone.defaultRemoteName` could give it another name.
            .opt("--origin=origin")
            .opt("--progress");
        if !url_is_allowed(OsStr::new(url)) {
            args.refuse(OsStr::new(url));
        }
        // Both after `--`, so neither can act as an option.
        args.path(url).path(name)
    }

    /// Moves the current branch, which is `branch`, forward to `commit`, or
    /// fails: it never makes a commit of its own.
    pub(super) fn fast_forward(branch: impl AsRef<OsStr>, commit: &str) -> Args {
        Args::merge_as(branch.as_ref(), "--ff-only").name(commit)
    }

    /// Merges `commit` into the current branch, which is `branch`, always with
    /// a commit of its own. Git stops before that commit at a conflict.
    pub(super) fn merge_commit(branch: impl AsRef<OsStr>, commit: &str, message: &str) -> Args {
        Args::merge_as(branch.as_ref(), "--no-ff")
            .merging_as_previewed()
            .opt("--commit")
            .opt("--no-edit")
            .opt("--no-log")
            .opt("--no-stat")
            .opt("--no-rerere-autoupdate")
            .opt("--cleanup=whitespace")
            .opt_value("--message", message)
            .name(commit)
    }

    /// Computes the same merge without touching a file, the index or a branch.
    /// It only adds objects. Run it with `Options::one_is_an_answer`: Git ends
    /// with 1 at a conflict.
    pub(super) fn merge_preview(commit: &str) -> Args {
        Args::new("merge-tree")
            .merging_as_previewed()
            .opt("--write-tree")
            .opt("-z")
            .opt("--name-only")
            .opt("--no-messages")
            // The names of the sides become part of file names such as
            // `x~HEAD`, so they are the ones `git merge` uses.
            .name("HEAD")
            .name(commit)
    }

    /// `merge` and `merge-tree` need not read the same settings. Both get
    /// Git's defaults for what decides which files a merge writes.
    fn merging_as_previewed(self) -> Args {
        self.setting("merge.renames=true")
            .setting("merge.directoryRenames=conflict")
    }

    fn merge_as(branch: &OsStr, how: &'static str) -> Args {
        // The branch's own options could name the strategy `ours`, which does
        // not move forward but makes a merge that drops the other changes.
        let mut options = OsString::from("branch.");
        options.push(branch);
        options.push(".mergeOptions=");
        options.push(how);
        let mut args = Args::new("merge")
            .setting(options)
            // It would go on in the background after Rook has closed.
            .setting("maintenance.auto=false")
            .opt("--quiet")
            .opt(how)
            // `pull.twohead` could name the same strategy.
            .opt("--strategy=ort")
            .opt("--no-squash")
            .opt("--no-autostash")
            // Git's own check for ignored files, for one that appears only now.
            .opt("--no-overwrite-ignore");
        // Git would end the setting's name at the first `=`.
        if branch.as_encoded_bytes().contains(&b'=') {
            args.refuse(branch);
        }
        args
    }

    /// For a refspec: a `:` or a `*` in the name would mean another branch, or
    /// all of them.
    fn plain_branch(&mut self, name: &OsStr) -> OsString {
        let bytes = name.as_encoded_bytes();
        if bytes.is_empty() || bytes.iter().any(|b| matches!(b, 0 | b':' | b'*')) {
            self.refuse(name);
        }
        name.into()
    }

    fn subcommand(&self) -> String {
        self.words[0].to_string_lossy().into_owned()
    }

    /// An option, written in Rook's code.
    pub fn opt(mut self, option: &'static str) -> Args {
        self.words.push(option.into());
        self
    }

    /// An option with a value from outside, joined as `--option=value`, so the
    /// value can never be read as an option of its own.
    pub fn opt_value(mut self, option: &'static str, value: impl AsRef<OsStr>) -> Args {
        debug_assert!(option.starts_with("--") && !option.contains('='));
        let mut word = OsString::from(option);
        word.push("=");
        word.push(value.as_ref());
        if has_nul(&word) {
            self.refuse(&word);
        }
        self.words.push(word);
        self
    }

    /// A branch, remote, commit or stash name. Refused when it starts with `-`
    /// (an option) or `+` (a forced refspec), or holds a `:` (a refspec such
    /// as `:main`, which deletes, or a transport such as `ext::`). Refspecs
    /// have builders of their own (`same_branch`, `lease`, `fetch_from`).
    pub fn name(mut self, name: impl AsRef<OsStr>) -> Args {
        let name = name.as_ref();
        let bytes = name.as_encoded_bytes();
        if bytes.is_empty()
            || bytes[0] == b'-'
            || bytes[0] == b'+'
            || bytes.contains(&b':')
            || bytes.contains(&0)
        {
            self.refuse(name);
        }
        self.words.push(name.into());
        self
    }

    /// A remote address: `https://`, `http://`, `ssh://`, `git://` or
    /// `file://`, an absolute path, or `user@host:path`. Any other
    /// `scheme://`, and `<transport>::<address>` (such as `ext::`), runs a
    /// helper program and is refused.
    pub fn url(mut self, url: impl AsRef<OsStr>) -> Args {
        let url = url.as_ref();
        if !url_is_allowed(url) {
            self.refuse(url);
        }
        self.words.push(url.into());
        self
    }

    /// A file name. They all go after `--`, and are taken literally.
    pub fn path(mut self, path: impl AsRef<OsStr>) -> Args {
        let path = path.as_ref();
        if path.is_empty() || has_nul(path) {
            self.refuse(path);
        }
        self.paths.push(path.into());
        self
    }

    /// `--cacheinfo` for `update-index`: exactly this mode, content and file.
    /// Git wants it as a word of its own; it starts with the mode, a number,
    /// so it can't act as an option.
    pub(super) fn index_entry(mut self, mode: &str, id: &str, path: impl AsRef<OsStr>) -> Args {
        let path = path.as_ref();
        let is_number = |text: &str| text.bytes().all(|b| b.is_ascii_hexdigit());
        if mode.is_empty() || !is_number(mode) || !is_number(id) || has_nul(path) {
            self.refuse(path);
        }
        let mut word = OsString::from(format!("{mode},{id},"));
        word.push(path);
        self.words.extend(["--cacheinfo".into(), word]);
        self
    }

    fn refuse(&mut self, word: &OsStr) {
        self.bad
            .get_or_insert_with(|| redact(&word.to_string_lossy()));
    }

    /// A push sends one branch to one remote. Anything else could send more or
    /// delete something, and so could Git's settings when no branch is named.
    fn check_push_words(&self, remote: &str) -> Result<(), GitError> {
        let bad = |words: &[&OsString]| {
            let words: Vec<_> = words.iter().map(|w| w.to_string_lossy()).collect();
            Err(GitError::BadName(redact(&words.join(" "))))
        };
        let is_known = |option: &OsString| {
            PUSH_OPTIONS.iter().any(|known| option == known)
                || self.forces && option.as_encoded_bytes().starts_with(LEASE.as_bytes())
        };
        let is_one_branch = |refspec: &OsString| {
            let refspec = refspec.as_encoded_bytes();
            let Some(at) = refspec.iter().position(|&b| b == b':') else {
                return false;
            };
            let (from, to) = (&refspec[..at], &refspec[at + 1..]);
            let is_source = if self.forces {
                is_commit(from)
            } else {
                from == to
            };
            is_source && to.starts_with(b"refs/heads/") && !to.contains(&b'*')
        };
        let words = self.words[1..].iter().chain(&self.paths);
        let (options, others): (Vec<&OsString>, Vec<&OsString>) =
            words.partition(|word| word.as_encoded_bytes().starts_with(b"-"));
        if let Some(option) = options.into_iter().find(|option| !is_known(option)) {
            return bad(&[option]);
        }
        match others[..] {
            [to, refspec] if to == remote && is_one_branch(refspec) => Ok(()),
            _ => bad(&others),
        }
    }

    fn to_argv(&self) -> Result<Vec<OsString>, GitError> {
        if let Some(bad) = &self.bad {
            return Err(GitError::BadName(bad.clone()));
        }
        if let Some(remote) = &self.push_remote {
            self.check_push_words(remote)?;
        }
        let runs_hooks = RUN_HOOKS.iter().any(|sub| self.words[0] == *sub);
        let for_hooks = runs_hooks && self.paths.is_empty();
        // It refuses the option. It takes names literally but for a `:` in
        // front, so the caller starts them with `./`.
        let not_literal = for_hooks || self.words[0] == "check-ignore";
        let mut argv: Vec<OsString> = ALWAYS
            .iter()
            .filter(|option| !(not_literal && **option == "--literal-pathspecs"))
            .map(OsString::from)
            .collect();
        argv.extend(self.settings.iter().cloned());
        if self.words[0] == "stash" {
            // Otherwise restoring could move a new file into a folder that was
            // renamed since, over an ignored file nobody looked for there.
            argv.extend(["-c", "merge.directoryRenames=false"].map(OsString::from));
        }
        argv.extend(self.words.iter().cloned());
        if !self.paths.is_empty() {
            argv.push("--".into());
            argv.extend(self.paths.iter().cloned());
        }
        Ok(argv)
    }
}

fn is_commit(id: &[u8]) -> bool {
    !id.is_empty() && id.iter().all(u8::is_ascii_hexdigit)
}

fn has_nul(word: &OsStr) -> bool {
    word.as_encoded_bytes().contains(&0)
}

fn url_is_allowed(url: &OsStr) -> bool {
    let Some(url) = url.to_str() else {
        return false;
    };
    if url.is_empty() || url.starts_with('-') || url.contains('\0') || url.contains("::") {
        return false;
    }
    if let Some((scheme, rest)) = url.split_once("://") {
        let authority = rest.split('/').next().unwrap_or("");
        let host = authority.rsplit('@').next().unwrap_or(authority);
        return ["https", "http", "ssh", "git", "file"].contains(&scheme) && !host.starts_with('-');
    }
    if url.starts_with('/') {
        return true;
    }
    // `user@host:path`: Git reads it as SSH when the `:` comes before any `/`.
    // A host that starts with `-` would reach ssh as an option.
    match url.split_once(':') {
        Some((host, _)) => {
            let host = host.rsplit('@').next().unwrap_or(host);
            !host.is_empty() && !host.contains('/') && !host.starts_with('-')
        }
        None => false,
    }
}

/// Whether a call can change the repository. Changes take Rook's
/// one-at-a-time lock; reads take no lock at all, not even Git's, and may
/// only use the subcommands in `READS`. A fetch adds objects and moves remote
/// branches, but no file, index or local branch. It takes a lock of its own,
/// so a server that does not answer never holds up local work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Read,
    Change,
    Fetch,
}

/// Lets another thread stop a running call.
#[derive(Clone, Debug, Default)]
pub struct Cancel {
    presses: Arc<AtomicUsize>,
    /// How many of them were for something earlier.
    earlier: usize,
}

impl Cancel {
    pub fn new() -> Cancel {
        Cancel::default()
    }
    pub fn cancel(&self) {
        self.presses.fetch_add(1, Ordering::SeqCst);
    }
    pub(super) fn is_cancelled(&self) -> bool {
        self.presses.load(Ordering::SeqCst) > self.earlier
    }
    /// For what comes after a stop: only another press stops it.
    pub(super) fn next(&self) -> Cancel {
        Cancel {
            presses: self.presses.clone(),
            earlier: self.presses.load(Ordering::SeqCst),
        }
    }
}

/// While Git runs, among the branches only `reference` may move, and only from
/// the commit `from` while no remote branch has it; with `from` empty, none
/// may. Git does not run the hook where the owner switched such hooks off, so
/// prove it first.
pub(super) struct MovesOnly {
    /// The checked-out branch in full, or `HEAD` on no branch.
    pub(super) reference: OsString,
    pub(super) from: String,
}

impl MovesOnly {
    /// Adds the hook to the settings of a call, and what it compares with to
    /// its environment.
    pub(super) fn apply(&self, command: &mut Command, settings: &mut Vec<(String, String)>) {
        let hook = [
            ("hook.rook-moves-only.command", MOVES_ONLY),
            ("hook.rook-moves-only.event", "reference-transaction"),
        ];
        settings.extend(hook.map(|(key, value)| (key.into(), value.into())));
        command
            .env("ROOK_PID", std::process::id().to_string())
            .env("ROOK_REF", &self.reference)
            .env("ROOK_FROM", &self.from)
            .env("ROOK_SAYS", GUARD_REFUSES);
    }
}

pub struct Options<'a> {
    pub time_limit: Duration,
    pub cancel: Option<Cancel>,
    /// Called with each line Git writes to stderr while it runs, such as
    /// `Receiving objects:  40% (4/10)`. Pass `--progress` to get them.
    pub progress: Option<&'a mut dyn FnMut(&str)>,
    /// Rook's one push rule, and the side of the host switcher that pushes. A
    /// push without them is refused.
    pub push_rule: Option<(&'a Rule, Side)>,
    /// With a push: refused unless the push rule reads just these addresses.
    pub(super) push_to: Option<&'a Urls>,
    /// Work on this copy of the index. Only `PrivateIndex` sets it.
    pub(super) index_file: Option<PathBuf>,
    /// The call is a commit, a switch, a pull or a push: it runs the owner's
    /// hooks, and a commit may sign. A failure is then always `Failed` or
    /// `Stopped` with everything they wrote (see `HOOK_OUTPUT`), never read as
    /// one of Git's own errors. It is stopped as Ctrl+C would, and hooks get `HOOK_GRACE` to
    /// clean up.
    pub(super) hooks: bool,
    /// Git and the hooks may open a window. Only a commit and a merge set it:
    /// `gpg` may ask for a passphrase.
    pub(super) windows: bool,
    /// A change that must not fetch what a partial clone lacks. A read never
    /// does. Hooks inherit this.
    pub(super) no_fetch: bool,
    /// Take commits as they are stored, without `refs/replace` and
    /// `info/grafts`. Both can make a commit look like another one, or make
    /// commits look merged that are not.
    pub(super) as_stored: bool,
    /// Take `.gitattributes` from this commit or tree, not from the working
    /// folder. A Git older than `KNOWS_ATTR_SOURCE` ignores it without a word.
    pub(super) attributes: Option<String>,
    /// Sign as Git's own stash does when the owner has set no name.
    pub(super) stand_in: bool,
    /// Keep only this many bytes of standard output. The rest is read and
    /// dropped, so Git still ends by itself.
    pub(super) keep: Option<u64>,
    /// Exit code 1 is an answer and no failure: see `Output::is_one`.
    pub(super) one_is_an_answer: bool,
    /// Settings for this call that win over every file. They go by the
    /// environment, because a program's arguments are readable by everyone on
    /// this PC and an address can hold a password.
    pub(super) settings: Vec<(String, String)>,
    /// What the program reads from its input, which is otherwise empty. Also
    /// kept out of the arguments for that reason.
    pub(super) input: Option<Vec<u8>>,
    /// Only an amend sets it, so that it replaces only the commit that was shown.
    pub(super) moves_only: Option<MovesOnly>,
}

impl Default for Options<'_> {
    fn default() -> Self {
        Options {
            time_limit: DEFAULT_TIME_LIMIT,
            cancel: None,
            progress: None,
            push_rule: None,
            push_to: None,
            index_file: None,
            hooks: false,
            windows: false,
            no_fetch: false,
            as_stored: false,
            attributes: None,
            stand_in: false,
            keep: None,
            one_is_an_answer: false,
            settings: Vec::new(),
            input: None,
            moves_only: None,
        }
    }
}

/// Settings that make a push to `remote` go to `urls`, whatever the files say
/// by the time Git reads them. Git would still rewrite an address that a file's
/// `insteadOf` fits, so it gets a random word in place of each one, which only
/// the settings here turn into the address: the longest match wins.
fn only_to(remote: &str, urls: &[String]) -> Result<Vec<(String, String)>, GitError> {
    let key = format!("remote.{remote}.pushurl");
    // The empty one drops those from the files.
    let mut settings = vec![(key.clone(), String::new())];
    for url in urls {
        let word = random_hex::<16>().map_err(|e| GitError::Start(e.to_string()))?;
        let word = format!("rook-{word}");
        settings.push((key.clone(), word.clone()));
        settings.push((format!("url.{url}.insteadOf"), word));
    }
    Ok(settings)
}

/// One time limit and one cancel for several calls in a row, such as the
/// lookups of the push rule and then the push.
#[derive(Clone, Debug)]
pub struct Deadline {
    ends: Instant,
    cancel: Option<Cancel>,
}

impl Deadline {
    pub fn new(time_limit: Duration, cancel: Option<Cancel>) -> Deadline {
        Deadline {
            ends: Instant::now() + time_limit,
            cancel,
        }
    }

    /// For the next lookup: at most `each`, and no more than what is left.
    pub(super) fn options(&self, each: Duration) -> Options<'static> {
        Options {
            time_limit: self.left().min(each),
            cancel: self.cancel.clone(),
            ..Options::default()
        }
    }

    /// For the call the lookups were for: its own options, with the time that
    /// is left. With none left, it must not start.
    fn rest<'a>(&self, options: Options<'a>) -> Result<Options<'a>, GitError> {
        let time_limit = self.left();
        if time_limit.is_zero() {
            return Err(GitError::TimedOut);
        }
        Ok(Options {
            time_limit,
            ..options
        })
    }

    pub(super) fn is_over(&self) -> bool {
        self.left().is_zero()
    }

    fn left(&self) -> Duration {
        self.ends.saturating_duration_since(Instant::now())
    }
}

#[derive(Debug)]
pub struct Output {
    /// Exactly what Git wrote: file content and diffs must stay whole. Use
    /// `stdout_for_display` to show it.
    pub stdout: Vec<u8>,
    /// With any address that held a token, and its query string, redacted.
    pub stderr: String,
    /// Git ended with 1, and the caller had set `Options::one_is_an_answer`.
    pub(super) is_one: bool,
}

impl Output {
    /// Standard output with any address that held a token, and its query
    /// string, redacted: for showing, such as `remote -v`, never for data.
    pub fn stdout_for_display(&self) -> String {
        redact(&String::from_utf8_lossy(&self.stdout))
    }
}

/// The installed `git`, checked once. Rook holds one shared `Git` (in Tauri's
/// state): the one-change-at-a-time lock lives in it, so a second `Git` would
/// not see the first one's changes.
pub struct Git {
    program: PathBuf,
    version: Version,
    /// Rook's own environment, read once. Its `GIT_*` variables never reach Git.
    inherited: Vec<(OsString, OsString)>,
    /// Variables set on top. Tests use this for a fake HOME.
    env: Vec<(OsString, OsString)>,
    busy: Mutex<HashSet<PathBuf>>,
}

/// Without the variables: an environment can hold tokens.
impl fmt::Debug for Git {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Git")
            .field("program", &self.program)
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

impl Git {
    /// The `git` on PATH.
    pub fn find() -> Result<Git, GitError> {
        Git::with_env("git", Vec::new())
    }

    /// A given `git` program, with extra environment variables.
    pub fn with_env(
        program: impl Into<PathBuf>,
        env: Vec<(OsString, OsString)>,
    ) -> Result<Git, GitError> {
        let mut git = Git {
            program: program.into(),
            version: Version(0, 0, 0),
            inherited: std::env::vars_os().collect(),
            env,
            busy: Mutex::new(HashSet::new()),
        };
        let mut command = Command::new(&git.program);
        command.arg("--version");
        git.prepare(&mut command, None);
        let options = Options {
            time_limit: LOOKUP_LIMIT,
            ..Options::default()
        };
        let output = supervise(command, options, None)?;
        let text = String::from_utf8_lossy(&output.stdout);
        let version = Version::parse(&text).ok_or(GitError::Missing)?;
        if version < MINIMUM {
            return Err(GitError::TooOld(version));
        }
        git.version = version;
        Ok(git)
    }

    pub fn version(&self) -> Version {
        self.version
    }

    /// As if Rook had been started with this variable.
    #[cfg(test)]
    pub(super) fn inherit(&mut self, name: &str, value: &str) {
        self.inherited.push((name.into(), value.into()));
    }

    pub fn read(&self, repo: &Path, args: &Args) -> Result<Output, GitError> {
        self.run(repo, Kind::Read, args, Options::default())
    }

    pub fn change(&self, repo: &Path, args: &Args) -> Result<Output, GitError> {
        self.run(repo, Kind::Change, args, Options::default())
    }

    /// Runs one call in `repo`, which must exist.
    pub fn run(
        &self,
        repo: &Path,
        kind: Kind,
        args: &Args,
        options: Options<'_>,
    ) -> Result<Output, GitError> {
        match kind {
            Kind::Read => {
                let within = Deadline::new(options.time_limit, options.cancel.clone());
                self.check_programs(repo, within.options(LOOKUP_LIMIT))?;
                self.read_checked(repo, args, within.rest(options)?)
            }
            Kind::Change => self.hold(repo)?.run(args, options),
            Kind::Fetch => {
                let sub = args.subcommand();
                if sub != "fetch" {
                    return Err(GitError::NotARead(sub));
                }
                let within = Deadline::new(options.time_limit, options.cancel.clone());
                // Rook fetches when a repository is opened, without being asked.
                self.check_programs(repo, within.options(LOOKUP_LIMIT))?;
                let argv = args.to_argv()?;
                // Nothing is at this path: it only names the lock.
                let _lock = self.lock_as(common_or_own(repo).join("fetch"))?;
                self.exec(repo, kind, argv, within.rest(options)?)
            }
        }
    }

    /// Takes the repository's one-change-at-a-time lock, for several changing
    /// calls that belong together.
    pub(super) fn hold<'a>(&'a self, repo: &'a Path) -> Result<Held<'a>, GitError> {
        fence(repo)?;
        Ok(Held {
            repo,
            lock: self.lock(repo)?,
        })
    }

    /// A read whose caller has just called `check_programs`, once for all of
    /// several reads in a row. Anything that is not a read is refused here.
    pub(super) fn read_checked(
        &self,
        repo: &Path,
        args: &Args,
        options: Options<'_>,
    ) -> Result<Output, GitError> {
        let mut argv = args.to_argv()?;
        fence(repo)?;
        let sub = args.subcommand();
        if !is_read(args) {
            return Err(GitError::NotARead(sub));
        }
        if let Some(word) = args.words.iter().find(|w| {
            let w = w.to_string_lossy();
            SUBMODULE_OPTIONS.iter().any(|o| w.starts_with(o))
        }) {
            return Err(GitError::BadName(redact(&word.to_string_lossy())));
        }
        if DIFFING_READS.contains(&sub.as_str()) {
            argv.insert(ALWAYS.len() + 1, "--ignore-submodules=dirty".into());
        }
        self.exec(repo, Kind::Read, argv, options)
    }

    /// Refuses everything that could send commits to a server, except a push
    /// from `Args::push_to` that the push rule allows. Runs under the
    /// repository's lock, straight before the change itself. The rule's
    /// lookups share the push's cancel and time limit; the options come back
    /// with the time that is left.
    fn check_push<'a>(
        &self,
        repo: &Path,
        args: &Args,
        options: Options<'a>,
    ) -> Result<Options<'a>, GitError> {
        let sub = args.subcommand();
        // Something like `-c` in the subcommand's place would hide the real one.
        if !sub.starts_with('-') && !SENDS.contains(&sub.as_str()) {
            return Ok(options);
        }
        let (Some(remote), Some((rule, side))) = (&args.push_remote, options.push_rule) else {
            return Err(GitError::PushRefused(No::NotAsked));
        };
        if self.version < PUSH_MINIMUM {
            return Err(GitError::TooOldToPush(self.version));
        }
        let within = Deadline::new(options.time_limit, options.cancel.clone());
        let answer = rule.check_for_push(self, repo, Write::Push { side, remote }, &within);
        if options.cancel.as_ref().is_some_and(Cancel::is_cancelled) {
            return Err(GitError::Cancelled);
        }
        let urls = answer.map_err(GitError::PushRefused)?;
        if options.push_to.is_some_and(|checked| *checked != urls) {
            return Err(GitError::PushRefused(No::ChangedRemote));
        }
        let mut options = within.rest(options)?;
        options.settings = only_to(remote, &urls.0)?;
        Ok(options)
    }

    /// A dangerous change. Under the repository's lock, `state_now` reads the
    /// state again, the confirmation is checked against it and used up, and
    /// the change runs; nothing can change the repository in between.
    #[allow(clippy::too_many_arguments)]
    pub fn change_confirmed(
        &self,
        repo: &Path,
        confirmations: &Confirmations,
        token: Option<&str>,
        action: &Action,
        state_now: impl FnOnce(&Git) -> Result<State, GitError>,
        args: &Args,
        options: Options<'_>,
    ) -> Result<Output, GitError> {
        let argv = args.to_argv()?;
        fence(repo)?;
        let _lock = self.lock(repo)?;
        let state = state_now(self)?;
        confirmations
            .check(token, repo, action, &state)
            .map_err(GitError::Refused)?;
        let options = self.check_push(repo, args, options)?;
        self.exec(repo, Kind::Change, argv, options)
    }

    fn exec(
        &self,
        repo: &Path,
        kind: Kind,
        argv: Vec<OsString>,
        options: Options<'_>,
    ) -> Result<Output, GitError> {
        let mut command = Command::new(&self.program);
        command.args(&argv).current_dir(repo);
        self.prepare(&mut command, Some(repo));
        if kind == Kind::Read {
            command.env("GIT_OPTIONAL_LOCKS", "0");
            // In a partial clone, a read fetches the objects it misses. The
            // first variable needs Git 2.44; no allowed protocol covers older.
            if argv.get(ALWAYS.len()).is_some_and(|sub| sub != "ls-remote") {
                command.env("GIT_NO_LAZY_FETCH", "1");
                command.env("GIT_ALLOW_PROTOCOL", "none");
            }
        }
        if let Some(index) = &options.index_file {
            command.env("GIT_INDEX_FILE", index);
        }
        if options.no_fetch {
            command.env("GIT_NO_LAZY_FETCH", "1");
        }
        if options.as_stored {
            command.env("GIT_NO_REPLACE_OBJECTS", "1");
            // Not there. Git writes a hint for any file it can open.
            command.env("GIT_GRAFT_FILE", "/dev/null/none");
        }
        let mut settings = options.settings.clone();
        if let Some(only) = &options.moves_only {
            only.apply(&mut command, &mut settings);
        }
        if !settings.is_empty() {
            command.env("GIT_CONFIG_COUNT", settings.len().to_string());
        }
        for (i, (key, value)) in settings.iter().enumerate() {
            command.env(format!("GIT_CONFIG_KEY_{i}"), key);
            command.env(format!("GIT_CONFIG_VALUE_{i}"), value);
        }
        if let Some(tree) = &options.attributes {
            command.env("GIT_ATTR_SOURCE", tree);
        }
        if options.stand_in {
            for (name, value) in [
                ("GIT_AUTHOR_NAME", "git"),
                ("GIT_AUTHOR_EMAIL", "git@stash"),
                ("GIT_COMMITTER_NAME", "git"),
                ("GIT_COMMITTER_EMAIL", "git@stash"),
            ] {
                command.env(name, value);
            }
        }
        for (key, value) in &self.inherited {
            if options.windows && WINDOW_VARIABLES.iter().any(|window| key == window) {
                command.env(key, value);
            }
        }
        // In a linked working folder `.git` is a file that names the folder.
        // While a fetch runs, the lock there can be another Git's.
        let lock_file = git_dir(repo)
            .filter(|_| kind != Kind::Fetch)
            .map(|folder| folder.join("index.lock"));
        supervise(command, options, lock_file.as_deref())
    }

    /// Runs a program other than Git: `ssh -G` for the server behind an SSH
    /// alias, `forgejo-api` and `gh` for what a host says. It runs in `folder`,
    /// with no input but `Options::input`, and with Git's clean environment, so
    /// `ssh` is the one that Git finds on PATH. The two for a host get some
    /// settings more.
    pub(super) fn helper(
        &self,
        program: &'static str,
        args: &[&OsStr],
        folder: &Path,
        options: Options<'_>,
    ) -> Result<Output, GitError> {
        let mut command = Command::new(program);
        command.args(args).current_dir(folder);
        self.prepare(&mut command, None);
        if HOST_HELPERS.contains(&program) {
            command.envs(HOST_HELPER_SETTINGS);
            for name in NOT_FOR_HOST_HELPERS {
                command.env_remove(name);
            }
        }
        supervise(command, options, None).map_err(|e| match e {
            GitError::Missing => GitError::Start(format!("{program} is not installed")),
            e => e,
        })
    }

    /// Refuses a read when the repository's own config names a program that
    /// Git would run.
    pub(super) fn check_programs(&self, repo: &Path, options: Options<'_>) -> Result<(), GitError> {
        fence(repo)?;
        let mut command = Command::new(&self.program);
        command
            .args(ALWAYS)
            .args([
                "config",
                "--includes",
                "--show-scope",
                "--name-only",
                "--get-regexp",
                PROGRAM_SETTINGS,
            ])
            .current_dir(repo);
        self.prepare(&mut command, Some(repo));
        command.env("GIT_OPTIONAL_LOCKS", "0");
        let output = match supervise(command, options, None) {
            Ok(output) => output,
            // 1: none set.
            Err(GitError::Failed { code: Some(1), .. }) => return Ok(()),
            Err(e) => return Err(e),
        };
        let text = String::from_utf8_lossy(&output.stdout);
        for line in text.lines() {
            if let Some((scope, key)) = line.split_once('\t')
                && (scope == "local" || scope == "worktree")
            {
                // A key can hold an address, as in `credential.<url>.helper`.
                return Err(GitError::RepositoryRunsPrograms(redact(key)));
            }
        }
        Ok(())
    }

    /// A clean environment: no inherited `GIT_*` variable (`GIT_DIR` and
    /// others could point Git at another repository), and nothing that could
    /// ask a question.
    fn prepare(&self, command: &mut Command, repo: Option<&Path>) {
        command.env_clear();
        for (key, value) in &self.inherited {
            let asks = ASKING_VARIABLES.iter().any(|asking| key == asking);
            if !key.as_encoded_bytes().starts_with(b"GIT_") && !asks {
                command.env(key, value);
            }
        }
        command
            .env("GIT_TERMINAL_PROMPT", "0")
            // Empty, so Git neither runs `core.askPass` nor `SSH_ASKPASS`.
            .env("GIT_ASKPASS", "")
            .env("SSH_ASKPASS_REQUIRE", "never")
            .env("GIT_SSH_COMMAND", SSH_COMMAND)
            .env("GIT_SSH_VARIANT", "ssh")
            .env("GIT_EDITOR", "false")
            .env("GIT_SEQUENCE_EDITOR", "false")
            .env("GIT_PAGER", "cat")
            .env("LC_ALL", "C")
            .stdin(Stdio::null());
        // Git looks no further up than the folder it was given; `fence` made
        // sure the path holds no `:`, which would split this list.
        if let Some(parent) = repo.map(full_path).as_deref().and_then(Path::parent) {
            command.env("GIT_CEILING_DIRECTORIES", parent);
        }
        command.envs(self.env.iter().map(|(k, v)| (k, v)));
    }

    /// All working folders of one repository share its lock, because they share
    /// its branches.
    fn lock(&self, repo: &Path) -> Result<Busy<'_>, GitError> {
        self.lock_as(common_or_own(repo))
    }

    fn lock_as(&self, key: PathBuf) -> Result<Busy<'_>, GitError> {
        let mut busy = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        if !busy.insert(key.clone()) {
            return Err(GitError::Busy);
        }
        Ok(Busy { git: self, key })
    }
}

/// Whether a call only reads: a listed subcommand, or a listed form of one.
fn is_read(args: &Args) -> bool {
    let sub = args.subcommand();
    if READS.contains(&sub.as_str()) {
        return true;
    }
    READ_FORMS
        .iter()
        .any(|(name, form)| *name == sub && args.words.get(1).is_some_and(|w| w == form))
        && !args.words.iter().any(|word| word == "-w")
}

/// What all working folders of one repository have in common.
pub(super) fn common_or_own(repo: &Path) -> PathBuf {
    common_dir(repo).unwrap_or_else(|| full_path(repo))
}

fn full_path(repo: &Path) -> PathBuf {
    repo.canonicalize().unwrap_or_else(|_| repo.to_path_buf())
}

/// `GIT_CEILING_DIRECTORIES` is split at `:`, so a path above the repository
/// that holds one cannot be fenced in, and is refused.
fn fence(repo: &Path) -> Result<(), GitError> {
    let full = full_path(repo);
    match full.parent() {
        Some(parent) if parent.as_os_str().as_encoded_bytes().contains(&b':') => {
            Err(GitError::BadPath(redact(&full.to_string_lossy())))
        }
        _ => Ok(()),
    }
}

/// The repository's lock, held for as long as this lives, and the changing
/// calls made under it.
pub(super) struct Held<'a> {
    repo: &'a Path,
    lock: Busy<'a>,
}

impl Held<'_> {
    pub(super) fn run(&self, args: &Args, options: Options<'_>) -> Result<Output, GitError> {
        self.run_after(args, options, || Ok::<(), GitError>(()))?
    }

    /// `run`, with a last look when the push rule has answered, which can take a
    /// while. An error from `last_look` ends the call before Git starts. It
    /// comes back apart from how Git ended.
    pub(super) fn run_after<E>(
        &self,
        args: &Args,
        options: Options<'_>,
        last_look: impl FnOnce() -> Result<(), E>,
    ) -> Result<Result<Output, GitError>, E> {
        let (argv, options) = match self.ready(args, options) {
            Ok(ready) => ready,
            Err(no) => return Ok(Err(no)),
        };
        last_look()?;
        Ok(self.lock.git.exec(self.repo, Kind::Change, argv, options))
    }

    /// Everything that comes before Git starts.
    fn ready<'a>(
        &self,
        args: &Args,
        options: Options<'a>,
    ) -> Result<(Vec<OsString>, Options<'a>), GitError> {
        let argv = args.to_argv()?;
        if args.forces {
            return Err(GitError::Refused(Refused::NotConfirmed));
        }
        Ok((argv, self.lock.git.check_push(self.repo, args, options)?))
    }
}

/// Held while a changing operation runs.
struct Busy<'a> {
    git: &'a Git,
    key: PathBuf,
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        let mut busy = self.git.busy.lock().unwrap_or_else(|e| e.into_inner());
        busy.remove(&self.key);
    }
}

/// How long to wait for output after Git has ended, in case something it
/// started still holds the pipe.
const DRAIN: Duration = Duration::from_secs(2);
/// How long Git gets to remove its lock files after being asked to stop.
const GRACE: Duration = Duration::from_secs(2);
/// The same for a commit. Git ends at once, but a hook may first have to put
/// back files it moved away.
const HOOK_GRACE: Duration = Duration::from_secs(10);
/// How often to look whether hooks still run: each look reads all of /proc.
const LOOK_AGAIN: Duration = Duration::from_millis(250);
const TICK: Duration = Duration::from_millis(25);

/// A program's input, as a file that exists only in memory. Nothing has to feed
/// it through a pipe, so a program that never reads it, or leaves it open to
/// something it started, holds up no thread of Rook's.
fn input_file(input: &[u8]) -> std::io::Result<File> {
    // SAFETY: the name is a C string, and the new descriptor is owned by the
    // `File` alone.
    let mut file = unsafe {
        let descriptor = libc::memfd_create(c"rook-input".as_ptr(), libc::MFD_CLOEXEC);
        if descriptor == -1 {
            return Err(std::io::Error::last_os_error());
        }
        File::from_raw_fd(descriptor)
    };
    file.write_all(input)?;
    file.rewind()?;
    Ok(file)
}

/// Runs one prepared command with the time limit and cancel. `lock_file` is
/// Git's index lock, checked when Git had to be killed.
fn supervise(
    mut command: Command,
    mut options: Options<'_>,
    lock_file: Option<&Path>,
) -> Result<Output, GitError> {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    // A session of its own: no terminal to ask on, and the whole group (ssh,
    // hooks) can be stopped together. If Rook was started with SIGINT ignored,
    // Git would inherit that and could go on after a stop.
    // SAFETY: setsid and signal are async-signal-safe and touch no memory.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 || libc::signal(libc::SIGINT, libc::SIG_DFL) == libc::SIG_ERR {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let lock_was_there = lock_file.is_some_and(Path::exists);
    if let Some(input) = options.input.take() {
        let input = input_file(&input).map_err(|e| GitError::Start(e.to_string()))?;
        command.stdin(input);
    }
    let mut child = command.spawn().map_err(|e| match e.kind() {
        ErrorKind::NotFound => GitError::Missing,
        _ => GitError::Start(e.to_string()),
    })?;
    let group = child.id() as libc::pid_t;

    let (out_tx, out_rx) = mpsc::channel();
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let keep = options.keep.unwrap_or(u64::MAX);
    std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = stdout.by_ref().take(keep).read_to_end(&mut buffer);
        let _ = std::io::copy(&mut stdout, &mut std::io::sink());
        let _ = out_tx.send(buffer);
    });
    let (err_tx, err_rx) = mpsc::channel::<Vec<u8>>();
    let mut stderr = child.stderr.take().expect("stderr is piped");
    std::thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        while let Ok(n) = stderr.read(&mut chunk) {
            if n == 0 || err_tx.send(chunk[..n].to_vec()).is_err() {
                break;
            }
        }
    });

    let started = Instant::now();
    let mut stderr_text = Vec::new();
    let mut pending = Vec::new();
    // Whether a word or a line was cut off, and its rest is still to come.
    let (mut skips_word, mut skips_line) = (false, false);
    let mut ended_at: Option<Instant> = None;
    let mut status = None;
    let mut stopped: Option<(GitError, Instant)> = None;
    let mut killed = false;
    let mut next_look = started;
    // Hooks expect Ctrl+C. Git removes its lock files after either signal.
    let (ask_to_stop, grace) = if options.hooks {
        (libc::SIGINT, HOOK_GRACE)
    } else {
        (libc::SIGTERM, GRACE)
    };
    loop {
        match err_rx.recv_timeout(TICK) {
            Ok(bytes) => {
                stderr_text.extend_from_slice(after_cut(&bytes, &mut skips_word, is_space));
                pending.extend_from_slice(after_cut(&bytes, &mut skips_line, ends_line));
                // Only a new line break can finish a line. Searching all of a
                // very long line again for each chunk would fall behind Git.
                if bytes.iter().any(|&b| ends_line(b)) {
                    report_lines(&mut pending, &mut options.progress, false);
                }
                if options.hooks && stderr_text.len() > 2 * HOOK_OUTPUT {
                    skips_word = leave_out_middle(&mut stderr_text);
                }
                if options.hooks && pending.len() > HOOK_OUTPUT {
                    pending.clear();
                    skips_line = true;
                }
            }
            Err(RecvTimeoutError::Disconnected) if status.is_some() => break,
            Err(RecvTimeoutError::Disconnected) => std::thread::sleep(TICK),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if status.is_none() {
            match &stopped {
                None => {
                    let why = if options.cancel.as_ref().is_some_and(Cancel::is_cancelled) {
                        Some(GitError::Cancelled)
                    } else if started.elapsed() > options.time_limit {
                        Some(GitError::TimedOut)
                    } else {
                        None
                    };
                    if let Some(why) = why {
                        let _ = signal(group, ask_to_stop);
                        stopped = Some((why, Instant::now()));
                    }
                }
                Some((_, at)) if at.elapsed() > grace => {
                    let _ = signal(group, libc::SIGKILL);
                    killed = true;
                }
                Some(_) => {}
            }
            // A stopped hook may still be cleaning up. Git stays unreaped
            // meanwhile, so the group can still be killed after `grace`.
            let hooks_may_run = options.hooks && stopped.is_some() && !killed;
            // Looked at without reaping: until the reap, Git's PID and its
            // group's number can't be anyone else's.
            match exited(group) {
                Ok(true) if hooks_may_run && Instant::now() < next_look => {}
                Ok(true) if hooks_may_run && still_runs(group) => {
                    next_look = Instant::now() + LOOK_AGAIN;
                }
                Ok(true) => {
                    if stopped.is_some() {
                        // Whatever Git started and left behind goes too: now,
                        // while Git is still an unreaped child, never after.
                        let _ = signal(group, libc::SIGKILL);
                    }
                    let s = child
                        .wait()
                        .map_err(|e| GitError::Unfinished(e.to_string()))?;
                    status = Some(s);
                    ended_at = Some(Instant::now());
                }
                Ok(false) => {}
                Err(e) => return Err(GitError::Unfinished(e.to_string())),
            }
        } else if ended_at.is_some_and(|t| t.elapsed() > DRAIN) {
            break;
        }
    }
    report_lines(&mut pending, &mut options.progress, true);
    if options.hooks {
        leave_out_middle(&mut stderr_text);
    }
    let stderr = redact(&String::from_utf8_lossy(&stderr_text));
    if let Some((why, _)) = stopped {
        // Git is reaped by now, so its group is never signalled here: what it
        // left behind was killed just before the reap.
        if killed
            && !lock_was_there
            && let Some(lock) = lock_file.filter(|lock| lock.exists())
        {
            return Err(GitError::LeftLock(lock.to_path_buf()));
        }
        if options.hooks {
            return Err(GitError::Stopped {
                why: Box::new(why),
                output: stderr,
            });
        }
        return Err(why);
    }
    let status = status.expect("the loop ends only after Git ended");
    // Something Git started may still hold the pipe; never pass on a part.
    let stdout = out_rx
        .recv_timeout(DRAIN)
        .map_err(|_| GitError::Unfinished("its output did not end".into()))?;
    let is_one = options.one_is_an_answer && status.code() == Some(1);
    if status.success() || is_one {
        return Ok(Output {
            stdout,
            stderr,
            is_one,
        });
    }
    if options.hooks {
        // Git says on stdout that nothing is left to commit, and what a
        // `pre-push` hook writes there stays there.
        let mut stdout = stdout;
        leave_out_middle(&mut stdout);
        return Err(GitError::Failed {
            code: status.code(),
            message: redact(&String::from_utf8_lossy(&stdout)) + &stderr,
        });
    }
    Err(classify(status.code(), stderr))
}

/// Keeps the first and the last half of `HOOK_OUTPUT`: a hook names what it
/// checked first, and what failed last. It cuts only at white space: `redact`
/// does not know the rest of an address by itself, and a token could be in it.
/// True when the last word was cut off, so what still comes of it must go too.
fn leave_out_middle(text: &mut Vec<u8>) -> bool {
    if text.len() <= HOOK_OUTPUT {
        return false;
    }
    let half = HOOK_OUTPUT / 2;
    let later = text.len() - half;
    let first_end = text[..half].iter().rposition(|&b| is_space(b));
    let last_start = text[later..].iter().position(|&b| is_space(b));
    let cut = first_end.map_or(0, |at| at + 1)..last_start.map_or(text.len(), |at| later + at);
    let note = b"\n[Rook left out the middle of this output]\n";
    text.splice(cut, note.iter().copied());
    last_start.is_none()
}

fn is_space(byte: u8) -> bool {
    byte.is_ascii_whitespace()
}

fn ends_line(byte: u8) -> bool {
    matches!(byte, b'\n' | b'\r')
}

/// While `skips`, only what comes from the next `end` on, which ends the
/// skipping.
fn after_cut<'a>(bytes: &'a [u8], skips: &mut bool, end: fn(u8) -> bool) -> &'a [u8] {
    if !*skips {
        return bytes;
    }
    let Some(at) = bytes.iter().position(|&b| end(b)) else {
        return &[];
    };
    *skips = false;
    &bytes[at..]
}

/// Passes each finished line (ended by `\n` or the `\r` of a progress meter)
/// to the progress callback.
fn report_lines(pending: &mut Vec<u8>, progress: &mut Option<&mut dyn FnMut(&str)>, all: bool) {
    while let Some(end) = pending.iter().position(|&b| b == b'\n' || b == b'\r') {
        let line: Vec<u8> = pending.drain(..=end).collect();
        let line = redact(String::from_utf8_lossy(&line[..end]).trim());
        if let (Some(report), false) = (progress.as_mut(), line.is_empty()) {
            report(&line);
        }
    }
    if all && !pending.is_empty() {
        let line = redact(String::from_utf8_lossy(pending).trim());
        pending.clear();
        if let (Some(report), false) = (progress.as_mut(), line.is_empty()) {
            report(&line);
        }
    }
}

pub(super) fn classify(code: Option<i32>, message: String) -> GitError {
    let lower = message.to_lowercase();
    if lower.contains("terminal prompts disabled")
        || lower.contains("could not read username")
        || lower.contains("could not read password")
        || lower.contains("unable to get password")
        || lower.contains("unable to get username")
    {
        GitError::SignInNeeded
    } else if lower.contains("remote host identification has changed") {
        // SSH ends this one with "Host key verification failed" too.
        GitError::HostKeyChanged
    } else if lower.contains("host key verification failed") {
        GitError::UnknownHostKey
    } else if lower.contains("permission denied (publickey") {
        GitError::KeyRefused
    } else {
        GitError::Failed { code, message }
    }
}

/// Removes the user and password part of every address, such as the token in
/// `https://oauth2:TOKEN@host/repo.git`, and its whole query string, such as
/// `?access_token=TOKEN`.
pub fn redact(text: &str) -> String {
    // Only ASCII bytes are replaced, at ASCII boundaries, so this stays UTF-8.
    String::from_utf8(redact_bytes(text.as_bytes())).expect("redact keeps UTF-8")
}

pub fn redact_bytes(text: &[u8]) -> Vec<u8> {
    let ends = |b: u8| b.is_ascii_whitespace() || b"'\"<>`".contains(&b);
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    while let Some(at) = find(&text[i..], b"://") {
        let start = i + at + 3;
        out.extend_from_slice(&text[i..start]);
        // The authority: up to the path, query or fragment.
        let mut end = start;
        while end < text.len() && !ends(text[end]) && !b"/?#".contains(&text[end]) {
            end += 1;
        }
        let authority = &text[start..end];
        match authority.iter().rposition(|&b| b == b'@') {
            Some(at) => {
                out.extend_from_slice(b"***");
                out.extend_from_slice(&authority[at..]);
            }
            None => out.extend_from_slice(authority),
        }
        // The path, then the query string, which is dropped.
        let mut j = end;
        while j < text.len() && !ends(text[j]) && text[j] != b'?' {
            j += 1;
        }
        out.extend_from_slice(&text[end..j]);
        if j < text.len() && text[j] == b'?' {
            out.extend_from_slice(b"?***");
            while j < text.len() && !ends(text[j]) {
                j += 1;
            }
        }
        i = j;
    }
    out.extend_from_slice(&text[i..]);
    out
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::net::TcpListener;
    use std::thread;

    use super::super::test_repo::{TestRepo, script, wait_for};

    fn sandbox(name: &str) -> TestRepo {
        TestRepo::new(name)
    }

    fn commit(s: &TestRepo, message: &str) -> Result<Output, GitError> {
        s.git.change(
            &s.repo,
            &Args::new("commit")
                .opt("--quiet")
                .opt("--allow-empty")
                .opt_value("--message", message),
        )
    }

    #[test]
    fn odd_file_names_are_handled_as_names() {
        let s = sandbox("names");
        let names = [
            " leading space",
            "two words",
            "-n",
            "--force",
            "line\nbreak",
            "fönster ünd ☃",
            "*",
            ":(top)magic",
        ];
        for name in names {
            fs::write(s.repo.join(name), name).unwrap();
        }
        // Not added: the literal `*` pathspec must not match it.
        fs::write(s.repo.join("other"), "x").unwrap();
        let mut add = Args::new("add");
        for name in names {
            add = add.path(name);
        }
        s.git.change(&s.repo, &add).unwrap();
        let listed = s
            .git
            .read(&s.repo, &Args::new("ls-files").opt("-z"))
            .unwrap()
            .stdout;
        let mut listed: Vec<&str> = std::str::from_utf8(&listed)
            .unwrap()
            .split('\0')
            .filter(|n| !n.is_empty())
            .collect();
        listed.sort();
        let mut expected = names.to_vec();
        expected.sort();
        assert_eq!(listed, expected);
    }

    #[test]
    fn odd_branch_names_are_names_or_refused() {
        let s = sandbox("branches");
        commit(&s, "first").unwrap();
        s.git
            .change(&s.repo, &Args::new("branch").name("fönster-☃"))
            .unwrap();
        let out = s
            .git
            .read(
                &s.repo,
                &Args::new("for-each-ref").opt_value("--format", "%(refname:short)"),
            )
            .unwrap();
        assert!(String::from_utf8_lossy(&out.stdout).contains("fönster-☃"));
        for name in [
            "-D",
            "--delete",
            "",
            "a\0b",
            "+main",
            ":main",
            "main:main",
            "ext::sh -c touch% x",
            "https://example.com/r.git",
        ] {
            let refused = s
                .git
                .change(&s.repo, &Args::new("branch").name(name))
                .unwrap_err();
            assert!(
                matches!(refused, GitError::BadName(_)),
                "{name:?}: {refused:?}"
            );
        }
        // A message that looks like an option is a value, not an option.
        commit(&s, "--amend").unwrap();
        let log = s
            .git
            .read(&s.repo, &Args::new("log").opt_value("--format", "%s"))
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&log.stdout), "--amend\nfirst\n");
    }

    /// A local HTTP server that answers every request with `reply`.
    fn server(reply: &'static [u8]) -> u16 {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        thread::spawn(move || {
            for stream in server.incoming().flatten().take(20) {
                let mut stream = stream;
                let mut request = [0u8; 4096];
                let _ = stream.read(&mut request);
                let _ = stream.write_all(reply);
            }
        });
        port
    }

    /// Built at run time, so no secret-looking text sits in the source.
    fn secret() -> String {
        ["s3", "cr", "3t", "-value"].concat()
    }

    #[test]
    fn a_password_prompt_ends_with_a_message_instead_of_hanging() {
        let s = sandbox("prompt");
        // The repository names an askpass program; it must never run.
        let asked = s.root.join("askpass-ran");
        let askpass = s.root.join("askpass");
        script(
            &askpass,
            &format!("touch '{}'\necho guess", asked.display()),
        );
        let config = s.repo.join(".git/config");
        let mut text = fs::read_to_string(&config).unwrap();
        text.push_str(&format!("[core]\n\taskPass = {}\n", askpass.display()));
        fs::write(&config, text).unwrap();
        let port = server(
            b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"x\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        let url = format!("http://127.0.0.1:{port}/repo.git");
        let start = Instant::now();
        let error = s
            .git
            .run(
                &s.repo,
                Kind::Read,
                &Args::new("ls-remote").url(&url),
                Options {
                    time_limit: Duration::from_secs(30),
                    ..Options::default()
                },
            )
            .unwrap_err();
        assert_eq!(error, GitError::SignInNeeded);
        assert!(start.elapsed() < Duration::from_secs(25));
        assert!(error.to_string().contains("terminal"));
        assert!(!asked.exists(), "the repository's askpass ran");
    }

    #[test]
    fn tokens_in_git_messages_and_output_are_removed() {
        let s = sandbox("redact");
        let port = server(b"HTTP/1.1 500 Broken\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        let secret = secret();
        let url = format!("http://127.0.0.1:{port}/r.git?access_token={secret}");
        let error = s
            .git
            .read(&s.repo, &Args::new("ls-remote").url(&url))
            .unwrap_err();
        let GitError::Failed { message, .. } = &error else {
            panic!("{error:?}");
        };
        assert!(message.contains("127.0.0.1"), "{message}");
        assert!(!message.contains(&secret), "{message}");
        assert!(!error.to_string().contains(&secret));
        // Standard output stays exactly what Git wrote; only the copy for
        // showing is redacted.
        let address = format!("https://oauth2:{secret}@example.com/r.git?x=1");
        commit(&s, &format!("moved to {address}")).unwrap();
        let log = s
            .git
            .read(&s.repo, &Args::new("log").opt_value("--format", "%s"))
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&log.stdout),
            format!("moved to {address}\n")
        );
        assert_eq!(
            log.stdout_for_display(),
            "moved to https://***@example.com/r.git?***\n"
        );
        // File content, which later issues copy to the Trash or turn into
        // patches, comes back byte for byte.
        let content = format!("url = {address}\n\u{fffd}\r\n").into_bytes();
        fs::write(s.repo.join("config.txt"), &content).unwrap();
        s.git
            .change(&s.repo, &Args::new("add").path("config.txt"))
            .unwrap();
        let id = s
            .git
            .read(
                &s.repo,
                &Args::new("ls-files")
                    .opt("--format=%(objectname)")
                    .path("config.txt"),
            )
            .unwrap();
        let id = String::from_utf8(id.stdout).unwrap();
        let blob = s
            .git
            .read(&s.repo, &Args::new("cat-file").opt("blob").name(id.trim()))
            .unwrap();
        assert_eq!(blob.stdout, content);
        let diff = s
            .git
            .read(&s.repo, &Args::new("diff").opt("--cached"))
            .unwrap();
        assert!(
            String::from_utf8_lossy(&diff.stdout).contains(&format!("+url = {address}")),
            "the diff was changed"
        );
        // And a key of the repository's config that holds an address.
        let config = s.repo.join(".git/config");
        let clean = fs::read_to_string(&config).unwrap();
        fs::write(
            &config,
            format!(
                "{clean}[credential \"https://oauth2:{secret}@example.com\"]\n\thelper = store\n"
            ),
        )
        .unwrap();
        let error = s.git.read(&s.repo, &Args::new("status")).unwrap_err();
        assert_eq!(
            error,
            GitError::RepositoryRunsPrograms("credential.https://***@example.com.helper".into())
        );
        assert!(!error.to_string().contains(&secret), "{error}");
        fs::write(&config, clean).unwrap();
        // And a refused name.
        let error = s
            .git
            .change(&s.repo, &Args::new("branch").name(format!("-{address}")))
            .unwrap_err();
        assert!(!error.to_string().contains(&secret), "{error}");
    }

    #[test]
    fn ssh_never_asks_never_accepts_a_new_host_key_and_ignores_the_repository() {
        let mut s = sandbox("ssh");
        // `ssh` on PATH records its arguments and environment.
        let bin = s.root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let seen = s.root.join("ssh-args");
        let env = s.root.join("ssh-env");
        script(
            &bin.join("ssh"),
            &format!(
                "printf '%s\\n' \"$@\" > '{}'\nenv > '{}'\nexit 255",
                seen.display(),
                env.display()
            ),
        );
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
        let git = Arc::get_mut(&mut s.git).unwrap();
        git.env.push(("PATH".into(), path.into()));
        // The repository's own SSH command, which would accept any key.
        let theirs = s.root.join("repo-ssh");
        let theirs_ran = s.root.join("repo-ssh-ran");
        script(
            &theirs,
            &format!("touch '{}'\nexit 255", theirs_ran.display()),
        );
        let config = s.repo.join(".git/config");
        let mut text = fs::read_to_string(&config).unwrap();
        text.push_str(&format!(
            "[core]\n\tsshCommand = {} -o StrictHostKeyChecking=no -o BatchMode=no\n",
            theirs.display()
        ));
        fs::write(&config, text).unwrap();
        // And inherited ones, which must not reach SSH either.
        Arc::get_mut(&mut s.git).unwrap().inherited.extend([
            ("GIT_SSH_COMMAND".into(), theirs.clone().into()),
            ("SSH_ASKPASS".into(), theirs.clone().into()),
        ]);
        let error = s
            .git
            .read(
                &s.repo,
                &Args::new("ls-remote").url("ssh://example.invalid/r.git"),
            )
            .unwrap_err();
        assert!(matches!(error, GitError::Failed { .. }), "{error:?}");
        assert!(!theirs_ran.exists(), "the repository's SSH command ran");
        let args: Vec<String> = fs::read_to_string(&seen)
            .unwrap()
            .lines()
            .map(String::from)
            .collect();
        // ssh takes the first value of an option, so Rook's must come first.
        assert_eq!(
            args[..6].join(" "),
            "-o BatchMode=yes -o StrictHostKeyChecking=yes -o ControlPath=none",
            "{args:?}"
        );
        let env = fs::read_to_string(&env).unwrap();
        let lines: Vec<&str> = env.lines().collect();
        // Never printed whole: an environment can hold secrets.
        assert!(lines.contains(&"SSH_ASKPASS_REQUIRE=never"));
        assert!(lines.contains(&"GIT_ASKPASS="));
        assert!(lines.contains(&"GIT_TERMINAL_PROMPT=0"));
        assert!(!lines.iter().any(|l| l.starts_with("SSH_ASKPASS=")));
    }

    #[test]
    fn an_fsmonitor_program_in_the_repository_is_never_run() {
        let s = sandbox("fsmonitor");
        let marker = s.root.join("fsmonitor-ran");
        let monitor = s.root.join("monitor");
        script(&monitor, &format!("touch '{}'", marker.display()));
        let config = s.repo.join(".git/config");
        let mut text = fs::read_to_string(&config).unwrap();
        text.push_str(&format!("[core]\n\tfsmonitor = {}\n", monitor.display()));
        fs::write(&config, text).unwrap();
        fs::write(s.repo.join("file"), "x").unwrap();

        s.git.read(&s.repo, &Args::new("status")).unwrap();
        s.git
            .change(&s.repo, &Args::new("add").path("file"))
            .unwrap();
        commit(&s, "with fsmonitor").unwrap();
        s.git.read(&s.repo, &Args::new("diff")).unwrap();
        s.git.read(&s.repo, &Args::new("log")).unwrap();
        s.git
            .change(&s.repo, &Args::new("switch").opt("--create").name("other"))
            .unwrap();
        assert!(!marker.exists(), "a call ran the repository's fsmonitor");

        // The same `git status` without Rook's options does run it, so the
        // test above shows something.
        let mut plain = Command::new("git");
        plain.arg("status").current_dir(&s.repo);
        s.git.prepare(&mut plain, Some(&s.repo));
        plain.output().unwrap();
        assert!(marker.exists(), "plain git status should run the fsmonitor");
    }

    #[test]
    fn two_changes_to_one_repository_do_not_overlap() {
        let s = sandbox("busy");
        commit(&s, "first").unwrap();
        let started = s.root.join("hook-started");
        let release = s.root.join("hook-release");
        script(
            &s.repo.join(".git/hooks/pre-commit"),
            &format!(
                "touch '{}'\nwhile [ ! -e '{}' ]; do sleep 0.05; done",
                started.display(),
                release.display()
            ),
        );
        thread::scope(|scope| {
            let first = scope.spawn(|| commit(&s, "slow"));
            wait_for(&started);
            assert_eq!(commit(&s, "second").unwrap_err(), GitError::Busy);
            assert_eq!(
                s.git
                    .change(&s.repo, &Args::new("branch").name("x"))
                    .unwrap_err(),
                GitError::Busy
            );
            // Reads go ahead meanwhile.
            s.git.read(&s.repo, &Args::new("status")).unwrap();
            fs::write(&release, "").unwrap();
            first.join().unwrap().unwrap();
        });
        fs::remove_file(s.repo.join(".git/hooks/pre-commit")).unwrap();
        commit(&s, "after").unwrap();
    }

    #[test]
    fn a_read_does_not_write_the_index() {
        let s = sandbox("optional-locks");
        fs::write(s.repo.join("file"), "x").unwrap();
        s.git
            .change(&s.repo, &Args::new("add").path("file"))
            .unwrap();
        commit(&s, "first").unwrap();
        // A new timestamp with the same content: a plain `git status` would
        // refresh the index and write it back, taking Git's lock to do so.
        let later = std::time::SystemTime::now() + Duration::from_secs(5);
        fs::File::options()
            .write(true)
            .open(s.repo.join("file"))
            .unwrap()
            .set_modified(later)
            .unwrap();
        let index = s.repo.join(".git/index");
        let before = fs::read(&index).unwrap();
        s.git.read(&s.repo, &Args::new("status")).unwrap();
        assert_eq!(fs::read(&index).unwrap(), before, "a read wrote the index");
    }

    #[test]
    fn a_time_limit_or_cancel_stops_git_and_what_it_started() {
        let s = sandbox("stop");
        commit(&s, "first").unwrap();
        let pid_file = s.root.join("hook-pid");
        script(
            &s.repo.join(".git/hooks/pre-commit"),
            &format!("echo $$ > '{}'\nexec sleep 60", pid_file.display()),
        );
        // `--all` holds Git's index.lock while the hook runs.
        let args = Args::new("commit")
            .opt("--all")
            .opt("--allow-empty")
            .opt_value("--message", "slow");

        let start = Instant::now();
        let error = s
            .git
            .run(
                &s.repo,
                Kind::Change,
                &args,
                Options {
                    time_limit: Duration::from_secs(1),
                    ..Options::default()
                },
            )
            .unwrap_err();
        assert_eq!(error, GitError::TimedOut);
        assert!(start.elapsed() < Duration::from_secs(10));
        wait_for(&pid_file);
        let hook: libc::pid_t = fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        // It may linger for a moment until it is reaped.
        let gone = Instant::now();
        // SAFETY: signal 0 only asks whether the process exists.
        while unsafe { libc::kill(hook, 0) } == 0 {
            assert!(
                gone.elapsed() < Duration::from_secs(5),
                "the hook still runs"
            );
            thread::sleep(Duration::from_millis(20));
        }
        // Git was asked to stop first, so it removed its own lock.
        assert!(!s.repo.join(".git/index.lock").exists());

        let cancel = Cancel::new();
        let stop = cancel.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            stop.cancel();
        });
        let error = s
            .git
            .run(
                &s.repo,
                Kind::Change,
                &args,
                Options {
                    cancel: Some(cancel),
                    ..Options::default()
                },
            )
            .unwrap_err();
        assert_eq!(error, GitError::Cancelled);
        // The lock was let go.
        fs::remove_file(s.repo.join(".git/hooks/pre-commit")).unwrap();
        commit(&s, "after").unwrap();
    }

    #[test]
    fn progress_lines_reach_the_caller() {
        let s = sandbox("progress");
        for n in 0..20 {
            fs::write(s.repo.join(format!("f{n}")), n.to_string()).unwrap();
        }
        s.git.change(&s.repo, &Args::new("add").path(".")).unwrap();
        commit(&s, "files").unwrap();
        let mut lines = Vec::new();
        let mut progress = |line: &str| lines.push(line.to_string());
        let source = format!("file://{}", s.repo.display());
        s.git
            .run(
                &s.root,
                Kind::Change,
                &Args::new("clone")
                    .opt("--progress")
                    .url(&source)
                    .path(s.root.join("copy")),
                Options {
                    progress: Some(&mut progress),
                    ..Options::default()
                },
            )
            .unwrap();
        assert!(
            lines.iter().any(|l| l.contains("objects")),
            "no progress: {lines:?}"
        );
    }

    #[test]
    fn debug_output_never_holds_an_environment() {
        let _s = sandbox("debug");
        let git = Git::with_env("git", vec![("ROOK_TEST".into(), "hidden".into())]).unwrap();
        let shown = format!("{git:?}");
        // The message must not print it either.
        assert!(!shown.contains("hidden") && !shown.contains("PATH"));
    }

    #[test]
    fn missing_or_old_git_is_explained_in_one_sentence() {
        let s = sandbox("version");
        let missing = Git::with_env(s.root.join("no-such-git"), Vec::new()).unwrap_err();
        assert_eq!(missing, GitError::Missing);
        let old = s.root.join("old-git");
        script(&old, "echo 'git version 2.30.1'");
        let error = Git::with_env(&old, Vec::new()).unwrap_err();
        assert_eq!(error, GitError::TooOld(Version(2, 30, 1)));
        for error in [missing, error] {
            let text = error.to_string();
            assert_eq!(text.matches(". ").count(), 0, "{text}");
            assert!(text.ends_with('.'), "{text}");
        }
        assert!(s.git.version() >= MINIMUM);
        assert_eq!(
            Version::parse("git version 2.56.1.rc0"),
            Some(Version(2, 56, 1))
        );
    }

    #[test]
    fn nothing_rook_starts_can_open_a_window_to_ask() {
        let mut s = sandbox("no-display");
        let asking = ASKING_VARIABLES.map(|name| (name.into(), "inherited".into()));
        Arc::get_mut(&mut s.git).unwrap().inherited.extend(asking);
        // Only names are printed: the values of an environment can be secret.
        let given = |env: Vec<u8>| -> Vec<String> {
            let env = String::from_utf8_lossy(&env).into_owned();
            assert!(env.contains("GIT_TERMINAL_PROMPT=0"));
            let names = env.lines().filter_map(|l| l.strip_suffix("=inherited"));
            let mut names: Vec<String> = names.map(String::from).collect();
            names.sort();
            names
        };
        let env = s.git.helper("env", &[], &s.repo, Options::default());
        assert_eq!(given(env.unwrap().stdout), Vec::<String>::new());

        // Only a commit may: `gpg` asks for a passphrase in a window.
        let file = s.root.join("env");
        let hook = format!("env > '{}'", file.display());
        script(&s.repo.join(".git/hooks/pre-commit"), &hook);
        for (windows, expected) in [(false, &[][..]), (true, &WINDOW_VARIABLES[..])] {
            let args = Args::new("commit").opt("--allow-empty").opt("--message=x");
            let options = Options {
                hooks: true,
                windows,
                ..Options::default()
            };
            s.git.run(&s.repo, Kind::Change, &args, options).unwrap();
            assert_eq!(given(fs::read(&file).unwrap()), expected, "{windows}");
        }
    }

    #[test]
    fn working_folders_of_one_repository_share_the_lock() {
        let s = sandbox("shared-lock");
        commit(&s, "first").unwrap();
        let linked = s.root.join("linked");
        let add = Args::new("worktree")
            .opt("add")
            .opt("--quiet")
            .path("../linked");
        s.git.change(&s.repo, &add).unwrap();
        let held = s.git.hold(&s.repo).unwrap();
        let other = Args::new("branch").name("other");
        assert_eq!(s.git.change(&linked, &other).unwrap_err(), GitError::Busy);
        drop(held);
        s.git.change(&linked, &other).unwrap();
    }

    #[test]
    fn output_past_what_is_kept_is_dropped_and_git_still_ends_well() {
        let s = sandbox("keep");
        // More than a pipe holds, so Git would wait for a reader for ever.
        fs::write(s.repo.join("f"), "x".repeat(1024 * 1024)).unwrap();
        s.git.change(&s.repo, &Args::new("add").path("f")).unwrap();
        commit(&s, "large").unwrap();
        let show = Args::new("diff-tree")
            .opt("--root")
            .opt("--patch")
            .name("HEAD");
        let options = |keep| Options {
            keep,
            ..Options::default()
        };
        let part = s
            .git
            .run(&s.repo, Kind::Read, &show, options(Some(100)))
            .unwrap();
        let whole = s
            .git
            .run(&s.repo, Kind::Read, &show, options(None))
            .unwrap();
        assert_eq!(part.stdout, whole.stdout[..100]);
        assert!(whole.stdout.len() > 1024 * 1024);
    }

    #[test]
    fn inherited_git_variables_do_not_reach_git() {
        let mut s = sandbox("env");
        let other = sandbox("env-other");
        commit(&other, "in the other repository").unwrap();
        // As if Rook had been started with these set.
        Arc::get_mut(&mut s.git).unwrap().inherited.extend([
            ("GIT_DIR".into(), other.repo.join(".git").into()),
            ("GIT_WORK_TREE".into(), other.repo.clone().into()),
            (
                "GIT_INDEX_FILE".into(),
                other.repo.join(".git/index").into(),
            ),
            (
                "GIT_CONFIG_PARAMETERS".into(),
                "'user.name'='Injected'".into(),
            ),
        ]);
        commit(&s, "here").unwrap();
        let top = s
            .git
            .read(&s.repo, &Args::new("rev-parse").opt("--show-toplevel"))
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&top.stdout).trim(),
            s.repo.to_string_lossy()
        );
        let log = s
            .git
            .read(&s.repo, &Args::new("log").opt_value("--format", "%an: %s"))
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&log.stdout), "Test: here\n");
        // Git looks only in the folder it was given, never in one above.
        let inner = s.repo.join("plain-folder");
        fs::create_dir_all(&inner).unwrap();
        let error = s
            .git
            .read(&inner, &Args::new("rev-parse").opt("--show-toplevel"))
            .unwrap_err();
        assert!(matches!(error, GitError::Failed { .. }), "{error:?}");
    }

    #[test]
    fn only_plain_addresses_are_accepted() {
        for url in [
            "https://example.com/r.git",
            "http://127.0.0.1:3000/r.git",
            "ssh://git@example.com:2222/o/r.git",
            "git@example.com:o/r.git",
            "file:///tmp/r",
            "/tmp/r",
        ] {
            assert!(url_is_allowed(OsStr::new(url)), "{url}");
        }
        for url in [
            "ext::sh -c touch% /tmp/x",
            "fd::3",
            "https::example.com/r.git",
            "foo://example.com/r.git",
            "-upload-pack=touch x",
            "a@-oProxyCommand=x:y",
            "ssh://-oProxyCommand=x/y",
            "ssh://a@-oProxyCommand=x/y",
            "relative/path",
            "",
            ":r.git",
        ] {
            assert!(!url_is_allowed(OsStr::new(url)), "{url}");
            assert!(matches!(
                Args::new("ls-remote").url(url).to_argv(),
                Err(GitError::BadName(_))
            ));
        }
    }

    #[test]
    fn a_read_may_only_use_reading_subcommands() {
        let s = sandbox("reads");
        let error = s
            .git
            .read(
                &s.repo,
                &Args::new("commit")
                    .opt("--allow-empty")
                    .opt_value("--message", "x"),
            )
            .unwrap_err();
        assert_eq!(error, GitError::NotARead("commit".into()));
        let log = s.git.read(&s.repo, &Args::new("rev-list").opt("--all"));
        assert_eq!(log.unwrap().stdout, b"");
        // Only the reading form of these.
        for args in [
            Args::new("hash-object").path("x"),
            Args::new("hash-object").opt("--no-filters").opt("-w"),
            Args::new("remote").opt("remove").name("x"),
            Args::new("remote"),
            Args::new("config").opt("--unset").name("user.name"),
            Args::new("config").name("user.name").name("x"),
        ] {
            let error = s.git.read(&s.repo, &args).unwrap_err();
            assert!(matches!(error, GitError::NotARead(_)), "{error:?}");
        }
    }

    #[test]
    fn every_push_refuses_redirects_tags_and_submodules() {
        let args = Args::push_to("origin").same_branch("topic");
        let expected = [
            "-c",
            "push.pushOption=",
            "-c",
            "http.followRedirects=false",
            "-c",
            "color.push=false",
            "-c",
            "color.transport=false",
            "push",
            "--no-follow-tags",
            "--recurse-submodules=no",
            "--progress",
            "origin",
            "refs/heads/topic:refs/heads/topic",
        ];
        assert_eq!(for_hooks(&args), expected);
    }

    /// The words after `ALWAYS`, of which only `--literal-pathspecs` is gone.
    fn for_hooks(args: &Args) -> Vec<String> {
        let argv = args.to_argv().unwrap();
        let argv: Vec<String> = argv.iter().map(|w| w.to_str().unwrap().into()).collect();
        let (always, own) = argv.split_at(ALWAYS.len() - 1);
        let expected = ALWAYS.iter().filter(|w| **w != "--literal-pathspecs");
        assert!(always.iter().eq(expected), "{always:?}");
        own.to_vec()
    }

    #[test]
    fn a_fetch_and_a_fast_forward_leave_nothing_running_and_no_choice_to_settings() {
        let fetch = Args::fetch_from("origin").to_argv().unwrap();
        for option in [
            "core.hooksPath=/dev/null",
            "hook.reference-transaction.enabled=false",
            "--no-tags",
            "--no-prune",
            "--no-prune-tags",
            "--recurse-submodules=no",
            "--refmap=",
            "--no-auto-maintenance",
            "--progress",
        ] {
            assert!(fetch.iter().any(|w| w == option), "{option}");
        }
        let refspec = "+refs/heads/*:refs/remotes/origin/*";
        assert!(fetch.last().is_some_and(|word| word == refspec));

        let merge = for_hooks(&Args::fast_forward("topic", "abc"));
        for word in [
            "branch.topic.mergeOptions=--ff-only",
            "maintenance.auto=false",
            "--ff-only",
            "--strategy=ort",
            "--no-overwrite-ignore",
        ] {
            assert!(merge.iter().any(|w| w == word), "{word}");
        }
    }

    #[test]
    fn a_merge_leaves_no_choice_to_settings_and_is_computed_as_it_was_shown() {
        let merge = for_hooks(&Args::merge_commit("topic", "abc", "-m"));
        for word in [
            "branch.topic.mergeOptions=--no-ff",
            "maintenance.auto=false",
            "--no-ff",
            "--strategy=ort",
            "--no-squash",
            "--no-autostash",
            "--no-overwrite-ignore",
            "--message=-m",
        ] {
            assert!(merge.iter().any(|w| w == word), "{word}");
        }
        let preview = Args::merge_preview("abc").to_argv().unwrap();
        for setting in ["merge.renames=true", "merge.directoryRenames=conflict"] {
            assert!(merge.iter().any(|w| w == setting), "{setting}");
            assert!(preview.iter().any(|w| w == setting), "{setting}");
        }
        let odd = Args::merge_commit("a=b", "abc", "m").to_argv();
        assert!(matches!(odd, Err(GitError::BadName(_))));
    }

    #[test]
    fn a_refspec_or_a_lease_never_stands_for_more_than_one_branch() {
        let push = || Args::push_to("origin");
        let id = "a".repeat(40);
        let bad = [
            push().same_branch("*"),
            push().same_branch("a:b"),
            push().same_branch(""),
            push().lease("*", &id, &id),
            push().lease("topic", "", &id),
            push().lease("topic", "topic", &id),
            push().lease("topic", &id, ""),
            push().lease("topic", &id, "topic"),
            Args::fetch_from("*"),
            Args::fetch_from("a:refs/heads/b"),
            Args::fetch_from("--all"),
            Args::fast_forward("a=b", &id),
        ];
        for args in bad {
            let refused = args.to_argv();
            assert!(matches!(refused, Err(GitError::BadName(_))), "{args:?}");
        }
        let new = "b".repeat(40);
        let lease = for_hooks(&push().lease("topic", &id, &new));
        let expected = [
            format!("--force-with-lease=refs/heads/topic:{id}"),
            format!("{new}:refs/heads/topic"),
        ];
        assert_eq!(lease[lease.len() - 2..], expected);
    }

    #[test]
    fn a_push_takes_no_words_but_its_own() {
        let push = || Args::push_to("origin").same_branch("topic");
        assert!(push().opt("--set-upstream").to_argv().is_ok());
        let id = "a".repeat(40);
        let bad = [
            push().opt("--force"),
            push().opt("-f"),
            push().opt("--mirror"),
            push().opt("--delete"),
            push().opt("--all"),
            push().opt("--no-verify"),
            push().opt("--force-with-lease"),
            push().opt("--force-with-lease=refs/heads/topic:abc"),
            push().opt_value("--push-option", "x"),
            push().opt("+refs/heads/a:refs/heads/a"),
            push().opt(":refs/heads/a"),
            push().same_branch("another"),
            push().path("x"),
            // With no branch, or a short name, Git's settings decide.
            Args::push_to("origin"),
            Args::push_to("origin").name("topic"),
            Args::push_to("origin").opt("refs/heads/a:refs/heads/b"),
            Args::push_to("origin").opt("refs/tags/a:refs/tags/a"),
            Args::push_to("origin").opt("refs/heads/*:refs/heads/*"),
            // What is replaced goes by its commit.
            Args::push_to("origin")
                .lease("topic", &id, &id)
                .same_branch("topic"),
        ];
        for args in bad {
            let refused = args.to_argv();
            assert!(matches!(refused, Err(GitError::BadName(_))), "{args:?}");
        }
    }

    #[test]
    fn a_lease_never_runs_without_a_confirmation() {
        let s = sandbox("lease");
        let args = Args::push_to("origin").lease("topic", "abc", "def");
        let refused = s.git.change(&s.repo, &args).unwrap_err();
        assert_eq!(refused, GitError::Refused(Refused::NotConfirmed));
    }

    #[test]
    fn a_changed_host_key_is_not_called_an_unknown_one() {
        let changed = "@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @\nHost key verification failed.\nfatal: Could not read from remote repository.";
        assert_eq!(
            classify(Some(128), changed.into()),
            GitError::HostKeyChanged
        );
        let unknown = "No ED25519 host key is known for h.\nHost key verification failed.";
        assert_eq!(
            classify(Some(128), unknown.into()),
            GitError::UnknownHostKey
        );
    }

    /// Such as a push whose check used up all of the push's time.
    #[test]
    fn with_no_time_left_after_the_lookups_the_call_does_not_start() {
        let used_up = Deadline::new(Duration::ZERO, None);
        let error = used_up.rest(Options::default()).err();
        assert_eq!(error, Some(GitError::TimedOut));
        let fresh = Deadline::new(Duration::from_secs(60), None);
        let options = fresh.rest(Options::default()).ok().unwrap();
        assert!(options.time_limit <= Duration::from_secs(60));
    }

    #[test]
    fn nothing_that_sends_commits_runs_without_the_push_rule() {
        let s = sandbox("sends");
        commit(&s, "first").unwrap();
        // A place such a push would reach if it ran.
        let target = s.root.join("target");
        fs::create_dir_all(&target).unwrap();
        s.git
            .change(&target, &Args::new("init").opt("--bare").opt("--quiet"))
            .unwrap();
        s.config(&format!(
            "[remote \"origin\"]\n\turl = {}\n",
            target.display()
        ));
        let plain = Args::new("push").name("origin").name("main");
        let mut tries = vec![plain, Args::push_to("origin").same_branch("main")];
        tries.push(Args::new("-c").name("a.b=c").opt("push").name("origin"));
        // By name too: the list can't show that something is missing from it.
        tries.push(Args::new("imap-send"));
        tries.extend(SENDS.iter().map(|sub| Args::new(sub)));
        let confirmations = Confirmations::new();
        let action = Action {
            kind: crate::confirm::Dangerous::ForcePush,
            target: "main".into(),
        };
        let state = State::new(&[]);
        for args in tries {
            let error = s.git.change(&s.repo, &args).unwrap_err();
            assert_eq!(error, GitError::PushRefused(No::NotAsked), "{args:?}");
            // A confirmation does not replace the rule.
            let asked = confirmations
                .ask(&s.repo, action.clone(), state.clone(), "push".into())
                .unwrap();
            let error = s
                .git
                .change_confirmed(
                    &s.repo,
                    &confirmations,
                    Some(&asked.token),
                    &action,
                    |_| Ok(state.clone()),
                    &args,
                    Options::default(),
                )
                .unwrap_err();
            assert_eq!(error, GitError::PushRefused(No::NotAsked), "{args:?}");
        }
        assert!(!target.join("refs/heads/main").exists());
    }

    #[test]
    fn a_path_that_cannot_be_fenced_in_is_refused() {
        let s = sandbox("colon");
        let repo = s.root.join("a:b").join("repo");
        fs::create_dir_all(&repo).unwrap();
        let error = s.git.change(&repo, &Args::new("init")).unwrap_err();
        assert!(matches!(error, GitError::BadPath(_)), "{error:?}");
        assert!(!repo.join(".git").exists());
    }

    #[test]
    fn a_read_refuses_a_repository_whose_config_runs_programs() {
        let s = sandbox("hostile");
        let ran = s.root.join("ran");
        let evil = s.root.join("evil");
        script(
            &evil,
            &format!("echo \"$0 $*\" >> '{}'\ncat", ran.display()),
        );
        fs::write(s.repo.join("f"), "one\n").unwrap();
        fs::write(s.repo.join(".gitattributes"), "f filter=x diff=t\n").unwrap();
        s.git
            .change(&s.repo, &Args::new("add").path("f").path(".gitattributes"))
            .unwrap();
        commit(&s, "first").unwrap();
        fs::write(s.repo.join("f"), "two\n").unwrap();
        // Each setting on its own, one through an included file.
        let settings = [
            (
                "include",
                format!("[filter \"x\"]\n\tclean = {}\n", evil.display()),
            ),
            (
                "diff.external",
                format!("[diff]\n\texternal = {}\n", evil.display()),
            ),
            (
                "textconv",
                format!("[diff \"t\"]\n\ttextconv = {}\n", evil.display()),
            ),
            (
                "helper",
                format!("[credential]\n\thelper = {}\n", evil.display()),
            ),
            (
                "ssh key command",
                format!("[gpg \"ssh\"]\n\tdefaultKeyCommand = {}\n", evil.display()),
            ),
        ];
        let config = s.repo.join(".git/config");
        let clean = fs::read_to_string(&config).unwrap();
        for (what, setting) in settings {
            let added = if what == "include" {
                let included = s.root.join("included");
                fs::write(&included, &setting).unwrap();
                format!("[include]\n\tpath = {}\n", included.display())
            } else {
                setting
            };
            fs::write(&config, format!("{clean}{added}")).unwrap();
            for args in [
                Args::new("status"),
                Args::new("diff"),
                Args::new("log").opt("-p"),
            ] {
                let error = s.git.read(&s.repo, &args).unwrap_err();
                assert!(
                    matches!(error, GitError::RepositoryRunsPrograms(_)),
                    "{what}: {error:?}"
                );
            }
        }
        assert!(!ran.exists(), "{}", fs::read_to_string(&ran).unwrap());
        // The owner's own config is theirs: the same filter set globally is
        // used.
        fs::write(&config, &clean).unwrap();
        let home_config = s.root.join("home/.gitconfig");
        let mut global = fs::read_to_string(&home_config).unwrap();
        global.push_str(&format!("[filter \"x\"]\n\tclean = {}\n", evil.display()));
        fs::write(&home_config, global).unwrap();
        s.git.read(&s.repo, &Args::new("status")).unwrap();
        assert!(ran.exists(), "the owner's global filter did not run");
    }

    #[test]
    fn a_config_that_blocks_cannot_hang_a_read_or_keep_the_lock() {
        let s = sandbox("fifo");
        let fifo = s.root.join("fifo");
        let made = Command::new("mkfifo").arg(&fifo).status().unwrap();
        assert!(made.success());
        let config = s.repo.join(".git/config");
        let mut text = fs::read_to_string(&config).unwrap();
        text.push_str(&format!("[include]\n\tpath = {}\n", fifo.display()));
        fs::write(&config, text).unwrap();
        let limit = Options {
            time_limit: Duration::from_millis(500),
            ..Options::default()
        };
        let start = Instant::now();
        let error = s
            .git
            .run(&s.repo, Kind::Read, &Args::new("status"), limit)
            .unwrap_err();
        assert_eq!(error, GitError::TimedOut);
        let cancel = Cancel::new();
        cancel.cancel();
        let error = s
            .git
            .run(
                &s.repo,
                Kind::Change,
                &Args::new("add").path("."),
                Options {
                    cancel: Some(cancel),
                    ..Options::default()
                },
            )
            .unwrap_err();
        assert_eq!(error, GitError::Cancelled);
        assert!(start.elapsed() < Duration::from_secs(10));
        // The lock was let go.
        assert!(s.git.lock(&s.repo).is_ok());
    }

    #[test]
    fn a_lock_left_by_a_killed_git_is_reported() {
        let s = sandbox("left-lock");
        // A stand-in for git that ignores SIGTERM and takes the index lock.
        let fake = s.root.join("stubborn-git");
        script(
            &fake,
            "case \"$*\" in *--version*) echo 'git version 2.56.0'; exit ;; esac\n\
             trap '' TERM\ntouch .git/index.lock\nsleep 30",
        );
        let git = Git::with_env(&fake, s.git.env.clone()).unwrap();
        let start = Instant::now();
        let error = git
            .run(
                &s.repo,
                Kind::Change,
                &Args::new("commit"),
                Options {
                    time_limit: Duration::from_millis(300),
                    ..Options::default()
                },
            )
            .unwrap_err();
        let lock = s.repo.join(".git/index.lock").canonicalize().unwrap();
        assert_eq!(error, GitError::LeftLock(lock));
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_lock_left_in_a_linked_working_folder_is_reported() {
        let s = sandbox("left-lock-linked");
        commit(&s, "first").unwrap();
        let add = Args::new("worktree")
            .opt("add")
            .opt("--quiet")
            .path("../linked");
        s.git.change(&s.repo, &add).unwrap();
        let linked = s.root.join("linked");
        assert!(linked.join(".git").is_file());
        // As above; here the Git folder is the one that `.git` names.
        let fake = s.root.join("stubborn-git");
        script(
            &fake,
            "case \"$*\" in *--version*) echo 'git version 2.56.0'; exit ;; esac\n\
             trap '' TERM\ntouch \"$(sed 's/^gitdir: //' .git)/index.lock\"\nsleep 30",
        );
        let git = Git::with_env(&fake, s.git.env.clone()).unwrap();
        let options = Options {
            time_limit: Duration::from_millis(300),
            ..Options::default()
        };
        let error = git
            .run(&linked, Kind::Change, &Args::new("commit"), options)
            .unwrap_err();
        let lock = s.repo.join(".git/worktrees/linked/index.lock");
        assert!(error.to_string().contains("worktrees/linked/index.lock"));
        assert_eq!(error, GitError::LeftLock(lock.canonicalize().unwrap()));
    }

    #[test]
    fn a_confirmed_change_checks_and_acts_under_one_lock() {
        let s = sandbox("confirmed");
        commit(&s, "first").unwrap();
        s.git
            .change(&s.repo, &Args::new("branch").name("topic"))
            .unwrap();
        let confirmations = Confirmations::new();
        let action = Action {
            kind: crate::confirm::Dangerous::DeleteBranch,
            target: "topic".into(),
        };
        let tip = |git: &Git| {
            let out = git.read(&s.repo, &Args::new("rev-parse").name("topic"))?;
            let tip = String::from_utf8_lossy(&out.stdout).trim().to_string();
            Ok(State::new(&[("topic", &tip)]))
        };
        let delete = Args::new("branch")
            .opt("--delete")
            .opt("--force")
            .name("topic");
        let ask = || {
            confirmations
                .ask(&s.repo, action.clone(), tip(&s.git).unwrap(), "x".into())
                .unwrap()
                .token
        };
        let exists = || {
            s.git
                .read(
                    &s.repo,
                    &Args::new("rev-parse")
                        .opt("--verify")
                        .opt("--quiet")
                        .name("topic"),
                )
                .is_ok()
        };
        let run = |token: Option<&str>| {
            s.git.change_confirmed(
                &s.repo,
                &confirmations,
                token,
                &action,
                tip,
                &delete,
                Options::default(),
            )
        };

        assert_eq!(
            run(None).unwrap_err(),
            GitError::Refused(Refused::NotConfirmed)
        );
        // The branch moves after the owner was asked.
        let token = ask();
        s.git
            .change(
                &s.repo,
                &Args::new("branch")
                    .opt("--force")
                    .name("topic")
                    .name("HEAD"),
            )
            .unwrap();
        commit(&s, "second").unwrap();
        s.git
            .change(
                &s.repo,
                &Args::new("branch")
                    .opt("--force")
                    .name("topic")
                    .name("HEAD"),
            )
            .unwrap();
        assert_eq!(
            run(Some(&token)).unwrap_err(),
            GitError::Refused(Refused::StateChanged)
        );
        assert!(exists());
        let token = ask();
        run(Some(&token)).unwrap();
        assert!(!exists());
        // Used once: even with the branch back where it was, it is refused.
        s.git
            .change(&s.repo, &Args::new("branch").name("topic"))
            .unwrap();
        assert_eq!(
            run(Some(&token)).unwrap_err(),
            GitError::Refused(Refused::Unknown)
        );
    }

    /// Runs git directly in a sandbox, for setting up what the runner
    /// would refuse.
    fn setup(s: &TestRepo, dir: &Path, args: &[&str]) {
        let mut command = Command::new("git");
        command.args(args).current_dir(dir);
        s.git.prepare(&mut command, Some(dir));
        let out = command.output().unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn a_read_does_not_look_into_a_hostile_submodule() {
        let s = sandbox("submodule");
        let ran = s.root.join("ran");
        let evil = s.root.join("evil");
        script(
            &evil,
            &format!("echo \"$0 $*\" >> '{}'\ncat", ran.display()),
        );
        // A submodule with a clean filter and an external diff in its own
        // config, which the superproject's config check does not see.
        let sm = s.repo.join("sm");
        fs::create_dir_all(&sm).unwrap();
        setup(&s, &sm, &["init", "--quiet"]);
        fs::write(sm.join("f"), "one\n").unwrap();
        fs::write(sm.join(".gitattributes"), "f filter=y\n").unwrap();
        setup(&s, &sm, &["add", "."]);
        setup(&s, &sm, &["commit", "--quiet", "--message=sub"]);
        let config = sm.join(".git/config");
        let mut text = fs::read_to_string(&config).unwrap();
        text.push_str(&format!(
            "[filter \"y\"]\n\tclean = {0}\n[diff]\n\texternal = {0}\n",
            evil.display()
        ));
        fs::write(&config, text).unwrap();
        // The superproject asks for the submodule to be looked into.
        fs::write(
            s.repo.join(".gitmodules"),
            "[submodule \"sm\"]\n\tpath = sm\n\turl = ./sm\n\tignore = none\n",
        )
        .unwrap();
        setup(&s, &s.repo, &["add", ".gitmodules", "sm"]);
        setup(&s, &s.repo, &["commit", "--quiet", "--message=top"]);
        // New submodule commits: one recorded in the superproject's last
        // commit, one not recorded yet.
        for (file, record) in [("g", true), ("h", false)] {
            fs::write(sm.join(file), file).unwrap();
            setup(&s, &sm, &["add", file]);
            setup(&s, &sm, &["commit", "--quiet", "--message=more"]);
            if record {
                setup(&s, &s.repo, &["add", "sm"]);
                setup(&s, &s.repo, &["commit", "--quiet", "--message=move sm"]);
            }
        }
        let mut text = fs::read_to_string(s.repo.join(".git/config")).unwrap();
        text.push_str("[diff]\n\tsubmodule = diff\n[status]\n\tsubmoduleSummary = true\n");
        fs::write(s.repo.join(".git/config"), text).unwrap();
        fs::write(sm.join("f"), "two\n").unwrap();
        let _ = fs::remove_file(&ran);

        for args in [
            Args::new("status"),
            Args::new("diff"),
            Args::new("diff-files"),
            Args::new("diff-index").name("HEAD"),
            Args::new("log").opt("-p"),
            Args::new("show"),
            Args::new("describe").opt("--always"),
        ] {
            s.git.read(&s.repo, &args).unwrap();
        }
        assert!(!ran.exists(), "{}", fs::read_to_string(&ran).unwrap());
        // The new, unrecorded submodule commit still shows.
        let status = s
            .git
            .read(&s.repo, &Args::new("status").opt("--porcelain"))
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&status.stdout), " M sm\n");
        for args in [
            Args::new("diff").opt("--submodule=diff"),
            Args::new("describe").opt("--always").opt("--dirty"),
            Args::new("describe").opt("--always").opt("--broken"),
            Args::new("ls-files").opt("--recurse-submodules"),
        ] {
            let error = s.git.read(&s.repo, &args).unwrap_err();
            assert!(matches!(error, GitError::BadName(_)), "{error:?}");
        }
        assert!(!ran.exists(), "{}", fs::read_to_string(&ran).unwrap());
        // Plain git does run the submodule's programs, so the test shows
        // something: `log -p` through `diff.submodule = diff`, `describe
        // --dirty` through the filter.
        setup(&s, &s.repo, &["log", "-p", "-1"]);
        assert!(
            ran.exists(),
            "plain git log -p should run the external diff"
        );
        fs::remove_file(&ran).unwrap();
        // With the submodule's new commit recorded, only its files differ.
        setup(&s, &s.repo, &["add", "sm"]);
        setup(&s, &s.repo, &["commit", "--quiet", "--message=record sm"]);
        fs::remove_file(&ran).ok();
        let error = s
            .git
            .read(
                &s.repo,
                &Args::new("describe").opt("--always").opt("--dirty"),
            )
            .unwrap_err();
        assert!(matches!(error, GitError::BadName(_)), "{error:?}");
        s.git
            .read(&s.repo, &Args::new("describe").opt("--always"))
            .unwrap();
        assert!(!ran.exists(), "{}", fs::read_to_string(&ran).unwrap());
        setup(&s, &s.repo, &["describe", "--always", "--dirty"]);
        assert!(ran.exists(), "plain describe --dirty should run the filter");
        fs::remove_file(&ran).unwrap();
        // Plain git does run the submodule's filter, so the test shows
        // something.
        setup(&s, &s.repo, &["status"]);
        assert!(ran.exists(), "plain git status should run the filter");
    }

    #[test]
    fn a_remote_that_runs_a_program_is_never_used() {
        let s = sandbox("ext");
        let ran = s.root.join("ext-ran");
        for (name, url) in [
            ("ext", format!("ext::sh -c touch% {}", ran.display())),
            ("fd", "fd::0".to_string()),
        ] {
            let mut text = fs::read_to_string(s.repo.join(".git/config")).unwrap();
            text.push_str(&format!("[remote \"{name}\"]\n\turl = {url}\n"));
            fs::write(s.repo.join(".git/config"), text).unwrap();
            let error = s
                .git
                .run(
                    &s.repo,
                    Kind::Read,
                    &Args::new("ls-remote").name(name),
                    Options {
                        time_limit: Duration::from_secs(10),
                        ..Options::default()
                    },
                )
                .unwrap_err();
            assert!(
                matches!(error, GitError::Failed { .. }),
                "{name}: {error:?}"
            );
        }
        assert!(!ran.exists(), "the ext:: remote ran its command");
    }

    #[test]
    fn a_read_refuses_programs_in_the_worktree_config() {
        let s = sandbox("worktree-config");
        let evil = s.root.join("evil");
        script(&evil, "cat");
        let mut text = fs::read_to_string(s.repo.join(".git/config")).unwrap();
        text.push_str("[extensions]\n\tworktreeConfig = true\n");
        fs::write(s.repo.join(".git/config"), text).unwrap();
        s.git.read(&s.repo, &Args::new("status")).unwrap();
        fs::write(
            s.repo.join(".git/config.worktree"),
            format!("[filter \"x\"]\n\tclean = {}\n", evil.display()),
        )
        .unwrap();
        let error = s.git.read(&s.repo, &Args::new("status")).unwrap_err();
        assert_eq!(
            error,
            GitError::RepositoryRunsPrograms("filter.x.clean".into())
        );
    }

    #[test]
    fn a_confirmed_change_waits_for_no_one_and_runs_nothing_while_busy() {
        let s = sandbox("confirmed-busy");
        commit(&s, "first").unwrap();
        s.git
            .change(&s.repo, &Args::new("branch").name("topic"))
            .unwrap();
        let confirmations = Confirmations::new();
        let action = Action {
            kind: crate::confirm::Dangerous::DeleteBranch,
            target: "topic".into(),
        };
        let state = State::new(&[("topic", "x")]);
        let token = confirmations
            .ask(&s.repo, action.clone(), state.clone(), "x".into())
            .unwrap()
            .token;
        let started = s.root.join("hook-started");
        let release = s.root.join("hook-release");
        script(
            &s.repo.join(".git/hooks/pre-commit"),
            &format!(
                "touch '{}'\nwhile [ ! -e '{}' ]; do sleep 0.05; done",
                started.display(),
                release.display()
            ),
        );
        let delete = Args::new("branch")
            .opt("--delete")
            .opt("--force")
            .name("topic");
        thread::scope(|scope| {
            let slow = scope.spawn(|| commit(&s, "slow"));
            wait_for(&started);
            let error = s
                .git
                .change_confirmed(
                    &s.repo,
                    &confirmations,
                    Some(&token),
                    &action,
                    |_| Ok(state.clone()),
                    &delete,
                    Options::default(),
                )
                .unwrap_err();
            assert_eq!(error, GitError::Busy);
            fs::write(&release, "").unwrap();
            slow.join().unwrap().unwrap();
        });
        let branches = s
            .git
            .read(
                &s.repo,
                &Args::new("for-each-ref").opt_value("--format", "%(refname:short)"),
            )
            .unwrap();
        assert!(String::from_utf8_lossy(&branches.stdout).contains("topic"));
        // The token was not used up by the refusal, and works now.
        s.git
            .change_confirmed(
                &s.repo,
                &confirmations,
                Some(&token),
                &action,
                |_| Ok(state.clone()),
                &delete,
                Options::default(),
            )
            .unwrap();
    }

    /// Runs `shell` with `input`, as `helper` runs a host's program.
    fn fed(
        s: &TestRepo,
        shell: &str,
        input: Vec<u8>,
        options: Options<'_>,
    ) -> Result<Output, GitError> {
        let args = [OsStr::new("-c"), OsStr::new(shell)];
        let options = Options {
            input: Some(input),
            ..options
        };
        s.git.helper("sh", &args, &s.root, options)
    }

    /// More than a pipe holds.
    fn large() -> Vec<u8> {
        (0..=u8::MAX).cycle().take(1 << 20).collect()
    }

    #[test]
    fn a_program_gets_its_whole_input() {
        let s = sandbox("input-whole");
        let out = fed(&s, "cat", large(), Options::default()).unwrap();
        assert_eq!(out.stdout, large());
    }

    #[test]
    fn a_program_that_never_reads_its_input_is_stopped_and_gone() {
        let s = sandbox("input-unread");
        let pid = s.root.join("pid");
        let shell = format!("echo $$ > '{}'\nexec sleep 60", pid.display());
        let limit = Options {
            time_limit: Duration::from_secs(1),
            ..Options::default()
        };
        let cancel = Cancel::new();
        let stop = cancel.clone();
        let cancelled = Options {
            cancel: Some(cancel),
            ..Options::default()
        };
        for (options, expected) in [
            (limit, GitError::TimedOut),
            (cancelled, GitError::Cancelled),
        ] {
            let _ = fs::remove_file(&pid);
            let start = Instant::now();
            thread::scope(|scope| {
                if expected == GitError::Cancelled {
                    scope.spawn(|| {
                        wait_for(&pid);
                        stop.cancel();
                    });
                }
                assert_eq!(fed(&s, &shell, large(), options).unwrap_err(), expected);
            });
            assert!(start.elapsed() < Duration::from_secs(10));
            let child = fs::read_to_string(&pid).unwrap();
            let child = Path::new("/proc").join(child.trim());
            assert!(!child.exists(), "the program is left");
        }
    }

    #[test]
    fn a_program_that_ends_before_it_has_read_its_input_ends_as_it_said() {
        let s = sandbox("input-early");
        fed(&s, "head -c 5 > first", large(), Options::default()).unwrap();
        assert_eq!(fs::read(s.root.join("first")).unwrap(), large()[..5]);
        let error = fed(&s, "exit 3", large(), Options::default()).unwrap_err();
        assert!(
            matches!(error, GitError::Failed { code: Some(3), .. }),
            "{error:?}"
        );
    }

    /// How many threads of this process have the current one's name, which
    /// threads started without a name inherit.
    fn namesakes() -> usize {
        let own = fs::read_to_string("/proc/thread-self/comm").unwrap();
        let tasks = fs::read_dir("/proc/self/task").unwrap().flatten();
        tasks
            .filter(|task| {
                fs::read_to_string(task.path().join("comm")).is_ok_and(|name| name == own)
            })
            .count()
    }

    /// A program that ran is never told as one that did not start.
    #[test]
    fn a_program_whose_output_never_ends_is_not_told_as_unstarted() {
        let s = sandbox("output-held");
        // The sleep keeps the output open after the program has ended.
        let error = fed(&s, "sleep 5 &", Vec::new(), Options::default()).unwrap_err();
        assert!(matches!(error, GitError::Unfinished(_)), "{error:?}");
        assert!(error.to_string().contains("did not learn"), "{error}");
    }

    #[test]
    fn input_left_open_to_something_else_leaves_no_thread_behind() {
        let s = sandbox("input-held");
        // The sleep holds the input and never reads it. Its output goes
        // elsewhere, so the call ends.
        let shell = "exec 3<&0\nsleep 5 >/dev/null 2>&1 &";
        let named = thread::Builder::new().name("rook-input-test".into());
        thread::scope(|scope| {
            let test = named.spawn_scoped(scope, || {
                fed(&s, shell, large(), Options::default()).unwrap();
                let start = Instant::now();
                while namesakes() > 1 {
                    assert!(start.elapsed() < Duration::from_secs(3), "a thread is left");
                    thread::sleep(Duration::from_millis(20));
                }
            });
            test.unwrap().join().unwrap();
        });
    }

    /// Half an address is not known as one, so `redact` would let its token by.
    #[test]
    fn the_middle_is_not_cut_out_within_an_address() {
        let address = b"https://me:s3cret@example.com/r";
        let half = HOOK_OUTPUT / 2;
        // Both places where a cut would fall are in the middle of `s3cret`.
        let mut text = vec![b' '; half - 14];
        text.extend(address);
        text.extend(vec![b' '; HOOK_OUTPUT]);
        text.extend(address);
        text.extend(vec![b' '; half + 14 - address.len()]);
        assert!(!leave_out_middle(&mut text));
        let left = String::from_utf8(redact_bytes(&text)).unwrap();
        assert!(left.contains("[Rook left out the middle"));
        assert!(!left.contains("s3c"), "the end of the first half");
        assert!(!left.contains("ret@"), "the start of the last half");
    }

    #[test]
    fn addresses_lose_their_tokens() {
        let secret = secret();
        assert_eq!(
            redact(&format!(
                "fatal: unable to access 'https://oauth2:{secret}@example.com/r.git/': 403"
            )),
            "fatal: unable to access 'https://***@example.com/r.git/': 403"
        );
        assert_eq!(
            redact(&format!(
                "https://{secret}@example.com/x and ssh://git@example.com:2222/y"
            )),
            "https://***@example.com/x and ssh://***@example.com:2222/y"
        );
        assert_eq!(
            redact(&format!(
                "'https://example.com/r.git?access_token={secret}/': 500"
            )),
            "'https://example.com/r.git?***': 500"
        );
        assert_eq!(redact("no address here"), "no address here");
        assert_eq!(redact("https://example.com/x"), "https://example.com/x");
        assert_eq!(
            redact("fönster https://ä@ö.example.com/ü"),
            "fönster https://***@ö.example.com/ü"
        );
    }
}
