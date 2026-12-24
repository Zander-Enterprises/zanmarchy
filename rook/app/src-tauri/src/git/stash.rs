//! Puts all changes aside in a stash, and lists, reads, restores and deletes
//! stashes. A stash is known by its commit: its position changes whenever any
//! working folder of the repository adds or deletes one. The rules are in
//! docs/rook-git.md.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::time::Duration;

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::branch::{commit_at, quoted, seconds, title_of};
use super::index::PrivateIndex;
use super::log::{Commit, commit};
use super::overwrite::InTheWay;
use super::read::{
    NO_FILE, Name, Reader, Record, SUBMODULE, failed, first_lines, list, odd, plain, text,
};
use super::replace::{
    After, OldGit, Planned, Ready, attributes_change, checked_out, remove_empty_folders,
};
use super::run::{Args, GitError, Held, KNOWS_ATTR_SOURCE, Options, Output};
use super::status::{Change, Kind, Operation, Status};
use super::trash::{Copied, Found, Trash, TrashError, copy_then_change, look};
use crate::confirm::{Action, Confirmations, Dangerous, Question, State};

/// Long: it can write a whole project, and stopping it leaves it in the middle.
const STASH_LIMIT: Duration = Duration::from_secs(15 * 60);

/// How many files one call of Git gets: a command line has a longest length.
const FILES_AT_ONCE: usize = 200;

/// How many characters a stash's name can have.
pub const NAME_LIMIT: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Stash {
    /// What it is known by.
    pub commit: String,
    /// Such as `On main: my name`.
    pub title: String,
    /// In seconds since 1970. None when Git can't read the date.
    pub time: Option<i64>,
}

/// What came of putting changes aside.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PutAside {
    pub stash: Stash,
    /// The stash does not give these back byte for byte, because a filter or
    /// the line endings changed something. As they were, they are in the Trash.
    pub copies: Vec<Copied>,
    /// Files nobody but the owner could open. Git does not keep that: a restore
    /// makes them readable for others, as any new file. Tell the owner now, since
    /// `restore` doesn't know which they were.
    pub private: Vec<Name>,
}

/// What stayed behind although the stash is there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Left {
    pub done: PutAside,
    /// A line for each file that is still in the folder: its name and why.
    pub stayed: Vec<String>,
    /// Why what was staged still shows as staged.
    pub still_staged: Option<GitError>,
}

/// What is in a stash. `log::commit_diff` reads the lines of its files.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Contents {
    /// Files that Git knew, against the commit the stash was made on.
    pub changed: Commit,
    /// Files that were new then.
    pub new: Option<Commit>,
}

/// The stash is still there, whatever came of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Restored {
    /// Files to settle. Empty when everything came back.
    pub conflicts: Vec<Name>,
    /// New files of the stash that did not come back.
    pub missing: Vec<Name>,
    /// What was staged is staged again. If not, it came back unstaged.
    pub staged_again: bool,
}

/// What the owner is asked before a stash is deleted.
#[derive(Clone, Debug)]
pub struct ToDelete {
    pub stash: Stash,
    pub question: Question,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Deleted {
    pub commit: String,
    /// The command that brings it back, until Git cleans up.
    pub bring_back: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StashError {
    BadName,
    NoCommits,
    Nothing,
    NoSuchStash,
    Unfinished(Operation),
    Conflicted(Vec<Name>),
    /// Repositories inside this one.
    Submodules(Vec<Name>),
    /// Only announced with `git add --intent-to-add`.
    Announced(Vec<Name>),
    /// Git was told not to look at them, so it would lose their changes.
    NotLookedAt(Vec<Name>),
    /// They changed while they were being saved.
    Changed(Vec<Name>),
    /// Files or folders here that would be overwritten.
    InTheWay(InTheWay),
    /// Git was told to stop tracking them, and they are still there.
    KeptOnDisk(Vec<Name>),
    /// Restoring needs a folder without changes.
    LocalChanges(Vec<Name>),
    TooManyChanges,
    /// The stash itself holds more files than Rook lists.
    TooManyInStash,
    /// A `.gitattributes` is among the changes, and this Git is too old.
    OldGit,
    /// No copy of a file the stash can't give back exactly, so nothing was
    /// changed.
    Trash(TrashError),
    /// The changes are in the stash, but some are still in the folder too.
    NotCleared(Box<Left>),
    /// The changes are in the stash and the files are cleared, but the index
    /// is as it was.
    StillStaged(Box<Left>),
    /// Restoring stopped in the middle. The stash is still there.
    Halfway(GitError),
    /// Another program moved the stashes just then. Git deleted this one
    /// instead, and Rook brought it back.
    Moved(Stash),
    /// The same, and it could not be brought back.
    WrongOne {
        /// The command that does.
        bring_back: String,
        why: GitError,
    },
    /// Something went wrong, and what came of it could not be read.
    Unsure(GitError),
    Git(GitError),
}

impl fmt::Display for StashError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StashError::BadName => write!(
                f,
                "Give the stash a name of at most {NAME_LIMIT} characters that can all be seen."
            ),
            StashError::NoCommits => f.write_str(
                "This repository has no commits yet, and Git can't make a stash without one.",
            ),
            StashError::Nothing => f.write_str("There are no changes to put aside."),
            StashError::NoSuchStash => {
                f.write_str("This stash is not there any more: refresh the list.")
            }
            StashError::Unfinished(operation) => write!(
                f,
                "A {operation} is half finished here: finish or stop it first. Nothing was changed."
            ),
            StashError::Conflicted(files) => write!(
                f,
                "These files are in conflict: settle them first. Nothing was changed.\n{}",
                list(files, false)
            ),
            StashError::Submodules(files) => write!(
                f,
                "These are repositories of their own, and a stash would not hold what is in them. Commit or undo their changes in a terminal first. Nothing was changed.\n{}",
                list(files, false)
            ),
            StashError::Announced(files) => write!(
                f,
                "Git knows these new files only by name and can't put them aside: stage them first. Nothing was changed.\n{}",
                list(files, false)
            ),
            StashError::NotLookedAt(files) => write!(
                f,
                "Git was told not to look at these files, so it could lose your changes in them without a word. Run `git update-index --no-assume-unchanged --no-skip-worktree` for them in a terminal first. Nothing was changed.\n{}",
                list(files, false)
            ),
            StashError::Changed(files) => write!(
                f,
                "These files changed just now, so nothing was put aside: try again.\n{}",
                list(files, false)
            ),
            StashError::InTheWay(found) => write!(
                f,
                "These would be overwritten, and Git may be ignoring them. Move them somewhere else first. Nothing was changed.\n{}",
                list(&found.files, found.more)
            ),
            StashError::KeptOnDisk(files) => write!(
                f,
                "Git was told to stop tracking these files, but they are still here, and a stash would have to bring back the old ones over them. Commit that first, or unstage it. Nothing was changed.\n{}",
                list(files, false)
            ),
            StashError::LocalChanges(files) => write!(
                f,
                "These files have changes, which would get mixed up with the stash. Commit them or put them aside first. Nothing was changed.\n{}",
                list(files, false)
            ),
            StashError::TooManyChanges => f.write_str(
                "So many files are changed here that Rook can't check them all, so nothing was changed. Use a terminal for this.",
            ),
            StashError::TooManyInStash => f.write_str(
                "This stash holds so many files that Rook can't check them all, so nothing was restored. Use `git stash apply` in a terminal.",
            ),
            StashError::OldGit => write!(
                f,
                "A .gitattributes file is among your changes, and it can decide how the other files are written. Rook needs Git {KNOWS_ATTR_SOURCE} or newer for that. Update Git, or commit the .gitattributes file first. Nothing was changed."
            ),
            StashError::Trash(e) => write!(f, "{e}"),
            StashError::NotCleared(left) => write!(
                f,
                "Your changes are in the stash {}, but these files could not all be cleared from the folder. Nothing is lost: what changed since is still here. Don't delete that stash before you have looked at them.\n{}{left}",
                left.done.stash.title,
                first_lines(&left.stayed, false)
            ),
            StashError::StillStaged(left) => write!(
                f,
                "Your changes are in the stash {}. The files are done.{left}",
                left.done.stash.title
            ),
            StashError::Halfway(why) => write!(
                f,
                "Restoring stopped in the middle, so some files may be back and others not. The stash is still there. `git status` shows what came back.\n{why}"
            ),
            StashError::Moved(other) => write!(
                f,
                "Another program changed the stashes at the same moment, so nothing was deleted. Git had taken away {} instead, and Rook brought it back, now as the newest one. Refresh the list and try again.",
                other.title
            ),
            StashError::WrongOne { bring_back, why } => write!(
                f,
                "Another program changed the stashes at the same moment, and Git deleted another one. Bring it back now, in a terminal: `{bring_back}`\n{why}"
            ),
            StashError::Unsure(why) => write!(
                f,
                "Something went wrong, and Rook could not read what came of it: check `git status` and `git stash list` in a terminal.\n{why}"
            ),
            StashError::Git(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for StashError {}

impl From<GitError> for StashError {
    fn from(e: GitError) -> StashError {
        StashError::Git(e)
    }
}

impl From<OldGit> for StashError {
    fn from(_: OldGit) -> StashError {
        StashError::OldGit
    }
}

impl From<TrashError> for StashError {
    fn from(e: TrashError) -> StashError {
        StashError::Trash(e)
    }
}

/// What else the owner should know, below the first sentence.
impl fmt::Display for Left {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(why) = &self.still_staged {
            write!(f, "\nWhat was staged still shows as staged. {why}")?;
        }
        if !self.done.copies.is_empty() {
            let copies = self.done.copies.iter().map(|copy| &copy.copy);
            write!(
                f,
                "\nThe stash can't give these back exactly. As they were, they are in the Trash:\n{}",
                list(&copies.collect::<Vec<_>>(), false)
            )?;
        }
        if !self.done.private.is_empty() {
            write!(
                f,
                "\nOnly you could open these. Restoring the stash makes them readable for others:\n{}",
                list(&self.done.private, false)
            )?;
        }
        Ok(())
    }
}

/// The command that puts a stash back in the list. A title that can't be typed
/// safely is left out; Git then makes one up.
fn bring_back(commit: &str, title: &str) -> String {
    match quoted(&Name::new(title.as_bytes())) {
        Some(title) if title != "''" => format!("git stash store -m {title} {commit}"),
        _ => format!("git stash store {commit}"),
    }
}

/// Every stash, the newest first. Their places in the list are Git's positions.
pub fn stashes(reader: &Reader<'_>) -> Result<Vec<Stash>, GitError> {
    if commit_at(reader, &Name::new(b"refs/stash"))?.is_none() {
        return Ok(Vec::new());
    }
    let args = Args::new("log")
        .opt("--walk-reflogs")
        .opt("--no-patch")
        // `log.showSignature` would run `gpg`.
        .opt("--no-show-signature")
        .opt("--encoding=UTF-8")
        .opt("-z")
        .opt("--format=%H%x00%ct%x00%gs")
        .opt("refs/stash")
        .opt("--");
    let raw = reader.read(&args)?;
    let fields: Vec<&[u8]> = raw.split(|&b| b == 0).collect();
    let (records, rest) = fields.as_chunks::<3>();
    if !matches!(rest, [] | [b""]) {
        return Err(odd("stashes"));
    }
    records
        .iter()
        .map(|[commit, time, title]| {
            Ok(Stash {
                commit: text(commit)?,
                title: title_of(title),
                time: seconds(time),
            })
        })
        .collect()
}

/// A stash and its position right now.
fn find(reader: &Reader<'_>, id: &str) -> Result<(usize, Stash), StashError> {
    let all = stashes(reader)?.into_iter().enumerate();
    let mut found = all.filter(|(_, stash)| stash.commit == id);
    found.next().ok_or(StashError::NoSuchStash)
}

/// Reads what is in a stash, without changing anything.
pub fn contents(reader: &Reader<'_>, id: &str) -> Result<Contents, StashError> {
    find(reader, id)?;
    let changed = commit(reader, id)?;
    // Its parents: the commit it was made on, what was staged, and the new
    // files. Git's own `--include-untracked` adds that one also without any.
    let new = match changed.entry.parents.as_slice() {
        [_, _] => None,
        [_, _, new] => Some(commit(reader, new)?).filter(|new| new.total > 0),
        _ => return Err(odd("stash").into()),
    };
    Ok(Contents { changed, new })
}

/// Puts all changes aside under a name, new files included. Files that Git
/// ignores stay as they are.
///
/// Rook makes the stash itself and then clears each file as `discard` does, so
/// an edit made in the meantime stays where it is. Files that Git does not
/// store byte for byte go to the Trash too.
pub fn put_aside(reader: &Reader<'_>, trash: &Trash, name: &str) -> Result<PutAside, StashError> {
    // Git would write any other space as this one.
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() || name.chars().count() > NAME_LIMIT || plain(&name, false) != name {
        return Err(StashError::BadName);
    }
    // From here to the end, no other Git can change the index, and Rook makes
    // no other change.
    let index = PrivateIndex::take(reader)?;
    let status = reader.status()?;
    check_status(&status)?;
    let Some(head) = &status.commit else {
        return Err(StashError::NoCommits);
    };
    if status.changes.is_empty() {
        return Err(StashError::Nothing);
    }
    check_can_be_saved(reader, &status)?;

    // Git reads the files between two looks. Only when both give the same does
    // the stash hold what is on the disk.
    let found = look_at_all(reader, &status)?;
    let (id, new) = save(&index, reader, &status, head, &name)?;
    let saved = plan(reader, &id, new.as_deref(), &found)?;
    let files: Vec<&Planned> = saved.iter().map(|file| &file.planned).collect();
    let attributes = attributes_change(reader, &files)?.then_some(head.as_str());
    let altered = altered(reader, &saved, attributes)?;
    let ready = files
        .iter()
        .map(|file| Ready::make(reader, file, attributes))
        .collect::<Result<Vec<_>, _>>()?;
    // Back to the last commit, while entries that stay keep Git's marks.
    // `-i`: what is on the disk does not count.
    let args = Args::new("read-tree").opt("-i").opt("-m").name(head);
    index.run(&args, options(reader))?;
    let now = look_at_all(reader, &status)?;
    let changed = found.iter().filter(|(name, found)| now[*name] != **found);
    let changed = changed.map(|(name, _)| name.clone()).collect();
    refuse(changed, StashError::Changed)?;
    if reader.head()?.as_ref() != Some(head) {
        return Err(failed("The current commit changed just now, so nothing was changed").into());
    }

    let change = |copies: &[Copied]| {
        let stash = store(&index, reader, &id, title(&status, &name))?;
        let (stayed, is_changed) = clear(reader, &ready);
        let done = PutAside {
            stash,
            copies: copies.to_vec(),
            private: private(&found),
        };
        Ok::<_, StashError>((done, stayed, is_changed))
    };
    let (done, stayed, is_changed) =
        copy_then_change(index.held(), trash, reader, &altered, change)?;
    // When no file could be cleared, what was staged stays staged too.
    let still_staged = if is_changed || stayed.is_empty() {
        index.keep().err()
    } else {
        None
    };
    if stayed.is_empty() && still_staged.is_none() {
        return Ok(done);
    }
    let left = Box::new(Left {
        done,
        stayed,
        still_staged,
    });
    Err(if left.stayed.is_empty() {
        StashError::StillStaged(left)
    } else {
        StashError::NotCleared(left)
    })
}

/// Puts a commit in the list of stashes.
fn store(
    index: &PrivateIndex<'_>,
    reader: &Reader<'_>,
    id: &str,
    title: String,
) -> Result<Stash, StashError> {
    let args = Args::new("stash")
        .opt("store")
        .opt("--quiet")
        .opt_value("--message", title);
    let stored = index.run(&args.name(id), options(reader));
    // The owner's cancel may just have stopped Git, and does not count from here.
    let after = Reader::new(reader.git, reader.path);
    match (find(&after, id), stored) {
        (Ok((_, stash)), _) => Ok(stash),
        (Err(StashError::NoSuchStash), Err(e)) => Err(e.into()),
        (Err(_), Err(e)) => Err(StashError::Unsure(e)),
        (Err(e), Ok(_)) => Err(e),
    }
}

/// `On main: my name`, as Git's own stashes are called.
fn title(status: &Status, name: &str) -> String {
    let branch = status.branch.as_ref().map(Name::shown);
    format!("On {}: {name}", branch.as_deref().unwrap_or("(no branch)"))
}

/// What is at every name a change has.
fn look_at_all(reader: &Reader<'_>, status: &Status) -> Result<BTreeMap<Name, Found>, GitError> {
    let changes = status.changes.iter();
    let names = changes.flat_map(|change| [Some(&change.path), change.from.as_ref()]);
    names
        .flatten()
        .map(|name| match look(reader, name) {
            Ok(found) => Ok((name.clone(), found)),
            Err(e) => Err(failed(format!("Rook could not read {}: {e}", name.shown()))),
        })
        .collect()
}

/// Makes the commits of a stash, in the form `git stash` reads: what is on the
/// disk, on top of the last commit, what is staged, and the new files. No file,
/// branch or list changes. `git stash push` does this and then resets the
/// files, and would lose an edit made in between. Returns the stash's commit
/// and the one of the new files.
fn save(
    index: &PrivateIndex<'_>,
    reader: &Reader<'_>,
    status: &Status,
    head: &str,
    name: &str,
) -> Result<(String, Option<String>), GitError> {
    let id_of = |answer: Output| text(answer.stdout.trim_ascii_end());
    let write_tree = Args::new("write-tree");
    let staged = id_of(index.run(&write_tree, options(reader))?)?;
    let second = |args: &Args| index.run_on_second(args, options(reader));
    let update = |options: &[&'static str], files: &[Name]| -> Result<(), GitError> {
        for some in files.chunks(FILES_AT_ONCE) {
            let args = Args::new("update-index");
            let args = options.iter().fold(args, |args, &option| args.opt(option));
            second(&some.iter().fold(args, |args, name| args.path(name)))?;
        }
        Ok(())
    };
    let is_new = |change: &Change| change.unstaged == Some(Kind::Untracked);
    index.fill_second()?;
    // `--remove` would look at the disk, and fails when the file's folder has
    // become a link.
    let gone = names(status, |change| change.unstaged == Some(Kind::Deleted));
    update(&["--force-remove"], &gone)?;
    // Also those with only staged changes: one can have been edited since the
    // status. A deleted one could be there again and ignored.
    let is_there = |change: &Change| {
        !is_new(change)
            && change.staged != Some(Kind::Deleted)
            && change.unstaged != Some(Kind::Deleted)
    };
    update(&["--add", "--remove"], &names(status, is_there))?;
    let all = id_of(second(&write_tree)?)?;

    let stand_in = !has_identity(reader)?;
    let title = title(status, name);
    let commit = |tree: &str, parents: &[&str], message: &str| {
        let file = index.file(message.as_bytes())?;
        let args = Args::new("commit-tree").name(tree).opt("-F").name(file);
        let with_parents = |args: Args, parent: &&str| args.opt("-p").name(parent);
        let args = parents.iter().fold(args, with_parents);
        let options = Options {
            stand_in,
            ..options(reader)
        };
        id_of(index.run(&args, options)?)
    };
    let staged = commit(&staged, &[head], &format!("Staged. {title}"))?;
    let mut parents = vec![head, &staged];
    let new = names(status, is_new);
    let new = if new.is_empty() {
        None
    } else {
        index.empty_second()?;
        update(&["--add", "--remove"], &new)?;
        let tree = id_of(second(&write_tree)?)?;
        Some(commit(&tree, &[], &format!("New files. {title}"))?)
    };
    parents.extend(new.as_deref());
    Ok((commit(&all, &parents, &title)?, new))
}

/// Whether Git knows a name and an email to write into commits.
fn has_identity(reader: &Reader<'_>) -> Result<bool, GitError> {
    for who in ["GIT_AUTHOR_IDENT", "GIT_COMMITTER_IDENT"] {
        match reader.read(&Args::new("var").opt(who)) {
            Ok(_) => {}
            Err(GitError::Failed { .. }) => return Ok(false),
            Err(e) => return Err(e),
        }
    }
    Ok(true)
}

/// A file of the stash, and what becomes of it here.
struct Saved {
    planned: Planned,
    /// What the stash has of it. None for a deleted file.
    blob: Option<String>,
}

/// What becomes of each file: what the last commit has. Files that only go come
/// first, because one can be in the place of a folder that comes back.
fn plan(
    reader: &Reader<'_>,
    id: &str,
    new: Option<&str>,
    found: &BTreeMap<Name, Found>,
) -> Result<Vec<Saved>, StashError> {
    let records = reader.changes_to(id)?;
    let new = match new {
        Some(new) => files_of(reader, new)?,
        None => Vec::new(),
    };
    let added = records.iter().filter(|record| record.old_mode == NO_FILE);
    let added = added.map(|record| &record.path);
    let going: HashSet<Name> = added
        .chain(new.iter().map(|(name, _)| name))
        .cloned()
        .collect();

    let mut saved = Vec::new();
    let mut in_the_way = InTheWay::default();
    let mut kept = Vec::new();
    let mut changed = Vec::new();
    for record in records {
        if record.old_mode == SUBMODULE || record.new_mode == SUBMODULE {
            return Err(StashError::Submodules(vec![record.path]));
        }
        let mut found = found.get(&record.path).ok_or_else(|| odd("stash"))?.clone();
        let is_there = matches!(found, Found::File { .. } | Found::Link(_));
        // Whatever is in the place of a deleted file may be ignored, and is
        // then in no status and in no stash.
        if record.new_mode != NO_FILE {
            if !is_there {
                changed.push(record.path.clone());
            }
        } else if is_there {
            kept.push(record.path.clone());
        } else if reader.is_taken(&record.path, &going) {
            in_the_way.add(record.path.clone());
        } else {
            // By the time this file comes back.
            found = Found::Nothing;
        }
        let after = if record.old_mode == NO_FILE {
            After::Gone
        } else {
            After::Stored {
                mode: record.old_mode,
                id: record.old_id,
            }
        };
        saved.push(Saved {
            planned: Planned {
                name: record.path,
                found,
                after,
            },
            blob: (record.new_mode != NO_FILE).then_some(record.new_id),
        });
    }
    for (name, blob) in new {
        let found = found.get(&name).ok_or_else(|| odd("stash"))?.clone();
        if !matches!(found, Found::File { .. } | Found::Link(_)) {
            changed.push(name.clone());
        }
        saved.push(Saved {
            planned: Planned {
                name,
                found,
                after: After::Gone,
            },
            blob: Some(blob),
        });
    }
    refuse(kept, StashError::KeptOnDisk)?;
    if !in_the_way.is_empty() {
        return Err(StashError::InTheWay(in_the_way));
    }
    refuse(changed, StashError::Changed)?;
    saved.sort_by_key(|file| !matches!(file.planned.after, After::Gone));
    Ok(saved)
}

/// Files that a restore would not write exactly as they are now, because a
/// filter or the line endings lose something. Which `.gitattributes` count then
/// depends on what Git restores first, so both must give the same bytes.
fn altered(
    reader: &Reader<'_>,
    saved: &[Saved],
    attributes: Option<&str>,
) -> Result<Vec<(Name, Found)>, GitError> {
    let mut altered = Vec::new();
    for Saved { planned, blob } in saved {
        let (Some(id), Found::File { sha, .. }) = (blob, &planned.found) else {
            continue;
        };
        for source in [None, attributes] {
            let back = checked_out(reader, &planned.name, id, source)?;
            if <[u8; 32]>::from(Sha256::digest(&back)) != *sha {
                altered.push((planned.name.clone(), planned.found.clone()));
                break;
            }
            if attributes.is_none() {
                break;
            }
        }
    }
    Ok(altered)
}

/// Files that nobody but the owner can open.
fn private(found: &BTreeMap<Name, Found>) -> Vec<Name> {
    let is_private = |found: &Found| matches!(found, Found::File { mode, .. } if mode & 0o077 == 0);
    let private = found.iter().filter(|(_, found)| is_private(found));
    private.map(|(name, _)| name.clone()).collect()
}

/// Puts every file back to the last commit, but for those that are no longer
/// what the stash holds. Returns which stayed and why, and whether any file
/// changed.
fn clear(reader: &Reader<'_>, ready: &[Ready<'_>]) -> (Vec<String>, bool) {
    let mut stayed = Vec::new();
    let mut is_changed = false;
    for file in ready {
        match file.swap() {
            Ok(()) => is_changed = true,
            Err(stopped) => {
                is_changed |= stopped.is_changed;
                stayed.push(format!("{}: {}", file.name().shown(), stopped.why));
            }
        }
        if file.goes() {
            remove_empty_folders(reader, file.name());
        }
    }
    (stayed, is_changed)
}

fn options(reader: &Reader<'_>) -> Options<'static> {
    Options {
        time_limit: STASH_LIMIT,
        cancel: reader.cancel.cloned(),
        no_fetch: true,
        ..Options::default()
    }
}

/// Reasons that count for putting aside and for restoring.
fn check_status(status: &Status) -> Result<(), StashError> {
    if let Some(operation) = status.operation.filter(|op| *op != Operation::Bisect) {
        return Err(StashError::Unfinished(operation));
    }
    refuse(
        names(status, |change| change.conflict.is_some()),
        StashError::Conflicted,
    )?;
    if status.total > status.changes.len() {
        return Err(StashError::TooManyChanges);
    }
    Ok(())
}

fn names(status: &Status, wanted: impl Fn(&Change) -> bool) -> Vec<Name> {
    let changes = status.changes.iter();
    let wanted = changes.filter(|change| wanted(change));
    wanted.map(|change| change.path.clone()).collect()
}

fn refuse(files: Vec<Name>, why: impl FnOnce(Vec<Name>) -> StashError) -> Result<(), StashError> {
    if files.is_empty() {
        Ok(())
    } else {
        Err(why(files))
    }
}

/// Refuses what a stash can't hold whole.
fn check_can_be_saved(reader: &Reader<'_>, status: &Status) -> Result<(), StashError> {
    // Git puts a `/` after an untracked repository's folder.
    let is_repository = |change: &Change| change.submodule || change.path.bytes().ends_with(b"/");
    refuse(names(status, is_repository), StashError::Submodules)?;
    let is_announced =
        |change: &Change| matches!(change.unstaged, Some(Kind::Added | Kind::Renamed));
    refuse(names(status, is_announced), StashError::Announced)?;
    let all = status.changes.iter().map(|change| &change.path).collect();
    refuse(reader.not_looked_at(&all)?, StashError::NotLookedAt)
}

/// Brings the changes of a stash back into a folder without changes. The stash
/// stays, also after a restore without conflicts: deleting it is a step of its
/// own that asks first.
pub fn restore(reader: &Reader<'_>, id: &str) -> Result<Restored, StashError> {
    restore_within(STASH_LIMIT, reader, id)
}

fn restore_within(limit: Duration, reader: &Reader<'_>, id: &str) -> Result<Restored, StashError> {
    let held = reader.git.hold(reader.path)?;
    let inside = contents(reader, id)?;
    let before = reader.status()?;
    check_status(&before)?;
    let is_local =
        |change: &Change| (change.staged, change.unstaged) != (None, Some(Kind::Untracked));
    refuse(names(&before, is_local), StashError::LocalChanges)?;
    if inside.changed.total > inside.changed.files.len() {
        return Err(StashError::TooManyInStash);
    }
    let files = inside.changed.files.iter();
    let touched = files.flat_map(|file| [Some(&file.path), file.from.as_ref()]);
    let touched = touched.flatten().collect();
    refuse(reader.not_looked_at(&touched)?, StashError::NotLookedAt)?;
    let new: Vec<Name> = match &inside.new {
        Some(new) => files_of(reader, &new.entry.id)?
            .into_iter()
            .map(|(name, _)| name)
            .collect(),
        None => Vec::new(),
    };
    let base = &inside.changed.entry.parents[0];
    let in_the_way = in_the_way(reader, base, id, &new)?;
    if !in_the_way.is_empty() {
        return Err(StashError::InTheWay(in_the_way));
    }

    let (ran, staged_again) = apply(limit, reader, &held, id);
    // Look without the owner's cancel, which may just have stopped Git.
    let after = Reader::new(reader.git, reader.path);
    let now = match after.status() {
        Ok(now) => now,
        Err(e) => return Err(StashError::Unsure(ran.err().unwrap_or(e))),
    };
    let conflicts = names(&now, |change| change.conflict.is_some());
    let missing: Vec<Name> = new
        .into_iter()
        .filter(|name| !after.is_file_at(name))
        .collect();
    match ran {
        Ok(()) => Ok(Restored {
            staged_again: staged_again && conflicts.is_empty(),
            conflicts,
            missing,
        }),
        // Git ends with 1 after conflicts, and does not stage anything again.
        Err(GitError::Failed { .. }) if !conflicts.is_empty() => Ok(Restored {
            conflicts,
            missing,
            staged_again: false,
        }),
        Err(e) if now == before => Err(e.into()),
        Err(e) => Err(StashError::Halfway(e)),
    }
}

/// Applies the stash, with what was staged staged again if that is possible.
/// `git stash pop` is not used: it would delete the stash.
fn apply(
    limit: Duration,
    reader: &Reader<'_>,
    held: &Held<'_>,
    id: &str,
) -> (Result<(), GitError>, bool) {
    let run = |staged| {
        let args = Args::new("stash").opt("apply").opt(staged).opt("--quiet");
        let options = Options {
            time_limit: limit,
            ..options(reader)
        };
        held.run(&args.name(id), options).map(|_| ())
    };
    match run("--index") {
        // Git checks this first and has changed no file yet.
        Err(GitError::Failed { message, .. })
            if message.to_lowercase().contains("conflicts in index") =>
        {
            (run("--no-index"), false)
        }
        ran => (ran, true),
    }
}

/// Every file of a commit, with the id of its content.
fn files_of(reader: &Reader<'_>, id: &str) -> Result<Vec<(Name, String)>, GitError> {
    let args = Args::new("ls-tree")
        .opt("-r")
        .opt("-z")
        .opt("--full-tree")
        .name(id);
    let answer = reader.read(&args)?;
    let entries = answer.split(|&b| b == 0).filter(|entry| !entry.is_empty());
    entries
        .map(|entry| {
            // `<mode> <type> <id>`, a tab and the name.
            let tab = entry.iter().position(|&b| b == b'\t');
            let (about, name) = entry.split_at(tab.ok_or_else(|| odd("ls-tree"))?);
            let blob = about.rsplit(|&b| b == b' ').next().unwrap_or_default();
            Ok((Name::new(&name[1..]), text(blob)?))
        })
        .collect()
}

/// What is where the stash would write: ignored and untracked files that Git
/// would overwrite, and anything in the place of a new file, but for files that
/// the restore itself deletes first. `base` is the commit it was made on.
fn in_the_way(
    reader: &Reader<'_>,
    base: &str,
    id: &str,
    new: &[Name],
) -> Result<InTheWay, GitError> {
    let changes = reader.changes_to(id)?;
    let mut found = reader.in_the_way_of(&changes)?;
    if new.is_empty() {
        return Ok(found);
    }
    // Git deletes a file only when it is still the one the stash was made on.
    let deleted = |records: Vec<Record>| -> HashSet<(Name, String, String)> {
        let gone = records.into_iter().filter(|r| r.new_mode == NO_FILE);
        gone.map(|r| (r.path, r.old_mode, r.old_id)).collect()
    };
    let then = deleted(reader.changes_between(base, id)?);
    let going: HashSet<Name> = deleted(changes)
        .intersection(&then)
        .map(|(name, _, _)| name.clone())
        .collect();
    for name in new.iter().filter(|name| reader.is_taken(name, &going)) {
        found.add(name.clone());
    }
    found.files.sort();
    Ok(found)
}

/// The question to put before the owner. It holds for this stash, wherever it
/// is in the list by then.
pub fn ask_to_delete(
    reader: &Reader<'_>,
    confirmations: &Confirmations,
    id: &str,
) -> Result<ToDelete, StashError> {
    let (_, stash) = find(reader, id)?;
    let description = format!(
        "Delete the stash {}? The changes in it are then gone from the list. Until Git cleans up, this brings it back: {}",
        stash.title,
        bring_back(&stash.commit, &stash.title)
    );
    let question = confirmations
        .ask(reader.path, action(id), state_of(&stash), description)
        .map_err(|e| failed(format!("Rook could not make a confirmation: {e}")))?;
    Ok(ToDelete { stash, question })
}

fn action(id: &str) -> Action {
    Action {
        kind: Dangerous::DeleteStash,
        target: id.into(),
    }
}

fn state_of(stash: &Stash) -> State {
    State::new(&[("stash", &stash.commit), ("title", &stash.title)])
}

/// Deletes a stash, only with the token of a question asked before.
pub fn delete(
    reader: &Reader<'_>,
    confirmations: &Confirmations,
    token: Option<&str>,
    id: &str,
) -> Result<Deleted, StashError> {
    let held = reader.git.hold(reader.path)?;
    let (_, stash) = find(reader, id)?;
    confirmations
        .check(token, reader.path, &action(id), &state_of(&stash))
        .map_err(GitError::Refused)?;
    // Git deletes only by position, so this comes straight before it.
    let (position, _) = find(reader, id)?;
    let args = Args::new("stash")
        .opt("drop")
        .name(format!("stash@{{{position}}}"));
    let ran = held.run(&args, options(reader));

    let after = Reader::new(reader.git, reader.path);
    let deleted = Deleted {
        commit: id.into(),
        bring_back: bring_back(id, &stash.title),
    };
    match ran {
        Ok(output) => match dropped(&output.stdout) {
            Some(commit) if commit == id => Ok(deleted),
            Some(other) => Err(put_back(&after, &held, &other)),
            None => Err(StashError::Unsure(odd("stash drop"))),
        },
        // A stop can come after the stash was gone.
        Err(e) => match find(&after, id) {
            Err(StashError::NoSuchStash) => Ok(deleted),
            Ok(_) => Err(e.into()),
            Err(_) => Err(StashError::Unsure(e)),
        },
    }
}

/// The commit in `Dropped stash@{0} (<commit>)`.
fn dropped(answer: &[u8]) -> Option<String> {
    let answer = std::str::from_utf8(answer).ok()?;
    let (_, commit) = answer.trim_end().strip_suffix(')')?.rsplit_once('(')?;
    let is_id = !commit.is_empty() && commit.bytes().all(|b| b.is_ascii_hexdigit());
    is_id.then(|| commit.to_string())
}

/// Another program added or deleted a stash between Rook's look and Git's own,
/// so Git deleted the wrong one. Its commit is still there.
fn put_back(reader: &Reader<'_>, held: &Held<'_>, other: &str) -> StashError {
    let entry = match commit(reader, other) {
        Ok(commit) => commit.entry,
        Err(why) => {
            return StashError::WrongOne {
                bring_back: bring_back(other, ""),
                why,
            };
        }
    };
    let args = Args::new("stash")
        .opt("store")
        .opt("--quiet")
        .opt_value("--message", &entry.title);
    // Not the owner's cancel: this must be done.
    match held.run(&args.name(other), options(reader)) {
        Ok(_) => StashError::Moved(Stash {
            commit: entry.id,
            title: entry.title,
            time: entry.time,
        }),
        Err(why) => StashError::WrongOne {
            bring_back: bring_back(other, &entry.title),
            why,
        },
    }
}

#[cfg(test)]
mod tests;
