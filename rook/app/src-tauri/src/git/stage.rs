//! Stages and unstages whole files, hunks and single lines. Only the index
//! changes, never a working file. The rules are in docs/rook-git.md.

use std::collections::HashSet;
use std::fmt;

use super::diff::{Content, FileDiff};
use super::index::PrivateIndex;
use super::patch::{Hunk, Line, LineKind, whole_file};
use super::read::{LINK, NO_FILE, Name, Reader, Record, SUBMODULE, index_entries, odd, text};
use super::run::{Args, GitError};
use super::status::{Area, Kind};

/// One line of a diff, by its place in `FileDiff`: the hunk, then the line in
/// it. The lines of `Content::RawText` count as hunk 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LineAt {
    pub hunk: usize,
    pub line: usize,
}

/// What the owner chose of the diff they saw.
#[derive(Clone, Copy, Debug)]
pub enum Pick<'a> {
    /// All of it, with a new name or mode.
    File,
    Hunk(usize),
    /// Added and removed lines. A changed line is one of each.
    Lines(&'a [LineAt]),
}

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
    NoLines,
    CutOff,
    KindChanged,
    Renamed,
    StoredDifferently,
    NotAChange,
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
                Why::NoLines => {
                    "This change has no lines to choose from: stage or unstage the whole file."
                }
                Why::CutOff => {
                    "This change is too long to show in full, so its lines can't be chosen: stage or unstage the whole file."
                }
                Why::KindChanged => {
                    "This is a link, or a file that became something else: stage or unstage it as a whole."
                }
                Why::Renamed => "This file has a new name: stage it as a whole.",
                Why::StoredDifferently => {
                    "Git stores other lines for this file than the ones on the disk: stage it as a whole."
                }
                Why::NotAChange => "Choose at least one line, and only added or removed ones.",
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
    // A new commit of a submodule that is recorded already is fine.
    let is_submodule = |mode: &Option<String>| mode.as_deref() == Some(SUBMODULE);
    if is_submodule(&seen.new_mode) && !is_submodule(&seen.old_mode) {
        return cannot(Why::NestedRepository);
    }
    if let (Some(Kind::Renamed), Some(from)) = (seen.change.unstaged, &seen.change.from) {
        forget(index, from)?;
    }
    if seen.new_mode.is_none() {
        // `--remove` would look at the disk, and fails when the file's folder
        // has become a link.
        return forget(index, &seen.path);
    }
    let args = Args::new("update-index").opt("--add").opt("--remove");
    index.change(&args.path(&seen.path))?;
    Ok(())
}

/// Back to what the last commit has.
fn unstage_file(index: &PrivateIndex, path: &Name, record: &Record) -> Result<(), StageError> {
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
    let is_link = |mode: &Option<String>| mode.as_deref() == Some(LINK);
    if seen.change.kind(seen.area) == Some(Kind::TypeChanged)
        || is_link(&seen.old_mode)
        || is_link(&seen.new_mode)
    {
        return cannot(Why::KindChanged);
    }
    match &seen.content {
        Content::Text { cut: true, .. } | Content::RawText { cut: true, .. } => cannot(Why::CutOff),
        Content::Text { hunks, .. } if hunks.is_empty() => cannot(Why::NoLines),
        Content::RawText { lines, .. } if lines.is_empty() => cannot(Why::NoLines),
        Content::Text { hunks, .. } => {
            let record = record.ok_or(StageError::Stale)?;
            tracked_lines(reader, index, seen, hunks, &record, pick)
        }
        Content::RawText { lines, .. } => untracked_lines(reader, index, &seen.path, lines, pick),
        _ => cannot(Why::NoLines),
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
    if area == Area::Unstaged && record.from.is_some() {
        return cannot(Why::Renamed);
    }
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
        return forget(index, &seen.path);
    }
    // The mode the index has now stays: it is not one of the lines.
    let (now, other) = match area {
        Area::Unstaged => (&record.old_mode, &record.new_mode),
        Area::Staged => (&record.new_mode, &record.old_mode),
    };
    let mode = if now == NO_FILE { other } else { now };
    let new = merged(&old, hunks, &staged).ok_or_else(|| odd("diff"))?;
    store(index, mode, &new, &seen.path)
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
        return cannot(Why::StoredDifferently);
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
        return cannot(Why::StoredDifferently);
    }
    let hunks = [Hunk {
        old_start: 0,
        old_lines: 0,
        new_start: 1,
        new_lines: stored.len() as u32,
        lines: stored,
        cut: false,
    }];
    let picked = picked(&changes(&hunks), pick)?;
    let new = merged(b"", &hunks, &picked).ok_or_else(|| odd("diff"))?;
    store(index, &mode, &new, path)
}

/// Every added and removed line.
fn changes(hunks: &[Hunk]) -> HashSet<LineAt> {
    let mut all = HashSet::new();
    for (hunk, lines) in hunks.iter().map(|hunk| &hunk.lines).enumerate() {
        for (line, _) in lines
            .iter()
            .enumerate()
            .filter(|(_, line)| line.kind != LineKind::Context)
        {
            all.insert(LineAt { hunk, line });
        }
    }
    all
}

fn picked(all: &HashSet<LineAt>, pick: Pick<'_>) -> Result<HashSet<LineAt>, StageError> {
    let picked: HashSet<LineAt> = match pick {
        Pick::File => all.clone(),
        Pick::Hunk(hunk) => all.iter().filter(|at| at.hunk == hunk).copied().collect(),
        Pick::Lines(lines) => lines.iter().copied().collect(),
    };
    if picked.is_empty() || !picked.is_subset(all) {
        return cannot(Why::NotAChange);
    }
    Ok(picked)
}

/// A line without its line break, and whether the file ends right after it.
type Piece<'a> = (&'a [u8], bool);

fn pieces(content: &[u8]) -> Vec<Piece<'_>> {
    if content.is_empty() {
        return Vec::new();
    }
    let whole = content.strip_suffix(b"\n");
    let mut pieces: Vec<Piece> = whole
        .unwrap_or(content)
        .split(|&b| b == b'\n')
        .map(|line| (line, false))
        .collect();
    if let (None, Some(last)) = (whole, pieces.last_mut()) {
        last.1 = true;
    }
    pieces
}

/// The older side of a diff with only the `wanted` changes made. None when the
/// hunks don't fit it line for line: then nothing may be guessed.
fn merged(old: &[u8], hunks: &[Hunk], wanted: &HashSet<LineAt>) -> Option<Vec<u8>> {
    let old = pieces(old);
    let mut new: Vec<Piece> = Vec::new();
    let mut next = 0;
    for (at, hunk) in hunks.iter().enumerate() {
        // Without old lines, Git gives the line before the hunk.
        let before = u32::from(hunk.old_lines > 0);
        let start = hunk.old_start.checked_sub(before)? as usize;
        new.extend(old.get(next..start)?);
        next = start;
        let mut block = Block::default();
        for (number, line) in hunk.lines.iter().enumerate() {
            let piece = (line.bytes.as_slice(), line.no_newline);
            if line.kind != LineKind::Added {
                if old.get(next) != Some(&piece) {
                    return None;
                }
                next += 1;
            }
            let is_wanted = wanted.contains(&LineAt {
                hunk: at,
                line: number,
            });
            match line.kind {
                LineKind::Context => {
                    block.end(&mut new);
                    new.push(piece);
                }
                LineKind::Removed => block.removed.push((piece, is_wanted)),
                LineKind::Added => block.added.push((piece, is_wanted)),
            }
        }
        block.end(&mut new);
    }
    new.extend(old.get(next..)?);

    // With Windows line endings, every other line ends in the `\r` of `\r\n`.
    let mut others = new.iter().filter(|(_, ends_file)| !ends_file).peekable();
    let crlf = others.peek().is_some() && others.all(|(line, _)| line.ends_with(b"\r"));
    let mut content = Vec::new();
    let last = new.len().saturating_sub(1);
    for (number, (line, ends_file)) in new.into_iter().enumerate() {
        content.extend_from_slice(line);
        // A line that is no longer the last one needs its line break.
        if number < last || !ends_file {
            if ends_file && crlf {
                content.push(b'\r');
            }
            content.push(b'\n');
        }
    }
    Some(content)
}

/// Changed lines with none unchanged between them, and whether each change is
/// wanted. Git lists the removed ones first.
#[derive(Default)]
struct Block<'a> {
    removed: Vec<(Piece<'a>, bool)>,
    added: Vec<(Piece<'a>, bool)>,
}

impl<'a> Block<'a> {
    /// The first wanted added line takes the place of the first wanted removed
    /// one, and so on; any left over follow the last of those. Otherwise
    /// changing the first of two lines would also swap them. Without a wanted
    /// removed line, the added ones go where the diff shows them: at the end.
    fn end(&mut self, new: &mut Vec<Piece<'a>>) {
        let removed = std::mem::take(&mut self.removed);
        let added = std::mem::take(&mut self.added);
        let mut added = added.iter().filter(|(_, wanted)| *wanted).map(|at| at.0);
        let last_wanted = removed.iter().rposition(|(_, wanted)| *wanted);
        for (number, (piece, wanted)) in removed.into_iter().enumerate() {
            if wanted {
                new.extend(added.next());
            } else {
                new.push(piece);
            }
            if Some(number) == last_wanted {
                new.extend(added.by_ref());
            }
        }
        new.extend(added);
    }
}

fn content(reader: &Reader<'_>, mode: &str, id: &str) -> Result<Vec<u8>, GitError> {
    if mode == NO_FILE {
        return Ok(Vec::new());
    }
    reader.read(&Args::new("cat-file").opt("blob").name(id))
}

/// The mode and content the private index has for exactly this file.
fn entry(index: &PrivateIndex, path: &Name) -> Result<(String, String), GitError> {
    let answer = index.read(&Args::new("ls-files").opt("--stage").opt("-z").path(path))?;
    let entries = index_entries(&answer, path)?;
    let entry = text(entries.first().ok_or_else(|| odd("entry"))?)?;
    let mut fields = entry.split(' ').map(String::from);
    fields.next().zip(fields.next()).ok_or_else(|| odd("entry"))
}

/// Stores exactly these bytes, past every filter: they are what Git stores.
/// `git apply` is not used, because it looks for a place nearby when a patch
/// does not fit, and settings can make it ignore or change whitespace.
fn store(index: &PrivateIndex, mode: &str, new: &[u8], path: &Name) -> Result<(), StageError> {
    let file = index.file(new)?;
    let args = Args::new("hash-object").opt("-w").opt("--no-filters");
    let id = text(index.change(&args.path(file))?.trim_ascii_end())?;
    enter(index, mode, &id, path)
}

fn enter(index: &PrivateIndex, mode: &str, id: &str, path: &Name) -> Result<(), StageError> {
    let args = Args::new("update-index").opt("--add");
    index.change(&args.index_entry(mode, id, path))?;
    Ok(())
}

fn forget(index: &PrivateIndex, path: &Name) -> Result<(), StageError> {
    let args = Args::new("update-index").opt("--force-remove").path(path);
    index.change(&args)?;
    Ok(())
}

#[cfg(test)]
mod tests;
