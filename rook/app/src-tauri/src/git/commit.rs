//! Commits what is staged, with the identity the repository's configuration
//! gives. Hooks and signing are the owner's and always run. The rules are in
//! docs/rook-git.md.

use std::fmt;
use std::path::Path;
use std::time::Duration;

use serde::Serialize;
use sha2::{Digest, Sha256};

pub mod last;

use super::index::PrivateIndex;
use super::merge::record::{self, heads};
use super::read::{Name, Reader, config_pairs, hex, odd, records, text};
use super::run::{Args, GUARD_REFUSES, Git, GitError, Kind, Options};
use super::status::{Operation, Status};
use crate::confirm::State;

/// Hooks may run a project's tests, so a commit gets longer than other calls.
pub const COMMIT_LIMIT: Duration = Duration::from_secs(600);

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Person {
    pub name: String,
    pub email: String,
}

/// What a commit would hold, and what must still be the same when it is made.
/// Only `look` makes one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ToCommit {
    /// None when the repository is not on any branch.
    branch: Option<Name>,
    /// The commit it comes after. None for the first one.
    commit: Option<String>,
    /// How many files are staged; a renamed one counts twice.
    files: usize,
    author: Person,
    committer: Person,
    /// Stands for the exact content and modes of all that is staged.
    staged: String,
    /// The commits that this one merges. Only `look_at_merge` gives any.
    merges: Vec<String>,
}

impl ToCommit {
    /// The branch it goes on. None when the repository is not on any.
    pub(super) fn branch(&self) -> Option<&Name> {
        self.branch.as_ref()
    }

    /// What a confirmation of this commit is tied to.
    pub(super) fn state(&self) -> State {
        State::new(&[
            ("after", self.commit.as_deref().unwrap_or_default()),
            ("staged", &self.staged),
            ("merges", &self.merges.join(" ")),
        ])
    }
}

/// What the owner typed. It is only borrowed, so a failed commit loses nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub title: String,
    /// May be empty.
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Committed {
    /// None when the commit was made but could not be read back: see `note`.
    pub commit: Option<String>,
    /// A hook changed what was staged, so the commit holds something else than
    /// what was shown. False when the commit could not be read back.
    pub changed_by_hook: bool,
    /// What went wrong after the commit was made, or that a hook emptied it.
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommitError {
    NoTitle,
    /// The title has a line break, or the text a NUL byte.
    BadText,
    NoIdentity,
    NothingStaged,
    Conflicted,
    /// A merge or the like has to be finished in its own way.
    Unfinished(Operation),
    /// What is staged, the branch or the identity is not what was shown.
    Stale,
    /// The commit must be signed and could not be. With all that was said.
    NotSigned(String),
    /// A hook or Git said no, and there is no commit. With everything they wrote.
    Failed(String),
    /// It ended badly, and whether there is a commit could not be read.
    Unsure(GitError),
    Git(GitError),
}

impl fmt::Display for CommitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let why = match self {
            CommitError::NoTitle => "A commit needs a title.",
            CommitError::BadText => {
                "The title must be one line, and the text can't hold a NUL character."
            }
            CommitError::NoIdentity => {
                "Git does not know whose commit this is, and Rook never guesses. Set both in a terminal, in this repository:\ngit config user.name \"Your Name\"\ngit config user.email \"you@example.com\"\nWith `git config --global`, they count for every repository."
            }
            CommitError::NothingStaged => "Nothing is staged, so there is nothing to commit.",
            CommitError::Conflicted => "Some files are in conflict: settle them first.",
            CommitError::Unfinished(operation) => {
                return write!(
                    f,
                    "A {operation} is half finished here: finish or stop it first."
                );
            }
            CommitError::Stale => {
                "What is staged, the branch or the identity has changed since it was shown, so nothing was committed: look at it again."
            }
            CommitError::NotSigned(output) => {
                return write!(
                    f,
                    "Commits here must be signed, and that did not work, so nothing was committed. Check the key with a signed commit in a terminal.\n{output}"
                );
            }
            CommitError::Failed(output) => {
                return write!(
                    f,
                    "The commit was not made: a hook or Git stopped it. A hook is a program, often a check, that this repository runs at every commit. Your message is kept. Fix what is said below, stage it again, and commit.\n{output}"
                );
            }
            CommitError::Unsure(e) => {
                return write!(
                    f,
                    "Rook could not tell whether the commit was made: look at the last commit before you try again.\n{e}"
                );
            }
            CommitError::Git(e) => return write!(f, "{e}"),
        };
        f.write_str(why)
    }
}

impl std::error::Error for CommitError {}

impl From<GitError> for CommitError {
    fn from(e: GitError) -> CommitError {
        CommitError::Git(e)
    }
}

/// The status to show, and what a commit made now would hold or why there can't
/// be one. The status is read last: whatever is staged after the other part was
/// read makes `commit` refuse, so nothing newer than what is shown gets in.
pub fn look(reader: &Reader<'_>) -> Result<(Status, Result<ToCommit, CommitError>), GitError> {
    let to_commit = to_commit(reader, Finishes::Nothing);
    Ok((reader.status()?, to_commit))
}

/// The same for the commit that finishes a merge whose conflicts are settled.
/// `merge::now` says when there is one. Give the answer to `commit` as usual.
pub fn look_at_merge(
    reader: &Reader<'_>,
) -> Result<(Status, Result<ToCommit, CommitError>), GitError> {
    let to_commit = to_commit(reader, Finishes::Merge);
    Ok((reader.status()?, to_commit))
}

/// What the owner knows the commit to be, so that a commit never finishes a
/// merge by surprise.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Finishes {
    Nothing,
    Merge,
}

fn to_commit(reader: &Reader<'_>, finishes: Finishes) -> Result<ToCommit, CommitError> {
    let args = Args::new("diff-index")
        .opt("--cached")
        .opt("--raw")
        .opt("--no-abbrev")
        .opt("--no-renames")
        // `add --intent-to-add` stages nothing yet.
        .opt("--ita-invisible-in-index")
        .opt("-z")
        .name(reader.head_or_empty()?);
    let raw = reader.read(&args)?;
    let status = reader.tracked_status()?;
    let merges = match (finishes, status.operation) {
        (Finishes::Merge, Some(Operation::Merge)) => heads(reader)?,
        // The merge has ended since.
        (Finishes::Merge, None) => return Err(CommitError::Stale),
        (Finishes::Nothing, None | Some(Operation::Bisect)) => Vec::new(),
        (_, Some(operation)) => return Err(CommitError::Unfinished(operation)),
    };
    let staged = records(&raw)?;
    if staged.iter().any(|record| record.status == b'U') {
        return Err(CommitError::Conflicted);
    }
    let (author, committer) = identity(reader)?;
    Ok(ToCommit {
        branch: status.branch,
        commit: status.commit,
        files: staged.len(),
        author,
        committer,
        staged: hex(&Sha256::digest(&raw)),
        merges,
    })
}

/// Commits exactly what `seen` stands for, or refuses. `progress` gets each
/// line that hooks and Git write, as it comes. A signing key may ask for its
/// passphrase in a window, so call this only when the owner clicked Commit.
pub fn commit(
    reader: &Reader<'_>,
    seen: &ToCommit,
    message: &Message,
    progress: Option<&mut dyn FnMut(&str)>,
) -> Result<Committed, CommitError> {
    commit_within(COMMIT_LIMIT, reader, seen, message, progress)
}

fn commit_within(
    time_limit: Duration,
    reader: &Reader<'_>,
    seen: &ToCommit,
    message: &Message,
    progress: Option<&mut dyn FnMut(&str)>,
) -> Result<Committed, CommitError> {
    let message = written(message)?;
    // From here to `keep`, no other Git can change what is staged. Hooks work
    // on the copy, so one that fails leaves the index as it was.
    let index = PrivateIndex::take(reader)?;
    let finishes = if seen.merges.is_empty() {
        Finishes::Nothing
    } else {
        Finishes::Merge
    };
    let now = to_commit(reader, finishes)?;
    if now != *seen {
        return Err(CommitError::Stale);
    }
    // A merge that kept every file as it was still records the other side.
    if now.files == 0 && now.merges.is_empty() {
        return Err(CommitError::NothingStaged);
    }
    let args = commit_args(&index, &message)?;
    let options = commit_options(reader, time_limit, progress);
    let making = Making {
        is_merge: !now.merges.is_empty(),
        is_amend: false,
        after: reader.head_or_empty()?,
        must_sign: false,
    };
    run_commit(reader, index, &args, options, &making)
}

/// `git commit` with the message from a file, as it was typed.
fn commit_args(index: &PrivateIndex<'_>, message: &str) -> Result<Args, GitError> {
    Ok(Args::new("commit")
        .opt("--quiet")
        // The message as it was typed, also a line that starts with `#`.
        .opt("--cleanup=verbatim")
        // With `commit.verbose`, Git cuts it at a line that looks like its own.
        .opt("--no-verbose")
        .opt_value("--file", index.file(message.as_bytes())?))
}

/// The owner's hooks and signing key, and the time that hooks may take.
fn commit_options<'a>(
    reader: &Reader<'_>,
    time_limit: Duration,
    progress: Option<&'a mut dyn FnMut(&str)>,
) -> Options<'a> {
    Options {
        time_limit,
        cancel: reader.cancel.cloned(),
        progress,
        hooks: true,
        windows: true,
        ..Options::default()
    }
}

/// What a `git commit` is for, as far as reading back what came of it goes.
struct Making {
    is_merge: bool,
    /// Git copies the old commit's note to the new one.
    is_amend: bool,
    /// The commit, or the empty tree, that the new one comes after.
    after: String,
    /// It has to be signed, whatever the settings say.
    must_sign: bool,
}

/// Runs `git commit` on the copy of the index, and reads back what came of it.
/// Once there is a commit, that copy becomes the index.
fn run_commit(
    reader: &Reader<'_>,
    index: PrivateIndex<'_>,
    args: &Args,
    options: Options<'_>,
    making: &Making,
) -> Result<Committed, CommitError> {
    let before = reader.head_or_empty()?;
    let shown = text(index.change(&Args::new("write-tree"))?.trim_ascii_end())?;
    let ran = index.run(args, options);

    // Without the owner's cancel, which may just have stopped the commit.
    let after = Reader::new(reader.git, reader.path);
    let made = head_and_tree(&after);
    let mut notes = Vec::new();
    if let Err(e) = ran {
        // A stop can also come after the commit, during a `post-commit` hook.
        let is_made = match &made {
            Ok((head, _)) if *head == before => Some(false),
            // Git did not move the branch: what is there now, another program
            // put there.
            _ if moved_nothing(&e) => Some(false),
            Ok((_, tree)) if *tree == shown => Some(true),
            Ok((_, tree)) => {
                let staged = index.run(&Args::new("write-tree"), Options::default());
                staged
                    .ok()
                    .map(|out| out.stdout.trim_ascii_end() == tree.as_bytes())
            }
            Err(_) => None,
        };
        match is_made {
            Some(true) => {}
            Some(false) => return Err(refused(&after, e, making.must_sign)),
            None => return Err(CommitError::Unsure(e)),
        }
        // Only Git's own failure tells: a stop's text is all that the hooks printed.
        if making.is_amend
            && matches!(&e, GitError::Failed { message, .. } if left_a_note_behind(message))
        {
            notes.push(NOTE_LEFT_BEHIND.into());
        }
        notes.push(match e {
            GitError::Failed { message, .. } => message,
            e => e.to_string(),
        });
    }
    // The commit exists from here on, so no error may deny it, and the index
    // must be the one it was made from.
    if let Err(e) = index.keep() {
        notes.push(e.to_string());
    }
    if making.is_merge {
        record::remove(&after);
    }
    let (commit, changed_by_hook) = match made {
        Ok((head, tree)) => {
            let is_changed = tree != shown;
            if is_changed
                && !making.is_merge
                && tree_of(&after, &making.after).is_ok_and(|parent| parent == tree)
            {
                notes.push("A hook unstaged everything, so this commit is empty.".into());
            }
            (Some(head), is_changed)
        }
        Err(e) => {
            notes.push(format!("Rook could not read the new commit. {e}"));
            (None, false)
        }
    };
    Ok(Committed {
        commit,
        changed_by_hook,
        note: (!notes.is_empty()).then(|| notes.join("\n")),
    })
}

fn head_and_tree(reader: &Reader<'_>) -> Result<(String, String), GitError> {
    match reader.head()? {
        Some(head) => Ok((head, tree_of(reader, "HEAD")?)),
        // Still before the first commit: there is no `HEAD^{tree}` to ask for.
        None => {
            let empty = reader.empty_tree()?;
            Ok((empty.clone(), empty))
        }
    }
}

fn tree_of(reader: &Reader<'_>, commit: &str) -> Result<String, GitError> {
    let args = Args::new("rev-parse")
        .opt("--verify")
        .name(format!("{commit}^{{tree}}"));
    text(&reader.read_line(&args)?)
}

/// The whole message, unchanged but for the line breaks between its parts and
/// at its end.
fn written(message: &Message) -> Result<String, CommitError> {
    let Message { title, description } = message;
    if title.trim().is_empty() {
        return Err(CommitError::NoTitle);
    }
    if title.contains(['\n', '\r', '\0']) || description.contains('\0') {
        return Err(CommitError::BadText);
    }
    let mut whole = format!("{title}\n");
    if !description.trim().is_empty() {
        whole.push('\n');
        whole.push_str(description);
        if !description.ends_with('\n') {
            whole.push('\n');
        }
    }
    Ok(whole)
}

/// Whether Git says it could not move the branch: it could not lock `HEAD`,
/// which is also how it finds the branch moved, or Rook's guard said no. Other
/// refs are written after the branch, so their failures deny nothing.
fn moved_nothing(e: &GitError) -> bool {
    let GitError::Failed { message, .. } = e else {
        return false;
    };
    ["cannot lock ref 'HEAD'", GUARD_REFUSES]
        .iter()
        .any(|said| message.contains(said))
}

const NOTE_LEFT_BEHIND: &str = "The commit was amended, but Git could not copy its note to the new commit. The note is still on the old one.";

/// Whether an amend that was made failed at the old commit's note, which Git
/// copies after it has moved the branch. A hook's no to it names no ref.
fn left_a_note_behind(said: &str) -> bool {
    ["refs/notes/", "reference-transaction hook"]
        .iter()
        .any(|named| said.contains(named))
}

fn refused(reader: &Reader<'_>, e: GitError, must_sign: bool) -> CommitError {
    match e {
        // Git's words when the signature was the problem: it can write the
        // commit only once that is there.
        GitError::Failed { message, .. }
            if message.contains("failed to write commit object")
                && (must_sign || signs(reader)) =>
        {
            CommitError::NotSigned(message)
        }
        GitError::Failed { message, .. } => CommitError::Failed(message),
        e => CommitError::Git(e),
    }
}

fn signs(reader: &Reader<'_>) -> bool {
    let args = Args::new("config")
        .opt("--get-regexp")
        .opt("--null")
        .opt("--type=bool")
        .opt(r"^commit\.gpgsign$");
    let set = config_pairs(reader.read(&args)).unwrap_or_default();
    set.last().is_some_and(|(_, value)| value == "true")
}

fn identity_args() -> Args {
    Args::new("config")
        .opt("--get-regexp")
        .opt("--null")
        .opt(r"^(user|author|committer)\.(name|email)$")
}

/// Whether a name and an email are configured, without keeping their values.
fn identity_flags(set: &[(String, String)]) -> (bool, bool) {
    let has = |who: &str, part: &str| {
        let key = format!("{who}.{part}");
        let last = set.iter().rfind(|(name, _)| *name == key);
        last.is_some_and(|(_, value)| !value.trim().is_empty())
    };
    let set_for = |part: &str| has("user", part) || (has("author", part) && has("committer", part));
    (set_for("name"), set_for("email"))
}

/// The same check the Doctor uses, in a folder outside any repository.
pub(crate) fn identity_configured(
    git: &Git,
    folder: &Path,
    time_limit: Duration,
) -> Result<(bool, bool), GitError> {
    let options = Options {
        time_limit,
        ..Options::default()
    };
    let answer = git
        .run(folder, Kind::Read, &identity_args(), options)
        .map(|out| out.stdout);
    let set = config_pairs(answer)?;
    Ok(identity_flags(&set))
}

/// The author and the committer, as Git resolves them. Git falls back to the
/// login and host name when none is set, so the settings are checked first.
pub(super) fn identity(reader: &Reader<'_>) -> Result<(Person, Person), CommitError> {
    let set = config_pairs(reader.read(&identity_args()))?;
    let (name, email) = identity_flags(&set);
    if !name || !email {
        return Err(CommitError::NoIdentity);
    }
    let author = person(&reader.read_line(&Args::new("var").opt("GIT_AUTHOR_IDENT"))?)?;
    let committer = person(&reader.read_line(&Args::new("var").opt("GIT_COMMITTER_IDENT"))?)?;
    Ok((author, committer))
}

/// `<name> <<email>> <time> <zone>`. Git leaves `<` and `>` out of the parts.
fn person(ident: &[u8]) -> Result<Person, GitError> {
    let ident = String::from_utf8_lossy(ident);
    let parts = ident
        .split_once(" <")
        .and_then(|(name, rest)| Some((name, rest.split_once('>')?.0)));
    let (name, email) = parts.ok_or_else(|| odd("identity"))?;
    Ok(Person {
        name: name.into(),
        email: email.into(),
    })
}

#[cfg(test)]
mod tests;
