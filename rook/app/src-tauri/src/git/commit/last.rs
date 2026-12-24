//! The last commit of where the repository is: what the page shows of it, and
//! amend and undo, both only while no server that this PC knows of has it. The
//! rules are in docs/rook-git.md.

use std::ffi::OsStr;
use std::fmt;
use std::time::Duration;

use serde::{Serialize, Serializer};

use super::super::branch::Place;
use super::super::confirm::{Action, Confirmations, Dangerous, Question, State};
use super::super::index::PrivateIndex;
use super::super::merge::parents;
use super::super::read::{Name, Reader, failed, hex, text};
use super::super::run::{
    Args, GUARD_REFUSES, GitError, KNOWS_CONFIG_HOOKS, MovesOnly, Options, Version,
};
use super::super::status::Status;
use super::{
    COMMIT_LIMIT, CommitError, Committed, Making, Message, ToCommit, commit_args, commit_options,
    refused, run_commit, tree_of, written,
};

/// How many characters of a commit's ID name it in a question.
const SHORT_ID: usize = 10;

/// The last commit, as it is shown. Only `last_commit` makes one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LastCommit {
    pub commit: String,
    /// The branch it ends. None when the repository is on none.
    pub branch: Option<Name>,
    pub title: String,
    /// The message below the title.
    pub description: String,
    /// Why it can't be amended or undone. None when it can.
    pub off: Option<Off>,
    /// Why it can't be amended. Set whenever `off` is, and also where it may
    /// still be undone.
    pub amend_off: Option<Off>,
    /// How to get this commit back after an amend or an undo.
    pub way_back: String,
    #[serde(skip)]
    parents: Vec<String>,
    #[serde(skip)]
    is_signed: bool,
}

/// Why amend, or undo too, is not offered. The page gets it in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Off {
    /// What stands in the way of any commit: something is half finished, in
    /// conflict, or could not be read.
    Now(CommitError),
    Merge,
    First,
    /// A remote-tracking branch that has it.
    Pushed(String),
    /// Amend only: this Git can't be told what it may replace.
    OldGit(Version),
    /// Amend only: Git did not run the guard when it was tried.
    Unguarded,
}

impl fmt::Display for Off {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Off::Now(why) => write!(f, "{why}"),
            Off::Merge => f.write_str(
                "The last commit is a merge: it joins two lines of work. Rook does not rewrite or undo a merge.",
            ),
            Off::First => f.write_str(
                "The last commit is the first one here, so there is none before it to go back to. Rook leaves it as it is.",
            ),
            Off::Pushed(branch) => write!(
                f,
                "{branch} has the last commit, so it is on a server, or came from one. Rook leaves it as it is: changed here and unchanged there, the two histories would no longer fit. To change something, make a new commit."
            ),
            Off::OldGit(version) => write!(
                f,
                "Amending needs Git 2.54 or newer, and this is Git {version}: an older one can't be told to replace only the commit you saw. Update Git, or amend in a terminal."
            ),
            Off::Unguarded => f.write_str(
                "To amend, Rook has Git run a check of its own that lets only the commit you saw be replaced, and Git did not run it here. A setting that switches reference-transaction hooks off does this (hook.reference-transaction.enabled), and so can a script that stands in for git. Rook does not amend without the check, and does not switch those hooks back on: amend in a terminal.",
            ),
        }
    }
}

impl Serialize for Off {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// An amend as the page showed it and the owner typed it.
pub struct Amend<'a> {
    pub seen: &'a LastCommit,
    /// What was staged then, which goes into the commit.
    pub staged: &'a ToCommit,
    pub message: &'a Message,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LastError {
    /// The branch, its last commit or what is staged is not what was shown.
    Stale,
    Off(Off),
    /// The amended commit would change nothing.
    Empties,
    Commit(CommitError),
    Git(GitError),
}

impl fmt::Display for LastError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LastError::Stale => f.write_str(
                "The branch, its last commit or what is staged has changed since it was shown, so nothing was done: look at it again.",
            ),
            LastError::Off(why) => write!(f, "{why}"),
            LastError::Empties => f.write_str(
                "What is staged takes back all that the last commit changed, so amending would leave an empty commit. Use Undo instead, or unstage it.",
            ),
            // In an amend's own words: a commit's say to commit again, which
            // here would make a second commit.
            LastError::Commit(CommitError::NotSigned(output)) => write!(
                f,
                "The commit was not amended, and the old commit is as it was: the new one has to be signed, and signing did not work. Your new message is kept. To test your key, run git commit-tree -S -m test \"HEAD^{{tree}}\" in a terminal: it signs a throwaway commit that is on no branch (an SSH key with a passphrase also has to be added with ssh-add). Once that prints an ID and no error, press Amend commit again.\n{output}"
            ),
            LastError::Commit(CommitError::Failed(output)) => write!(
                f,
                "The commit was not amended: a hook or Git stopped it, and the old commit is as it was. Your new message is kept. Fix what is said below, stage it, and press Amend commit again.\n{output}"
            ),
            LastError::Commit(e) => write!(f, "{e}"),
            LastError::Git(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for LastError {}

impl From<CommitError> for LastError {
    fn from(e: CommitError) -> LastError {
        LastError::Commit(e)
    }
}

impl From<GitError> for LastError {
    fn from(e: GitError) -> LastError {
        LastError::Git(e)
    }
}

/// The last commit, with why it can't be changed if so. None before the first
/// one. `status` and `to_commit` are what `commit::look` has just read.
pub fn last_commit(
    reader: &Reader<'_>,
    status: &Status,
    to_commit: &Result<ToCommit, CommitError>,
) -> Result<Option<LastCommit>, GitError> {
    let Some(commit) = status.commit.clone() else {
        return Ok(None);
    };
    // As it is stored: `refs/replace` could show another message or parents.
    let args = Args::new("cat-file").opt("commit").name(&commit);
    let raw = reader.stored().read(&args)?;
    let parents = parents(reader, &commit)?;
    let mut last = read_commit(commit, status.branch.clone(), parents, &raw);
    last.off = match in_the_way(status, to_commit) {
        Some(why) => Some(Off::Now(why)),
        // Unread, the remote branches may hold it, and the view still works.
        None => by_history(reader, &last).unwrap_or_else(|e| Some(Off::Now(e.into()))),
    };
    let version = reader.git.version();
    last.amend_off = last.off.clone().or_else(|| amend_only(version, to_commit));
    Ok(Some(last))
}

/// Why amend is off where undo is not: an old Git, or what stops any commit.
fn amend_only(version: Version, to_commit: &Result<ToCommit, CommitError>) -> Option<Off> {
    if version < KNOWS_CONFIG_HOOKS {
        return Some(Off::OldGit(version));
    }
    to_commit.as_ref().err().map(|why| Off::Now(why.clone()))
}

/// A commit as `cat-file` prints it: headers, an empty line, the message.
fn read_commit(
    commit: String,
    branch: Option<Name>,
    parents: Vec<String>,
    raw: &[u8],
) -> LastCommit {
    let raw = String::from_utf8_lossy(raw);
    let (headers, message) = raw.split_once("\n\n").unwrap_or((raw.as_ref(), ""));
    let mut lines = message.lines().skip_while(|line| line.trim().is_empty());
    let title = lines.next().unwrap_or_default().trim_end().to_string();
    let rest: Vec<&str> = lines.skip_while(|line| line.trim().is_empty()).collect();
    LastCommit {
        way_back: way_back(branch.as_ref(), &commit),
        commit,
        branch,
        title,
        description: rest.join("\n").trim_end().to_string(),
        off: None,
        amend_off: None,
        parents,
        is_signed: headers.lines().any(|line| line.starts_with("gpgsig")),
    }
}

/// Both questions end with this, and the page shows it again afterwards.
fn way_back(branch: Option<&Name>, commit: &str) -> String {
    let checked_out = branch.map_or_else(|| "no branch".into(), Name::shown);
    format!(
        "To get the old commit back, run this in a terminal with {checked_out} checked out, before you commit again:\ngit reset --soft {commit}"
    )
}

/// As for a commit, but a bisect is refused too: history is not rewritten
/// during one.
fn in_the_way(status: &Status, to_commit: &Result<ToCommit, CommitError>) -> Option<CommitError> {
    if let Some(operation) = status.operation {
        return Some(CommitError::Unfinished(operation));
    }
    match to_commit {
        // Undo needs no identity, and an amend asks for it itself.
        Ok(_) | Err(CommitError::NoIdentity) => None,
        Err(why) => Some(why.clone()),
    }
}

fn by_history(reader: &Reader<'_>, last: &LastCommit) -> Result<Option<Off>, GitError> {
    match last.parents.len() {
        0 => Ok(Some(Off::First)),
        1 => Ok(held_by_server(reader, &last.commit)?.map(Off::Pushed)),
        _ => Ok(Some(Off::Merge)),
    }
}

/// A remote-tracking branch of any remote that holds the commit. Such a branch
/// is this PC's note of what a server has.
/// The guard asks the same again: `unpushed` in `run.rs`'s `MOVES_ONLY`.
fn held_by_server(reader: &Reader<'_>, commit: &str) -> Result<Option<String>, GitError> {
    let args = Args::new("for-each-ref")
        // Not `origin/HEAD`, which only points at another one.
        .opt_value(
            "--format",
            "%(if)%(symref)%(then)%(else)%(refname:short)%(end)",
        )
        .opt_value("--contains", commit)
        .opt("refs/remotes");
    let answer = reader.stored().read(&args)?;
    let answer = String::from_utf8_lossy(&answer);
    let first = answer.lines().find(|line| !line.is_empty());
    Ok(first.map(String::from))
}

/// The ref that the commit ends: the branch in full, or `HEAD`.
fn reference(last: &LastCommit) -> Name {
    match &last.branch {
        Some(branch) => Place::Local(branch.clone()).whole(),
        None => Place::Current.whole(),
    }
}

fn action(kind: Dangerous, last: &LastCommit) -> Action {
    // In hex, since two names can look the same.
    Action {
        kind,
        target: hex(reference(last).bytes()),
    }
}

fn amend_state(last: &LastCommit, staged: &ToCommit, message: &str) -> State {
    State::new(&[
        ("commit", &last.commit),
        ("staged", &staged.staged),
        ("message", message),
    ])
}

fn undo_state(last: &LastCommit) -> State {
    State::new(&[("commit", &last.commit)])
}

/// What `commit::look` reads, with the last commit in it.
struct Now {
    last: LastCommit,
    status: Status,
    to_commit: Result<ToCommit, CommitError>,
}

/// Reads it all again. Refuses unless the last commit is the one that was shown,
/// on the same branch, and may still be undone.
fn check_unchanged(reader: &Reader<'_>, seen: &LastCommit) -> Result<Now, LastError> {
    let (status, to_commit) = super::look(reader)?;
    let last = last_commit(reader, &status, &to_commit)?;
    let last = last.filter(|last| last.commit == seen.commit && last.branch == seen.branch);
    let last = last.ok_or(LastError::Stale)?;
    if let Some(why) = &last.off {
        return Err(LastError::Off(why.clone()));
    }
    Ok(Now {
        last,
        status,
        to_commit,
    })
}

/// The same for an amend: what is staged must be what was shown, too.
fn check_amendable(reader: &Reader<'_>, amend: &Amend<'_>) -> Result<LastCommit, LastError> {
    let Now {
        last, to_commit, ..
    } = check_unchanged(reader, amend.seen)?;
    if let Some(why) = &last.amend_off {
        return Err(LastError::Off(why.clone()));
    }
    // `amend_off` says why there is none to commit, so that was answered above.
    if to_commit.ok().as_ref() != Some(amend.staged) {
        return Err(LastError::Stale);
    }
    Ok(last)
}

/// How a question names the commit and where it is.
fn named(last: &LastCommit) -> String {
    let short = last.commit.get(..SHORT_ID).unwrap_or(&last.commit);
    let place = match &last.branch {
        Some(branch) => format!("on {}", branch.shown()),
        None => "on no branch".into(),
    };
    format!("the commit “{}” ({short}) {place}", last.title)
}

fn ask(
    reader: &Reader<'_>,
    confirmations: &Confirmations,
    action: Action,
    state: State,
    description: String,
) -> Result<Question, LastError> {
    let asked = confirmations.ask(reader.path, action, state, description);
    Ok(asked.map_err(|e| failed(format!("Rook could not make a confirmation: {e}")))?)
}

/// What the owner is asked before `amend`.
pub fn ask_to_amend(
    reader: &Reader<'_>,
    confirmations: &Confirmations,
    amend: &Amend<'_>,
) -> Result<Question, LastError> {
    let message = written(amend.message)?;
    let last = check_amendable(reader, amend)?;
    let title = amend.message.title.trim_end();
    let titled = match title == last.title {
        true => String::new(),
        false => format!(", titled “{title}”"),
    };
    let adds = match amend.staged.files {
        0 => "Nothing is staged, so only what you changed in the message goes in.",
        _ => "What is staged is added to it.",
    };
    let description = format!(
        "Replace {} with a new one{titled}.\n{adds} It keeps who wrote it, and when.\n{}",
        named(&last),
        last.way_back,
    );
    let state = amend_state(&last, amend.staged, &message);
    let action = action(Dangerous::Amend, &last);
    ask(reader, confirmations, action, state, description)
}

/// What the owner is asked before `undo`.
pub fn ask_to_undo(
    reader: &Reader<'_>,
    confirmations: &Confirmations,
    seen: &LastCommit,
) -> Result<Question, LastError> {
    let Now { last, status, .. } = check_unchanged(reader, seen)?;
    let has_staged = status.changes.iter().any(|change| change.staged.is_some());
    // How the sentence about what stays staged ends.
    let kept = match has_staged {
        true => {
            ", and so does what you staged after it. If a file is in both, your newer staged version is kept."
        }
        false => ".",
    };
    let description = format!(
        "Undo {}, and go back to the commit before it.\nYour files stay as they are, and what the commit changed stays staged{kept}\n{}",
        named(&last),
        last.way_back,
    );
    let action = action(Dangerous::UndoCommit, &last);
    ask(
        reader,
        confirmations,
        action,
        undo_state(&last),
        description,
    )
}

/// Replaces the last commit, or refuses. Hooks and signing run as for any
/// commit, and when one fails, the old commit and the index stay as they were.
pub fn amend(
    reader: &Reader<'_>,
    confirmations: &Confirmations,
    token: Option<&str>,
    amend: &Amend<'_>,
) -> Result<Committed, LastError> {
    amend_within(COMMIT_LIMIT, reader, confirmations, token, amend)
}

fn amend_within(
    time_limit: Duration,
    reader: &Reader<'_>,
    confirmations: &Confirmations,
    token: Option<&str>,
    amend: &Amend<'_>,
) -> Result<Committed, LastError> {
    let message = written(amend.message)?;
    // From here to `keep`, no other Git can stage, commit or switch.
    let index = PrivateIndex::take(reader)?;
    let last = check_amendable(reader, amend)?;
    let action = action(Dangerous::Amend, &last);
    let state = amend_state(&last, amend.staged, &message);
    confirmations
        .check(token, reader.path, &action, &state)
        .map_err(GitError::Refused)?;
    // Nothing stands in the way, so there is just one.
    let parent = last.parents[0].clone();
    let staged_tree = index.change(&Args::new("write-tree"))?;
    if amend.staged.files > 0
        && tree_of(&reader.stored(), &parent)? == text(staged_tree.trim_ascii_end())?
    {
        return Err(LastError::Empties);
    }

    let mut args = commit_args(&index, &message)?.opt("--amend");
    // Signed stays signed, also where no setting signs every commit.
    if last.is_signed {
        args = args.opt("--gpg-sign");
    }
    prove_the_guard(reader, &index, &last, time_limit)?;
    let options = guarded(reader, time_limit, &last, last.commit.clone());
    let making = Making {
        is_merge: false,
        is_amend: true,
        after: parent,
        must_sign: last.is_signed,
    };
    run_commit(reader, index, &args, options, &making).map_err(|e| why_failed(reader, &last, e))
}

/// How an amend's calls run: the guard lets the commit's ref move only from
/// `from`.
fn guarded<'a>(
    reader: &Reader<'_>,
    time_limit: Duration,
    last: &LastCommit,
    from: String,
) -> Options<'a> {
    Options {
        // The commit as it is stored, not one that `refs/replace` puts there.
        as_stored: true,
        moves_only: Some(MovesOnly {
            reference: AsRef::<OsStr>::as_ref(&reference(last)).into(),
            from,
        }),
        ..commit_options(reader, time_limit, None)
    }
}

/// Git says nothing when it skips a hook, so the guard is tried first, on a
/// move that changes nothing and that it must refuse.
fn prove_the_guard(
    reader: &Reader<'_>,
    index: &PrivateIndex<'_>,
    last: &LastCommit,
    time_limit: Duration,
) -> Result<(), LastError> {
    let args = Args::new("update-ref")
        .name(reference(last))
        .name(&last.commit)
        .name(&last.commit);
    // From no commit at all, so there is no move the guard lets through.
    let options = guarded(reader, time_limit, last, String::new());
    match index.held().run(&args, options) {
        Ok(_) => Err(LastError::Off(Off::Unguarded)),
        Err(GitError::Failed { message, .. }) if message.contains(GUARD_REFUSES) => Ok(()),
        // The branch has moved, or a hook of the owner's said no first.
        Err(e) => Err(why_failed(reader, last, refused(reader, e, false))),
    }
}

/// Git says only that a hook stopped it, also when it was Rook's that held it
/// back, so the branch and the remote branches are looked at.
fn why_failed(reader: &Reader<'_>, last: &LastCommit, e: CommitError) -> LastError {
    if !matches!(e, CommitError::Failed(_)) {
        return LastError::Commit(e);
    }
    // Without the owner's cancel, which may have been pressed just now.
    let reader = Reader::new(reader.git, reader.path);
    let is_moved = reader
        .tracked_status()
        .is_ok_and(|now| now.commit.as_ref() != Some(&last.commit) || now.branch != last.branch);
    if is_moved {
        return LastError::Stale;
    }
    match held_by_server(&reader, &last.commit) {
        Ok(Some(branch)) => LastError::Off(Off::Pushed(branch)),
        _ => LastError::Commit(e),
    }
}

/// Takes the last commit off the branch, or refuses. Only the branch moves: the
/// files and the index stay as they are, so what the commit changed is staged.
pub fn undo(
    reader: &Reader<'_>,
    confirmations: &Confirmations,
    token: Option<&str>,
    seen: &LastCommit,
) -> Result<(), LastError> {
    // While this lives, no other Git stages, commits or switches. Nothing is
    // kept of it: undo leaves the index alone.
    let index = PrivateIndex::take(reader)?;
    let Now { last, .. } = check_unchanged(reader, seen)?;
    let action = action(Dangerous::UndoCommit, &last);
    confirmations
        .check(token, reader.path, &action, &undo_state(&last))
        .map_err(GitError::Refused)?;
    let parent = &last.parents[0];
    let args = Args::new("update-ref")
        // `HEAD` itself, when the repository is on no branch.
        .opt("--no-deref")
        // So that the commit can be found again where Git keeps no log.
        .opt("--create-reflog")
        .opt("-m")
        .opt("rook: undo commit")
        .name(reference(&last))
        .name(parent)
        // Git moves it only if it still ends here.
        .name(&last.commit);
    let Err(e) = index.held().run(&args, Options::default()) else {
        return Ok(());
    };
    match reader.head()? {
        Some(head) if head == last.commit => Err(e.into()),
        Some(head) if head == *parent => Ok(()),
        _ => Err(LastError::Stale),
    }
}

#[cfg(test)]
mod tests;
