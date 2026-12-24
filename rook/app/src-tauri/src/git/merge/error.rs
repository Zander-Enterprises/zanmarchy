//! Why a merge, or a step of one, was not done, in words for the owner.

use std::fmt;

use super::super::commit::CommitError;
use super::super::read::{Name, list};
use super::super::run::{GitError, KNOWS_ATTR_SOURCE, Version};
use super::super::status::Operation;
use super::super::switch::SwitchError;
use super::super::trash::{Copied, TrashError};
use super::settle::Doubt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeError {
    OldGit(Version),
    /// Something else is half finished here, and Rook leaves it alone.
    Unfinished(Operation),
    NoBranch,
    NoCommits,
    NoSuchBranch,
    LocalChanges {
        files: Vec<Name>,
        more: bool,
    },
    /// The two branches have no commit in common.
    Unrelated,
    /// More files change than Rook lists.
    TooMany,
    /// The same, for an abort.
    TooManyToAbort,
    /// Git was told not to look at this file.
    NotLookedAt(Name),
    /// A partial clone that lacks content for the merge.
    MissingContent,
    /// It is not what was shown any more.
    Stale,
    /// The files are in the way, or the merge ended in the middle.
    NotMerged(Box<SwitchError>),
    /// Git does not know whose commit it would be.
    Commit(CommitError),
    /// No merge is under way.
    NoMerge,
    /// The merge under way is one of several branches at once.
    SeveralBranches,
    NotInConflict(Name),
    Submodule(Name),
    /// Not a plain file, or behind a link.
    NotAFile(Name),
    /// Something else is where these files have to go.
    InTheWay(Vec<Name>),
    /// This `.gitattributes` is in conflict and decides on other files.
    AttributesFirst(Name),
    /// The owner has to look at the file and say yes to this first.
    Doubtful(Box<Doubt>),
    /// No copy, so nothing was changed.
    Trash(TrashError),
    /// It stopped before the first file was changed.
    NotChanged(String),
    Partly(Box<Partly>),
    /// The files and the index are back, but Git still counts the merge as
    /// under way.
    NotCleared(GitError),
    /// The editor did not start.
    NotOpened(String),
    Git(GitError),
}

/// Some files are done, and the others are as they were.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Partly {
    pub done: Vec<Name>,
    pub copies: Vec<Copied>,
    pub why: String,
}

impl fmt::Display for MergeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let why = match self {
            MergeError::OldGit(found) => {
                return write!(
                    f,
                    "Rook needs Git {KNOWS_ATTR_SOURCE} or newer to merge, and this PC has {found}: update Git."
                );
            }
            MergeError::Unfinished(Operation::Merge) => {
                "Another merge is half finished here: finish or abort it here in Rook first."
            }
            MergeError::Unfinished(operation) => {
                return write!(
                    f,
                    "A {operation} is half finished here, and Rook leaves it alone: finish or stop it first."
                );
            }
            MergeError::NoBranch => "You are on no branch: switch to the one to merge into first.",
            MergeError::NoCommits => "This branch has no commits yet.",
            MergeError::NoSuchBranch => "This branch is not there any more: refresh the list.",
            MergeError::LocalChanges { files, more } => {
                return write!(
                    f,
                    "There are changes here that are not committed, so nothing was merged. Commit or stash them first:\n{}",
                    list(files, *more)
                );
            }
            MergeError::Unrelated => {
                "The two branches have no commit in common, or this copy does not have it, so Rook does not merge them."
            }
            MergeError::TooMany => {
                "This merge changes so many files that Rook could not surely take it back, so nothing was done: merge in a terminal."
            }
            MergeError::TooManyToAbort => {
                "More files have changes than Rook can list, so it could miss one of yours, and nothing was done. The merge is still under way. Copy the files you edited to another folder first. Then run `git merge --abort` in a terminal: it does not keep a copy of anything."
            }
            MergeError::NotLookedAt(name) => {
                return write!(
                    f,
                    "The merge changes {}, and Git was told not to look at that file. Your changes in it could be lost, so nothing was done. Run `git update-index --no-assume-unchanged --no-skip-worktree` for it in a terminal first.",
                    name.shown()
                );
            }
            MergeError::MissingContent => {
                "This clone was made without all files, and some that the merge needs are missing. Rook does not fetch them by itself: merge in a terminal."
            }
            MergeError::Stale => {
                "The repository has changed since this was shown, so nothing was done: look at it again."
            }
            MergeError::NotMerged(why) => return not_merged(f, why),
            MergeError::Commit(why) => return write!(f, "{why}"),
            MergeError::NoMerge => "No merge is under way here.",
            MergeError::SeveralBranches => {
                "The merge that is half finished here brings in several branches at once, and Rook can't take care of that: finish or abort it in a terminal."
            }
            MergeError::NotInConflict(name) => {
                return write!(
                    f,
                    "{} is not in conflict (any more): refresh the list.",
                    name.shown()
                );
            }
            MergeError::Submodule(name) => {
                return write!(
                    f,
                    "{} is a repository of its own, and work inside it could be lost: settle this one in a terminal.",
                    name.shown()
                );
            }
            MergeError::NotAFile(name) => {
                return write!(
                    f,
                    "{} is not a plain file, or is behind a link, so nothing was done.",
                    name.shown()
                );
            }
            MergeError::InTheWay(files) => {
                return write!(
                    f,
                    "Something else is in the place of these files, or of a folder above them, so nothing was done. Git may be ignoring it. Move it somewhere else first:\n{}",
                    list(files, false)
                );
            }
            MergeError::AttributesFirst(name) => {
                return write!(
                    f,
                    "{} is in conflict and decides how other files are written: settle that one first.",
                    name.shown()
                );
            }
            MergeError::Doubtful(doubt) => return write!(f, "{doubt}"),
            MergeError::Trash(e) => return write!(f, "{e}"),
            MergeError::NotChanged(why) => {
                return write!(
                    f,
                    "Nothing was changed, but a copy may be in the Trash already. {why}"
                );
            }
            MergeError::Partly(partly) => return write!(f, "{partly}"),
            MergeError::NotCleared(e) => {
                return write!(
                    f,
                    "All files are back as they were before the merge, but Git still counts it as under way: run `git merge --quit` in a terminal.\n{e}"
                );
            }
            MergeError::NotOpened(why) => {
                return write!(f, "Rook could not start your editor: {why}");
            }
            MergeError::Git(e) => return write!(f, "{e}"),
        };
        f.write_str(why)
    }
}

/// The reasons of a switch, in words that fit a merge.
fn not_merged(f: &mut fmt::Formatter<'_>, why: &SwitchError) -> fmt::Result {
    match why {
        SwitchError::InTheWay(found) => write!(
            f,
            "The merge would overwrite files that Git ignores or does not track, so nothing was done. Move or rename these first:\n{}",
            list(&found.files, found.more)
        ),
        SwitchError::NotSwitched(message) => {
            write!(f, "Git did not merge, and nothing changed:\n{message}")
        }
        why => write!(f, "{why}"),
    }
}

impl fmt::Display for Partly {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Rook stopped in the middle, and the merge is still under way. {}",
            self.why
        )?;
        if !self.done.is_empty() {
            write!(
                f,
                "\n\nThese are done, except where the reason above says otherwise; the others are as they were:\n{}",
                list(&self.done, false)
            )?;
        }
        if !self.copies.is_empty() {
            let copies: Vec<&Name> = self.copies.iter().map(|copy| &copy.copy).collect();
            write!(
                f,
                "\n\nThe files as they were before are in the Trash:\n{}",
                list(&copies, false)
            )?;
        }
        f.write_str("\n\nFix that, then try again.")
    }
}

impl std::error::Error for MergeError {}

impl From<GitError> for MergeError {
    fn from(e: GitError) -> MergeError {
        MergeError::Git(e)
    }
}

impl From<SwitchError> for MergeError {
    fn from(e: SwitchError) -> MergeError {
        MergeError::NotMerged(Box::new(e))
    }
}

impl From<TrashError> for MergeError {
    fn from(e: TrashError) -> MergeError {
        MergeError::Trash(e)
    }
}
