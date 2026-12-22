//! Picks single lines of a diff and works out the file with only those changes.
//! `stage` and `discard` share it. The rules are in docs/rook-git.md.

use std::collections::HashSet;

use serde::Deserialize;

use super::diff::{Content, FileDiff};
use super::patch::{Hunk, Line, LineKind};
use super::read::{LINK, NO_FILE, Reader};
use super::run::{Args, GitError};
use super::status::Kind;

/// One line of a diff, by its place in `FileDiff`: the hunk, then the line in
/// it. The lines of `Content::RawText` count as hunk 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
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

/// Why single lines can't be picked. `stage` and `discard` each say in their
/// own words what to do instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoPick {
    NoLines,
    CutOff,
    KindChanged,
    Renamed,
    StoredDifferently,
    NotAChange,
}

/// The lines of a diff to pick from.
pub(super) enum Shown<'a> {
    Hunks(&'a [Hunk]),
    /// Of an untracked file, as they are on the disk.
    New(&'a [Line]),
}

pub(super) fn is_kind_changed(seen: &FileDiff) -> bool {
    let is_link = |mode: &Option<String>| mode.as_deref() == Some(LINK);
    seen.change.kind(seen.area) == Some(Kind::TypeChanged)
        || is_link(&seen.old_mode)
        || is_link(&seen.new_mode)
}

pub(super) fn shown(seen: &FileDiff) -> Result<Shown<'_>, NoPick> {
    match &seen.content {
        Content::Text { cut: true, .. } | Content::RawText { cut: true, .. } => Err(NoPick::CutOff),
        Content::Text { hunks, .. } if !hunks.is_empty() => Ok(Shown::Hunks(hunks)),
        Content::RawText { lines, .. } if !lines.is_empty() => Ok(Shown::New(lines)),
        _ => Err(NoPick::NoLines),
    }
}

/// The hunk that adds a whole new file.
pub(super) fn new_file(lines: Vec<Line>) -> Hunk {
    Hunk {
        old_start: 0,
        old_lines: 0,
        new_start: 1,
        new_lines: u32::try_from(lines.len()).unwrap_or(u32::MAX),
        lines,
        cut: false,
    }
}

/// Every added and removed line.
pub(super) fn changes(hunks: &[Hunk]) -> HashSet<LineAt> {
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

pub(super) fn picked(all: &HashSet<LineAt>, pick: Pick<'_>) -> Result<HashSet<LineAt>, NoPick> {
    let picked: HashSet<LineAt> = match pick {
        Pick::File => all.clone(),
        Pick::Hunk(hunk) => all.iter().filter(|at| at.hunk == hunk).copied().collect(),
        Pick::Lines(lines) => lines.iter().copied().collect(),
    };
    if picked.is_empty() || !picked.is_subset(all) {
        return Err(NoPick::NotAChange);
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
pub(super) fn merged(old: &[u8], hunks: &[Hunk], wanted: &HashSet<LineAt>) -> Option<Vec<u8>> {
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

/// What Git stores under an id, past every filter. Empty for a file that is
/// not there.
pub(super) fn content(reader: &Reader<'_>, mode: &str, id: &str) -> Result<Vec<u8>, GitError> {
    if mode == NO_FILE {
        return Ok(Vec::new());
    }
    reader.read(&Args::new("cat-file").opt("blob").name(id))
}
