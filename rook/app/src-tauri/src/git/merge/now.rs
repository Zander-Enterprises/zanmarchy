//! What is half finished in the repository, read from Git each time: a merge
//! that Rook began before it was restarted is found again.

use std::fs;

use serde::{Serialize, Serializer};

use super::super::read::{Name, Reader, odd, text};
use super::super::run::{Args, GitError};
use super::super::status::{Conflict, Operation, Status};
use super::MergeError;
use super::record::{self, Record, heads};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Now {
    Nothing,
    Merging(Box<Merging>),
    /// A merge of several branches at once. Rook only shows it.
    SeveralBranches,
    /// A rebase, a cherry-pick or the like. Rook only shows it, by this name.
    Other(#[serde(serialize_with = "by_name")] Operation),
}

/// The words the rest of the page uses for an operation.
fn by_name<S: Serializer>(operation: &Operation, to: S) -> Result<S::Ok, S::Error> {
    to.collect_str(operation)
}

/// A merge of one branch that has no commit yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Merging {
    pub ours: Side,
    pub theirs: Side,
    /// Rook began it and saw it stop, so its abort asks only if a file may have
    /// been edited since.
    pub by_rook: bool,
    /// Files still in conflict. When there are none, `commit::look_at_merge`
    /// and `commit::commit` finish the merge.
    pub files: Vec<InConflict>,
    /// There are more than are listed.
    pub more: bool,
    /// Git's message for the merge commit, for the owner to change.
    pub message: String,
}

/// One of the two sides that are merged.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Side {
    /// None when no branch is at this commit any more.
    pub branch: Option<Name>,
    pub commit: String,
}

impl Side {
    /// For showing only: the branch, or the start of the commit's id.
    pub fn shown(&self) -> String {
        match &self.branch {
            Some(name) => name.shown(),
            None => self.commit.chars().take(12).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InConflict {
    pub path: Name,
    pub conflict: Conflict,
    /// Whether each side has the file. Keeping a side that has not removes it.
    pub in_ours: bool,
    pub in_theirs: bool,
    /// It can only be settled in a terminal.
    pub submodule: bool,
}

/// The merge under way, with all that its steps go by.
pub(super) struct Going {
    pub(super) status: Status,
    pub(super) ours: Side,
    pub(super) theirs: Side,
    /// Only if Rook began exactly this merge.
    pub(super) record: Option<Record>,
}

pub fn now(reader: &Reader<'_>) -> Result<Now, GitError> {
    let going = match going(reader) {
        Ok(going) => going,
        Err(MergeError::NoMerge) => return Ok(Now::Nothing),
        Err(MergeError::SeveralBranches) => return Ok(Now::SeveralBranches),
        Err(MergeError::Unfinished(operation)) => return Ok(Now::Other(operation)),
        Err(MergeError::Git(e)) => return Err(e),
        Err(_) => return Err(odd("merge")),
    };
    let changes = going.status.changes.iter();
    let files = changes.filter_map(|change| {
        let conflict = change.conflict?;
        let (in_ours, in_theirs) = who_has(conflict);
        Some(InConflict {
            path: change.path.clone(),
            conflict,
            in_ours,
            in_theirs,
            submodule: change.submodule,
        })
    });
    Ok(Now::Merging(Box::new(Merging {
        files: files.collect(),
        more: going.status.total > going.status.changes.len(),
        message: message(reader)?,
        by_rook: going.record.is_some(),
        ours: going.ours,
        theirs: going.theirs,
    })))
}

/// The merge that `keep`, `settle` and `abort` work on. Any other operation is
/// left alone.
pub(super) fn going(reader: &Reader<'_>) -> Result<Going, MergeError> {
    let status = reader.tracked_status()?;
    match status.operation {
        None => return Err(MergeError::NoMerge),
        Some(Operation::Merge) => {}
        Some(operation) => return Err(MergeError::Unfinished(operation)),
    }
    let heads = heads(reader)?;
    let [merge_head] = &heads[..] else {
        return Err(MergeError::SeveralBranches);
    };
    let head = status.commit.clone().ok_or(MergeError::NoCommits)?;
    let begun = record::begun(reader)?;
    let record = record::read(reader)?.filter(|record| record.fits(&status, merge_head, &begun));
    let from = match record.as_ref().and_then(Record::from) {
        Some(name) => Some(name),
        None => branch_at(reader, merge_head)?,
    };
    Ok(Going {
        ours: Side {
            branch: status.branch.clone(),
            commit: head,
        },
        theirs: Side {
            branch: from,
            commit: merge_head.clone(),
        },
        status,
        record,
    })
}

fn who_has(conflict: Conflict) -> (bool, bool) {
    match conflict {
        Conflict::BothModified | Conflict::BothAdded => (true, true),
        Conflict::BothDeleted => (false, false),
        Conflict::AddedByUs | Conflict::DeletedByThem => (true, false),
        Conflict::AddedByThem | Conflict::DeletedByUs => (false, true),
    }
}

/// Every file the merge changed or that is staged, but for submodules, whose
/// folders it leaves alone. Files with only unstaged changes of the owner's are
/// not among them.
pub(super) fn touched(status: &Status) -> Vec<Name> {
    let changes = status.changes.iter();
    let by_merge = changes.filter(|c| !c.submodule && (c.staged.is_some() || c.conflict.is_some()));
    let mut names = Vec::new();
    for change in by_merge {
        names.push(change.path.clone());
        // `from` can also be the old name of a rename that is not staged. It
        // is then as in the last commit, so taking it along does no harm.
        names.extend(change.from.clone());
    }
    names.sort();
    names.dedup();
    names
}

/// A branch at this commit, a local one first.
fn branch_at(reader: &Reader<'_>, commit: &str) -> Result<Option<Name>, GitError> {
    let args = Args::new("for-each-ref")
        .opt_value("--points-at", commit)
        .opt_value("--format", "%(refname)")
        .opt("refs/heads")
        .opt("refs/remotes");
    let answer = reader.read(&args)?;
    let mut names = answer.split(|&b| b == b'\n').filter_map(|whole| {
        let short = whole.strip_prefix(b"refs/heads/");
        short.or_else(|| whole.strip_prefix(b"refs/remotes/"))
    });
    // `origin/HEAD` is only another name for the server's default branch.
    let name = names.find(|name| !name.ends_with(b"/HEAD"));
    Ok(name.map(Name::new))
}

/// What Git suggests, without its own remarks. Empty when there is nothing.
fn message(reader: &Reader<'_>) -> Result<String, GitError> {
    let text = fs::read(reader.git_folder()?.join("MERGE_MSG")).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    let lines = text.lines().filter(|line| !line.starts_with('#'));
    Ok(lines.collect::<Vec<_>>().join("\n").trim().to_string())
}

/// What one entry of a file in conflict holds: 1 is the common version, 2 ours
/// and 3 theirs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Stage {
    pub(super) mode: String,
    pub(super) id: String,
    pub(super) number: u8,
}

/// Reads `<mode> <id> <stage>`.
pub(super) fn stage(entry: &[u8]) -> Result<Stage, GitError> {
    let entry = text(entry)?;
    let fields: Vec<&str> = entry.split(' ').collect();
    let [mode, id, number] = fields[..] else {
        return Err(odd("ls-files"));
    };
    Ok(Stage {
        mode: mode.into(),
        id: id.into(),
        number: number.parse().map_err(|_| odd("ls-files"))?,
    })
}
