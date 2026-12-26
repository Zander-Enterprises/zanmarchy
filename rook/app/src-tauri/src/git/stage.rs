//! Stages and unstages whole files, hunks and single lines. Only the index
//! changes, never a working file. The rules are in docs/rook-git.md.

use std::collections::{HashMap, HashSet};
use std::fmt;

use super::diff::FileDiff;
use super::index::PrivateIndex;
use super::lines::{
    LineAt, NoPick, Pick, Shown, changes, content, is_kind_changed, merged, new_file, picked, shown,
};
use super::patch::{Hunk, Line, whole_file};
use super::read::{NO_FILE, Name, Reader, Record, SUBMODULE, index_entries, odd, text};
use super::replace::is_leftover;
use super::run::{Args, GitError};
use super::status::{Area, Change, Kind};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StageError {
    /// The file or the index is not what the owner saw: read it again.
    Stale,
    Cannot(Why),
    Git(GitError),
}

/// Why Rook does not do it, although nothing went wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Conflicted,
    NestedRepository,
    Lines(NoPick),
}

impl fmt::Display for StageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let why = match self {
            StageError::Stale => {
                "This file has changed since it was shown, so nothing was done: look at it again."
            }
            StageError::Git(e) => return write!(f, "{e}"),
            StageError::Cannot(why) => match why {
                Why::Conflicted => {
                    "This file is in conflict: settle the conflict before you stage it."
                }
                Why::NestedRepository => {
                    "This folder is a repository of its own. Git would record only its commit, not its files: add it in a terminal, with `git submodule add`, if you want that."
                }
                Why::Lines(NoPick::NoLines) => {
                    "This change has no lines to choose from: stage or unstage the whole file."
                }
                Why::Lines(NoPick::CutOff) => {
                    "This change is too long to show in full, so its lines can't be chosen: stage or unstage the whole file."
                }
                Why::Lines(NoPick::KindChanged) => {
                    "This is a link, or a file that became something else: stage or unstage it as a whole."
                }
                Why::Lines(NoPick::Renamed) => "This file has a new name: stage it as a whole.",
                Why::Lines(NoPick::StoredDifferently) => {
                    "Git stores other lines for this file than the ones on the disk: stage it as a whole."
                }
                Why::Lines(NoPick::NotAChange) => {
                    "Choose at least one line, and only added or removed ones."
                }
            },
        };
        f.write_str(why)
    }
}

impl std::error::Error for StageError {}

impl From<GitError> for StageError {
    fn from(e: GitError) -> StageError {
        StageError::Git(e)
    }
}

impl From<NoPick> for StageError {
    fn from(why: NoPick) -> StageError {
        StageError::Cannot(Why::Lines(why))
    }
}

fn cannot<T>(why: Why) -> Result<T, StageError> {
    Err(StageError::Cannot(why))
}

/// Stages what was picked of an unstaged diff, or unstages what was picked of a
/// staged one. `seen` is the diff the owner chose from.
pub fn carry_over(reader: &Reader<'_>, seen: &FileDiff, pick: Pick<'_>) -> Result<(), StageError> {
    if seen.change.conflict.is_some() {
        return cannot(Why::Conflicted);
    }
    // From here to `keep`, no other Git can change the index.
    let index = PrivateIndex::take(reader)?;
    let record = as_seen(reader, seen)?;
    match (pick, seen.area) {
        (Pick::File, Area::Unstaged) => stage_file(&index, seen)?,
        (Pick::File, Area::Staged) => {
            unstage_file(&index, &seen.path, &record.ok_or(StageError::Stale)?)?;
        }
        _ => change_lines(reader, &index, seen, record, pick)?,
    }
    if seen.area == Area::Unstaged {
        // Git read the working file by itself, and nothing locks that. Only
        // when it is the same before and after was it the one that was seen.
        as_seen(reader, seen)?;
    }
    Ok(index.keep()?)
}

/// Why this diff can't be staged as a whole, as far as it says so itself.
pub fn no_file(seen: &FileDiff) -> Option<StageError> {
    if seen.change.conflict.is_some() {
        return Some(StageError::Cannot(Why::Conflicted));
    }
    // A new commit of a submodule that is recorded already is fine.
    let is_submodule = |mode: &Option<String>| mode.as_deref() == Some(SUBMODULE);
    let is_new = is_submodule(&seen.new_mode) && !is_submodule(&seen.old_mode);
    (seen.area == Area::Unstaged && is_new).then_some(StageError::Cannot(Why::NestedRepository))
}

/// Why no hunk or line of this diff can be picked, as far as it says so itself.
pub fn no_lines(seen: &FileDiff) -> Option<StageError> {
    if seen.change.conflict.is_some() {
        return Some(StageError::Cannot(Why::Conflicted));
    }
    if is_kind_changed(seen) {
        return Some(NoPick::KindChanged.into());
    }
    if let Err(why) = shown(seen) {
        return Some(why.into());
    }
    let is_renamed = seen.area == Area::Unstaged && seen.from.is_some();
    is_renamed.then_some(NoPick::Renamed.into())
}

/// How many names one call of Git gets, since it can't take any number.
const NAMES_AT_ONCE: usize = 200;

/// Stages all of `seen`, the files the owner was shown, as they are now. It
/// returns those it left out: files in conflict, repositories of their own, and
/// files that a Rook which was killed left. Any other file stays unstaged too.
///
/// `open` is what the owner was shown line by line: nothing is staged if that
/// file isn't the same any more. Of the others they saw only the names.
pub fn stage_all(
    reader: &Reader<'_>,
    seen: &[Change],
    open: &[FileDiff],
) -> Result<Vec<Name>, StageError> {
    let index = PrivateIndex::take(reader)?;
    check_listed(reader, seen, open)?;
    let (mut left_out, mut gone, mut there) = (Vec::new(), Vec::new(), Vec::new());
    for change in seen {
        if is_left_out(change) {
            left_out.push(change.path.clone());
            continue;
        }
        match change.unstaged {
            None => {}
            Some(Kind::Deleted) => gone.push(&change.path),
            Some(Kind::Renamed) => {
                gone.extend(&change.from);
                there.push(&change.path);
            }
            Some(_) => there.push(&change.path),
        }
    }
    // First those that are gone: a folder may have taken a file's place.
    for names in gone.chunks(NAMES_AT_ONCE) {
        let args = Args::new("update-index").opt("--force-remove");
        index.change(&names.iter().fold(args, |args, name| args.path(name)))?;
    }
    for names in there.chunks(NAMES_AT_ONCE) {
        let args = Args::new("update-index").opt("--add").opt("--remove");
        index.change(&names.iter().fold(args, |args, name| args.path(name)))?;
    }
    // Nothing locks the working files: see `carry_over`.
    for diff in open {
        as_seen(reader, diff)?;
    }
    index.keep()?;
    Ok(left_out)
}

/// Unstages all of `seen`, the files the owner was shown, as they are now. It
/// returns those it left out: files in conflict, repositories of their own, and
/// files that a Rook which was killed left. Any other staged file is unstaged.
///
/// `open` is what the owner was shown line by line: nothing is unstaged if that
/// file isn't the same any more. Of the others they saw only the names.
pub fn unstage_all(
    reader: &Reader<'_>,
    seen: &[Change],
    open: &[FileDiff],
) -> Result<Vec<Name>, StageError> {
    let index = PrivateIndex::take(reader)?;
    check_listed(reader, seen, open)?;
    let mut left_out = Vec::new();
    for change in seen {
        if change.staged.is_none() {
            continue;
        }
        if is_left_out(change) {
            left_out.push(change.path.clone());
            continue;
        }
        let record = reader
            .fingerprinted(change, Area::Staged)?
            .and_then(|(_, record)| record)
            .ok_or(StageError::Stale)?;
        unstage_file(&index, &change.path, &record)?;
    }
    index.keep()?;
    Ok(left_out)
}

/// Refuses when a file of the list, or the open one, is not as it was shown.
fn check_listed(reader: &Reader<'_>, seen: &[Change], open: &[FileDiff]) -> Result<(), StageError> {
    let status = reader.status()?;
    let now: HashMap<&Name, &Change> = status.changes.iter().map(|c| (&c.path, c)).collect();
    let mut shown = seen.iter().chain(open.iter().map(|diff| &diff.change));
    if shown.any(|change| now.get(&change.path) != Some(&change)) {
        return Err(StageError::Stale);
    }
    for diff in open {
        as_seen(reader, diff)?;
    }
    Ok(())
}

/// Whether "Stage all" and "Unstage all" leave this one to the owner.
fn is_left_out(change: &Change) -> bool {
    // Git ends the name of an untracked repository with a `/`. The other case
    // took the place of a file.
    let is_repository = change.path.bytes().ends_with(b"/")
        || change.submodule && change.unstaged == Some(Kind::TypeChanged);
    change.conflict.is_some() || is_repository || is_leftover(&change.path)
}

/// Git's record of the change, if it is still the one that was seen.
fn as_seen(reader: &Reader<'_>, seen: &FileDiff) -> Result<Option<Record>, StageError> {
    match reader.fingerprinted(&seen.change, seen.area)? {
        Some((now, record)) if now == seen.fingerprint => Ok(record),
        _ => Err(StageError::Stale),
    }
}

/// `update-index` takes exactly the named file. `add` and `reset` would also
/// take the files of a folder that has the same name.
fn stage_file(index: &PrivateIndex, seen: &FileDiff) -> Result<(), StageError> {
    if let Some(why) = no_file(seen) {
        return Err(why);
    }
    if let (Some(Kind::Renamed), Some(from)) = (seen.change.unstaged, &seen.change.from) {
        forget(index, from)?;
    }
    if seen.new_mode.is_none() {
        // `--remove` would look at the disk, and fails when the file's folder
        // has become a link.
        return Ok(forget(index, &seen.path)?);
    }
    let args = Args::new("update-index").opt("--add").opt("--remove");
    index.change(&args.path(&seen.path))?;
    Ok(())
}

/// Back to what the last commit has.
pub(super) fn unstage_file(
    index: &PrivateIndex,
    path: &Name,
    record: &Record,
) -> Result<(), GitError> {
    if record.old_mode == NO_FILE || record.from.is_some() {
        forget(index, path)?;
    }
    if record.old_mode != NO_FILE {
        let old_path = record.from.as_ref().unwrap_or(path);
        enter(index, &record.old_mode, &record.old_id, old_path)?;
    }
    Ok(())
}

fn change_lines(
    reader: &Reader<'_>,
    index: &PrivateIndex,
    seen: &FileDiff,
    record: Option<Record>,
    pick: Pick<'_>,
) -> Result<(), StageError> {
    if let Some(why) = no_lines(seen) {
        return Err(why);
    }
    match shown(seen)? {
        Shown::Hunks(hunks) => {
            let record = record.ok_or(StageError::Stale)?;
            tracked_lines(reader, index, seen, hunks, &record, pick)
        }
        Shown::New(lines) => untracked_lines(reader, index, &seen.path, lines, pick),
    }
}

/// Works out the file the index should hold from the older side of the diff
/// and those changes that end up staged. For unstaging these are all the
/// changes that were not picked, which makes it the opposite of staging.
fn tracked_lines(
    reader: &Reader<'_>,
    index: &PrivateIndex,
    seen: &FileDiff,
    hunks: &[Hunk],
    record: &Record,
    pick: Pick<'_>,
) -> Result<(), StageError> {
    let area = seen.area;
    let all = changes(hunks);
    let picked = picked(&all, pick)?;
    let old = content(reader, &record.old_mode, &record.old_id)?;
    let staged: HashSet<LineAt> = match area {
        Area::Unstaged => picked,
        Area::Staged => {
            // The hunks must lead exactly to what is in the index now.
            let now = content(reader, &record.new_mode, &record.new_id)?;
            if merged(&old, hunks, &all) != Some(now) {
                return Err(odd("diff").into());
            }
            all.difference(&picked).copied().collect()
        }
    };
    let is_there = if staged.is_empty() {
        record.old_mode != NO_FILE
    } else {
        staged.len() < all.len() || record.new_mode != NO_FILE
    };
    if !is_there {
        return Ok(forget(index, &seen.path)?);
    }
    // The mode the index has now stays: it is not one of the lines.
    let (now, other) = match area {
        Area::Unstaged => (&record.old_mode, &record.new_mode),
        Area::Staged => (&record.new_mode, &record.old_mode),
    };
    let mode = if now == NO_FILE { other } else { now };
    let new = merged(&old, hunks, &staged).ok_or_else(|| odd("diff"))?;
    Ok(store(index, mode, &new, &seen.path)?)
}

/// Git has no diff of an untracked file. So Git first adds the whole file to
/// the private index, which gives its mode and the lines as Git stores them.
fn untracked_lines(
    reader: &Reader<'_>,
    index: &PrivateIndex,
    path: &Name,
    shown: &[Line],
    pick: Pick<'_>,
) -> Result<(), StageError> {
    index.change(&Args::new("update-index").opt("--add").path(path))?;
    let (mode, id) = entry(index, path)?;
    let blob = content(reader, &mode, &id)?;
    let Some((stored, false)) = whole_file(&blob) else {
        return Err(NoPick::StoredDifferently.into());
    };
    // Line endings may have been evened out. With any other difference, the
    // line that was picked may be another one here.
    let same = |stored: &Line, shown: &Line| {
        let without_cr = shown.bytes.strip_suffix(b"\r");
        stored.no_newline == shown.no_newline
            && (stored.bytes == shown.bytes || Some(stored.bytes.as_slice()) == without_cr)
    };
    let mut pairs = stored.iter().zip(shown);
    if stored.len() != shown.len() || !pairs.all(|(stored, shown)| same(stored, shown)) {
        return Err(NoPick::StoredDifferently.into());
    }
    let hunks = [new_file(stored)];
    let picked = picked(&changes(&hunks), pick)?;
    let new = merged(b"", &hunks, &picked).ok_or_else(|| odd("diff"))?;
    Ok(store(index, &mode, &new, path)?)
}

/// The mode and content the private index has for exactly this file.
pub(super) fn entry(index: &PrivateIndex, path: &Name) -> Result<(String, String), GitError> {
    let answer = index.read(&Args::new("ls-files").opt("--stage").opt("-z").path(path))?;
    let entries = index_entries(&answer, path)?;
    let entry = text(entries.first().ok_or_else(|| odd("entry"))?)?;
    let mut fields = entry.split(' ').map(String::from);
    fields.next().zip(fields.next()).ok_or_else(|| odd("entry"))
}

/// Stores exactly these bytes, past every filter: they are what Git stores.
/// `git apply` is not used, because it looks for a place nearby when a patch
/// does not fit, and settings can make it ignore or change whitespace.
pub(super) fn store(
    index: &PrivateIndex,
    mode: &str,
    new: &[u8],
    path: &Name,
) -> Result<(), GitError> {
    let file = index.file(new)?;
    let args = Args::new("hash-object").opt("-w").opt("--no-filters");
    let id = text(index.change(&args.path(file))?.trim_ascii_end())?;
    enter(index, mode, &id, path)
}

/// Records content that Git has already. Every entry of a file in conflict goes.
pub(super) fn enter(
    index: &PrivateIndex,
    mode: &str,
    id: &str,
    path: &Name,
) -> Result<(), GitError> {
    let args = Args::new("update-index").opt("--add");
    index.change(&args.index_entry(mode, id, path))?;
    Ok(())
}

pub(super) fn forget(index: &PrivateIndex, path: &Name) -> Result<(), GitError> {
    let args = Args::new("update-index").opt("--force-remove").path(path);
    index.change(&args)?;
    Ok(())
}

#[cfg(test)]
mod tests;
