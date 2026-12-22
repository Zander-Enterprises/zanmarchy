//! Discards changes that were never committed: whole files, hunks and single
//! lines. It always asks first and puts a copy in the Trash. In doubt it
//! stops and changes nothing. The rules are in docs/rook-git.md.

use std::collections::HashSet;
use std::fmt;
use std::io::{self, Read};

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::confirm::{Action, Confirmations, Dangerous, Question, State};
use super::diff::{FILE_LIMIT, FileDiff};
use super::index::PrivateIndex;
use super::lines::{
    LineAt, NoPick, Pick, Shown, changes, content, is_kind_changed, merged, new_file, picked, shown,
};
use super::read::{
    NO_FILE, Name, Reader, Record, SUBMODULE, failed, first_lines, hex, list, odd, text,
};
use super::replace::{After, OldGit, Planned, Ready, attributes_change};
use super::run::{Args, GitError, KNOWS_ATTR_SOURCE};
use super::stage::{forget, store, unstage_file};
use super::status::{Area, Kind, Operation, Status};
use super::trash::{Copied, Found, Trash, TrashError, copy_then_change, look, open_plain};

/// What the owner chose of one file, from the diff they saw. An unstaged diff
/// goes back to what is staged, a staged one to the last commit.
#[derive(Clone, Copy, Debug)]
pub struct Choice<'a> {
    pub seen: &'a FileDiff,
    pub pick: Pick<'a>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiscardError {
    NothingChosen,
    /// The file is not what the owner saw: read it again.
    Stale(Name),
    Cannot {
        path: Name,
        why: Why,
    },
    /// No copy, so nothing was changed.
    Trash(TrashError),
    /// It stopped before the first file was changed.
    NotChanged(String),
    /// Some files are discarded, and the others are as they were.
    Partly(Box<Partly>),
    Git(GitError),
}

/// Why Rook does not do it, although nothing went wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Conflicted,
    /// A `.gitattributes` was chosen, and this other file is in conflict.
    AttributesInConflict,
    /// The file is a `.gitattributes`, and this Git is too old to discard it
    /// together with others.
    OldGit,
    Submodule,
    /// Something Git does not know about has the place of a file to bring back.
    InTheWay,
    /// Git was told to stop tracking the file, and it is still there.
    KeptOnDisk,
    /// Git was told not to look at the file, so later changes would go unseen.
    NotLookedAt,
    /// Staged changes were chosen, and the file has later ones too.
    AlsoUnstaged,
    HalfFinished(Operation),
    /// Lines were chosen, and the whole file is gone.
    Gone,
    Lines(NoPick),
    Twice,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Partly {
    pub done: Vec<Name>,
    pub copies: Vec<Copied>,
    pub why: String,
}

impl fmt::Display for DiscardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (path, why) = match self {
            DiscardError::NothingChosen => return f.write_str("Choose what to discard first."),
            DiscardError::Stale(path) => {
                return write!(
                    f,
                    "{} has changed since it was shown, so nothing was discarded: look at it again.",
                    path.shown()
                );
            }
            DiscardError::Cannot { path, why } => (path, why),
            DiscardError::Trash(e) => return write!(f, "{e}"),
            DiscardError::NotChanged(why) => {
                return write!(
                    f,
                    "Nothing was discarded, but a copy may be in the Trash already. {why}"
                );
            }
            DiscardError::Partly(partly) => return write!(f, "{partly}"),
            DiscardError::Git(e) => return write!(f, "{e}"),
        };
        write!(f, "Nothing was discarded, because of {}: ", path.shown())?;
        f.write_str(match why {
            Why::Conflicted => "it is in conflict. Settle the conflict first.",
            Why::AttributesInConflict => {
                "it is in conflict, and until that is settled, Rook can't discard changes to a .gitattributes file. Settle the conflict first."
            }
            Why::OldGit => {
                return write!(
                    f,
                    "it can decide how the other files are written, and for that Rook needs Git {KNOWS_ATTR_SOURCE} or newer. Update Git, or discard this file alone first."
                );
            }
            Why::Submodule => {
                "it is a repository of its own, and work inside it could be lost. Use a terminal in that folder."
            }
            Why::InTheWay => {
                "something else is in the place of a file that would come back, or of a folder above it. Git may be ignoring it. Move it somewhere else first."
            }
            Why::KeptOnDisk => {
                "Git was told to stop tracking it, but the file is still here. Unstage it, and Git tracks the file as it is now."
            }
            Why::NotLookedAt => {
                "Git was told not to look at it, so you could lose changes in it that nothing shows. Run `git update-index --no-assume-unchanged --no-skip-worktree` for it in a terminal first."
            }
            Why::AlsoUnstaged => {
                "it was changed again after it was staged. Discard or stage the later changes first."
            }
            Why::HalfFinished(operation) => {
                return write!(
                    f,
                    "a {operation} is half finished here, and its staged changes belong to it. Finish or stop it first."
                );
            }
            Why::Gone => "it was deleted. Bring it back as a whole.",
            Why::Lines(NoPick::NoLines) => {
                "it has no lines to choose from. Discard the whole file."
            }
            Why::Lines(NoPick::CutOff) => {
                "its changes are too long to show in full, so its lines can't be chosen. Discard the whole file."
            }
            Why::Lines(NoPick::KindChanged) => {
                "it is a link, or a file that became something else. Discard it as a whole."
            }
            Why::Lines(NoPick::Renamed) => "it has a new name. Discard it as a whole.",
            Why::Lines(NoPick::StoredDifferently) => {
                "Git stores other lines for it than the ones on the disk. Discard it as a whole."
            }
            Why::Lines(NoPick::NotAChange) => {
                "choose at least one line, and only added or removed ones."
            }
            Why::Twice => "it was chosen more than once. Discard one part after the other.",
        })
    }
}

impl fmt::Display for Partly {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Rook stopped in the middle. {}\n\nThese are discarded, and the others are as they were:\n{}",
            self.why,
            list(&self.done, false)
        )?;
        if !self.copies.is_empty() {
            let copies: Vec<&Name> = self.copies.iter().map(|copy| &copy.copy).collect();
            write!(
                f,
                "\n\nThe files as they were before are in the Trash:\n{}",
                list(&copies, false)
            )?;
        }
        Ok(())
    }
}

impl std::error::Error for DiscardError {}

impl From<GitError> for DiscardError {
    fn from(e: GitError) -> DiscardError {
        DiscardError::Git(e)
    }
}

impl From<OldGit> for DiscardError {
    fn from(OldGit(path): OldGit) -> DiscardError {
        DiscardError::Cannot {
            path,
            why: Why::OldGit,
        }
    }
}

impl From<TrashError> for DiscardError {
    fn from(e: TrashError) -> DiscardError {
        DiscardError::Trash(e)
    }
}

/// One file in the question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Asked {
    pub path: Name,
    /// Git has no version of it, so the copy in the Trash is the only one left.
    pub never_in_git: bool,
    /// The file itself goes, not only some of its lines.
    pub goes: bool,
}

/// What the owner is asked before anything is discarded.
#[derive(Clone, Debug)]
pub struct ToDiscard {
    /// All of them. The question's text names only the first ones.
    pub files: Vec<Asked>,
    pub question: Question,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Discarded {
    /// Every file that was changed, brought back or removed.
    pub files: Vec<Name>,
    pub copies: Vec<Copied>,
}

/// What becomes of the index. Only a staged choice changes staged content.
#[derive(Debug)]
enum Entry {
    Stays,
    Forget,
    /// Back to the last commit.
    Unstage(Record),
    Lines {
        mode: String,
        bytes: Vec<u8>,
    },
}

/// All that one choice does. Making it changes nothing.
#[derive(Debug)]
struct Plan {
    path: Name,
    files: Vec<Planned>,
    entry: Entry,
    /// Git has no older version of the file.
    is_new: bool,
    /// How many lines were chosen. None for the whole file.
    lines: Option<usize>,
}

impl Plan {
    fn goes(&self) -> bool {
        self.files
            .iter()
            .any(|file| file.name == self.path && matches!(file.after, After::Gone))
    }
}

/// The question to put before the owner. It holds for exactly these choices,
/// while every file is as it is now.
pub fn ask_to_discard(
    reader: &Reader<'_>,
    confirmations: &Confirmations,
    choices: &[Choice<'_>],
) -> Result<ToDiscard, DiscardError> {
    let plans = plan_all(reader, choices)?;
    let files = plans.iter().map(|plan| Asked {
        path: plan.path.clone(),
        never_in_git: plan.is_new,
        goes: plan.goes(),
    });
    let question = confirmations
        .ask(
            reader.path,
            action(choices),
            state_of(choices, &plans),
            describe(choices, &plans),
        )
        .map_err(|e| failed(format!("Rook could not make a confirmation: {e}")))?;
    Ok(ToDiscard {
        files: files.collect(),
        question,
    })
}

/// Discards what was chosen, only with the token of a question asked before, and
/// only while every file is as it was then. Copies go to the Trash first.
pub fn discard(
    reader: &Reader<'_>,
    trash: &Trash,
    confirmations: &Confirmations,
    token: Option<&str>,
    choices: &[Choice<'_>],
) -> Result<Discarded, DiscardError> {
    // From here to the end, no other Git can change the index, and Rook makes
    // no other change.
    let index = PrivateIndex::take(reader)?;
    let check = |state: &State| {
        confirmations
            .check(token, reader.path, &action(choices), state)
            .map_err(GitError::Refused)
    };
    let plans = match plan_all(reader, choices) {
        Ok(plans) => plans,
        Err(DiscardError::Stale(path)) => {
            // Uses the token up, and says what is wrong with it.
            check(&State::new(&[("changed", &hex(path.bytes()))]))?;
            return Err(DiscardError::Stale(path));
        }
        Err(e) => return Err(e),
    };
    check(&state_of(choices, &plans))?;

    // Everything that can fail comes before the first change: the new index,
    // the new files next to the old ones, and the copies.
    for plan in &plans {
        change_index(&index, plan)?;
    }
    let files: Vec<&Planned> = plans.iter().flat_map(|plan| &plan.files).collect();
    let attributes = if attributes_change(reader, &files)? {
        // The copy of the index now has what every file goes back to.
        let tree = index.change(&Args::new("write-tree"))?;
        Some(text(tree.trim_ascii_end())?)
    } else {
        None
    };
    let ready = files
        .iter()
        .map(|file| Ready::make(reader, file, attributes.as_deref()))
        .collect::<Result<Vec<_>, _>>()?;
    let before: Vec<(Name, Found)> = files
        .iter()
        .map(|file| (file.name.clone(), file.found.clone()))
        .collect();
    let copies = copy_then_change(index.held(), trash, reader, &before, |copies| {
        swap_all(&ready, copies)?;
        Ok::<_, DiscardError>(copies.to_vec())
    })?;

    let names: Vec<Name> = files.iter().map(|file| file.name.clone()).collect();
    if plans.iter().any(|plan| !matches!(plan.entry, Entry::Stays))
        && let Err(e) = index.keep()
    {
        return Err(DiscardError::Partly(Box::new(Partly {
            done: names,
            copies,
            why: format!("The files are done, but what was staged still shows as staged. {e}"),
        })));
    }
    Ok(Discarded {
        files: names,
        copies,
    })
}

fn swap_all(ready: &[Ready<'_>], copies: &[Copied]) -> Result<(), DiscardError> {
    let mut done = Vec::new();
    for file in ready {
        let Err(stopped) = file.swap() else {
            done.push(file.name().clone());
            continue;
        };
        if stopped.is_changed {
            done.push(file.name().clone());
        }
        let why = format!("{}: {}", file.name().shown(), stopped.why);
        return Err(if done.is_empty() {
            DiscardError::NotChanged(why)
        } else {
            DiscardError::Partly(Box::new(Partly {
                done,
                copies: copies.to_vec(),
                why,
            }))
        });
    }
    Ok(())
}

fn plan_all(reader: &Reader<'_>, choices: &[Choice<'_>]) -> Result<Vec<Plan>, DiscardError> {
    if choices.is_empty() {
        return Err(DiscardError::NothingChosen);
    }
    // A new status, not the owner's: a file that Git has come to ignore is not
    // in it any more, and is then never touched.
    let status = reader.status()?;
    let changes = choices.iter().map(|choice| &choice.seen.change);
    let touched = changes.flat_map(|change| [Some(&change.path), change.from.as_ref()]);
    if let Some(name) = reader.not_looked_at(&touched.flatten().collect())?.first() {
        return cannot(name, Why::NotLookedAt);
    }
    let mut names = HashSet::new();
    let mut plans = Vec::new();
    for choice in choices {
        let plan = plan(reader, &status, choice)?;
        for file in &plan.files {
            if !names.insert(file.name.clone()) {
                return cannot(&file.name, Why::Twice);
            }
        }
        plans.push(plan);
    }
    let files: Vec<&Planned> = plans.iter().flat_map(|plan| &plan.files).collect();
    if attributes_change(reader, &files)?
        && let Some(change) = status.changes.iter().find(|c| c.conflict.is_some())
    {
        // Git can't make the tree with the attributes from such an index.
        return cannot(&change.path, Why::AttributesInConflict);
    }
    Ok(plans)
}

fn cannot<T>(path: &Name, why: Why) -> Result<T, DiscardError> {
    Err(DiscardError::Cannot {
        path: path.clone(),
        why,
    })
}

fn plan(reader: &Reader<'_>, status: &Status, choice: &Choice<'_>) -> Result<Plan, DiscardError> {
    let seen = choice.seen;
    let path = &seen.path;
    if seen.change.conflict.is_some() {
        return cannot(path, Why::Conflicted);
    }
    let is_submodule = |mode: &Option<String>| mode.as_deref() == Some(SUBMODULE);
    // Git puts a `/` after an untracked repository's folder.
    if seen.change.submodule
        || is_submodule(&seen.old_mode)
        || is_submodule(&seen.new_mode)
        || path.bytes().ends_with(b"/")
    {
        return cannot(path, Why::Submodule);
    }
    if !status.changes.contains(&seen.change) {
        return Err(DiscardError::Stale(path.clone()));
    }
    if seen.area == Area::Staged {
        // Git tracks it no more, and does not ignore it either.
        if seen.change.unstaged == Some(Kind::Untracked) {
            return cannot(path, Why::KeptOnDisk);
        }
        // The file on the disk must be the staged one, or later changes would
        // go too.
        if seen.change.unstaged.is_some() {
            return cannot(path, Why::AlsoUnstaged);
        }
        if let Some(operation) = status.operation.filter(|op| *op != Operation::Bisect) {
            return cannot(path, Why::HalfFinished(operation));
        }
    }
    let record = match reader.fingerprinted(&seen.change, seen.area)? {
        Some((now, record)) if now == seen.fingerprint => record,
        _ => return Err(DiscardError::Stale(path.clone())),
    };
    match choice.pick {
        Pick::File => whole(reader, seen, record),
        pick => lines(reader, seen, record, pick),
    }
}

/// The whole file goes back to what is staged, or to the last commit.
fn whole(
    reader: &Reader<'_>,
    seen: &FileDiff,
    record: Option<Record>,
) -> Result<Plan, DiscardError> {
    let path = &seen.path;
    let mut plan = Plan {
        path: path.clone(),
        files: Vec::new(),
        entry: Entry::Stays,
        // Kept after `git rm --cached`, the last commit still has it.
        is_new: seen.change.staged != Some(Kind::Deleted),
        lines: None,
    };
    let Some(record) = record else {
        // Git does not track it.
        plan.files.push(present(reader, path, After::Gone)?);
        return Ok(plan);
    };
    plan.is_new = record.old_mode == NO_FILE;
    let back = After::Stored {
        mode: record.old_mode.clone(),
        id: record.old_id.clone(),
    };
    if let Some(from) = &record.from {
        plan.files.push(present(reader, path, After::Gone)?);
        plan.files.push(absent(reader, from, back, seen.area)?);
    } else if plan.is_new {
        plan.files.push(present(reader, path, After::Gone)?);
    } else if record.new_mode == NO_FILE {
        plan.files.push(absent(reader, path, back, seen.area)?);
    } else {
        plan.files.push(present(reader, path, back)?);
    }
    let is_only_announced = plan.is_new || record.from.is_some();
    plan.entry = match seen.area {
        Area::Staged => Entry::Unstage(record),
        // `git add --intent-to-add` made an entry without content. Without it,
        // the file would show as deleted.
        Area::Unstaged if is_only_announced => Entry::Forget,
        Area::Unstaged => Entry::Stays,
    };
    Ok(plan)
}

/// A file that must be there now.
fn present(reader: &Reader<'_>, name: &Name, after: After) -> Result<Planned, DiscardError> {
    let found = find(reader, name)?;
    match found {
        Found::Nothing => Err(DiscardError::Stale(name.clone())),
        Found::Other => cannot(name, Why::InTheWay),
        Found::File { .. } | Found::Link(_) => Ok(Planned {
            name: name.clone(),
            found,
            after,
        }),
    }
}

/// A file that comes back. Whatever is in its place may be one that Git
/// ignores, which no status shows.
fn absent(
    reader: &Reader<'_>,
    name: &Name,
    after: After,
    area: Area,
) -> Result<Planned, DiscardError> {
    match (find(reader, name)?, area) {
        (found @ Found::Nothing, _) => Ok(Planned {
            name: name.clone(),
            found,
            after,
        }),
        // As after `git rm --cached`.
        (Found::File { .. } | Found::Link(_), Area::Staged) => cannot(name, Why::KeptOnDisk),
        _ => cannot(name, Why::InTheWay),
    }
}

fn find(reader: &Reader<'_>, name: &Name) -> Result<Found, DiscardError> {
    let not_read = |e| failed(format!("Rook could not read {}: {e}", name.shown()));
    Ok(look(reader, name).map_err(not_read)?)
}

/// Only the chosen lines go. The result is worked out from the lines that were
/// shown, as for staging, and never from a place that looks alike.
fn lines(
    reader: &Reader<'_>,
    seen: &FileDiff,
    record: Option<Record>,
    pick: Pick<'_>,
) -> Result<Plan, DiscardError> {
    let path = &seen.path;
    if is_kind_changed(seen) {
        return cannot(path, Why::Lines(NoPick::KindChanged));
    }
    let Some(new_mode) = &seen.new_mode else {
        return cannot(path, Why::Gone);
    };
    let is_renamed = record.as_ref().is_some_and(|record| record.from.is_some());
    if is_renamed && seen.area == Area::Unstaged {
        return cannot(path, Why::Lines(NoPick::Renamed));
    }
    let untracked;
    let hunks = match shown(seen) {
        Ok(Shown::Hunks(hunks)) => hunks,
        // Here the lines on the disk are the ones to work with.
        Ok(Shown::New(lines)) => {
            untracked = [new_file(lines.to_vec())];
            untracked.as_slice()
        }
        Err(why) => return cannot(path, Why::Lines(why)),
    };
    let all = changes(hunks);
    let picked = match picked(&all, pick) {
        Ok(picked) => picked,
        Err(why) => return cannot(path, Why::Lines(why)),
    };
    let kept: HashSet<LineAt> = all.difference(&picked).copied().collect();

    let old = match &record {
        Some(record) => content(reader, &record.old_mode, &record.old_id)?,
        None => Vec::new(),
    };
    let now = merged(&old, hunks, &all).ok_or_else(|| odd("diff"))?;
    let after = merged(&old, hunks, &kept).ok_or_else(|| odd("diff"))?;
    if let (Area::Staged, Some(record)) = (seen.area, &record)
        && content(reader, &record.new_mode, &record.new_id)? != now
    {
        return Err(odd("diff").into());
    }

    let is_new = record
        .as_ref()
        .is_none_or(|record| record.old_mode == NO_FILE);
    let goes = is_new && kept.is_empty();
    let mut file = present(reader, path, After::Gone)?;
    let on_disk = read_whole(reader, path, &file.found)?;
    let Some(new_on_disk) = as_on_disk(&now, &on_disk, &after) else {
        return cannot(path, Why::Lines(NoPick::StoredDifferently));
    };
    if !goes {
        file.after = After::Lines(new_on_disk);
    }
    let entry = match seen.area {
        Area::Staged if goes => Entry::Forget,
        Area::Staged => Entry::Lines {
            mode: new_mode.clone(),
            bytes: after,
        },
        // An entry of `git add --intent-to-add`.
        Area::Unstaged if goes && record.is_some() => Entry::Forget,
        Area::Unstaged => Entry::Stays,
    };
    Ok(Plan {
        path: path.clone(),
        files: vec![file],
        entry,
        is_new: is_new && seen.change.staged != Some(Kind::Deleted),
        lines: Some(picked.len()),
    })
}

/// The bytes of a file whose lines were shown, so it is not a large one. They
/// must be the ones that were found.
fn read_whole(reader: &Reader<'_>, name: &Name, found: &Found) -> Result<Vec<u8>, DiscardError> {
    let not_read =
        |e: io::Error| DiscardError::from(failed(format!("Rook could not read a file: {e}")));
    let stale = || DiscardError::Stale(name.clone());
    let file = open_plain(&reader.path.join(name)).map_err(not_read)?;
    let mut bytes = Vec::new();
    file.ok_or_else(stale)?
        .take(FILE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(not_read)?;
    let read: [u8; 32] = Sha256::digest(&bytes).into();
    match found {
        Found::File { sha, .. } if *sha == read => Ok(bytes),
        _ => Err(stale()),
    }
}

/// `after` with the line endings of the disk. `now` is what Git would store for
/// the bytes on the disk. When they differ in more than Windows line endings
/// everywhere, a filter is at work, and writing the file anew could change
/// lines that were not chosen: None.
fn as_on_disk(now: &[u8], on_disk: &[u8], after: &[u8]) -> Option<Vec<u8>> {
    if now == on_disk {
        return Some(after.to_vec());
    }
    if windows_endings(now)? == on_disk {
        return windows_endings(after);
    }
    None
}

/// None when some lines have them already.
fn windows_endings(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(bytes.len() + bytes.len() / 16);
    let mut last = 0;
    for &b in bytes {
        if b == b'\n' {
            if last == b'\r' {
                return None;
            }
            out.push(b'\r');
        }
        out.push(b);
        last = b;
    }
    Some(out)
}

fn change_index(index: &PrivateIndex, plan: &Plan) -> Result<(), GitError> {
    match &plan.entry {
        Entry::Stays => Ok(()),
        Entry::Forget => forget(index, &plan.path),
        Entry::Unstage(record) => unstage_file(index, &plan.path, record),
        Entry::Lines { mode, bytes } => store(index, mode, bytes, &plan.path),
    }
}

/// Exactly these choices, whatever the state of the files.
fn action(choices: &[Choice<'_>]) -> Action {
    let mut hash = Sha256::new();
    for choice in choices {
        let pick = match choice.pick {
            Pick::File => "file".to_string(),
            Pick::Hunk(hunk) => format!("hunk {hunk}"),
            Pick::Lines(lines) => {
                let mut places: Vec<_> = lines.iter().map(|at| (at.hunk, at.line)).collect();
                places.sort_unstable();
                format!("lines {places:?}")
            }
        };
        let path = hex(choice.seen.path.bytes());
        hash.update(format!("{path} {:?} {pick}\n", choice.seen.area));
    }
    Action {
        kind: Dangerous::Discard,
        target: hex(&hash.finalize()),
    }
}

/// The diffs that were shown, and what is on the disk, byte for byte: for a
/// large file, the diff goes only by its size and times.
fn state_of(choices: &[Choice<'_>], plans: &[Plan]) -> State {
    let mut parts = Vec::new();
    for choice in choices {
        let print = choice.seen.fingerprint.as_str().to_string();
        parts.push(("diff".to_string(), print));
    }
    for file in plans.iter().flat_map(|plan| &plan.files) {
        parts.push((hex(file.name.bytes()), file.found.mark()));
    }
    let parts: Vec<(&str, &str)> = parts
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    State::new(&parts)
}

fn describe(choices: &[Choice<'_>], plans: &[Plan]) -> String {
    let mut lines = Vec::new();
    for (choice, plan) in choices.iter().zip(plans) {
        let area = match choice.seen.area {
            Area::Staged => "staged",
            Area::Unstaged => "unstaged",
        };
        let renamed = plan.files.get(1);
        let what = match (plan.lines, renamed) {
            (_, None) if plan.goes() => "the whole file goes".to_string(),
            (Some(1), _) => format!("1 {area} line"),
            (Some(count), _) => format!("{count} {area} lines"),
            (None, Some(old)) => format!("goes back to its old name, {}", old.name.shown()),
            (None, None) if choice.seen.new_mode.is_none() => "the deleted file comes back".into(),
            (None, None) => format!("all {area} changes"),
        };
        lines.push(format!("{}: {what}", plan.path.shown()));
    }
    let mut text = format!("Discard these changes?\n{}", first_lines(&lines, false));
    let has_copies = plans
        .iter()
        .flat_map(|plan| &plan.files)
        .any(|file| file.found != Found::Nothing);
    if has_copies {
        text.push_str(
            "\n\nRook first puts a copy of each file, as it is now, in the Trash. If a file holds a password or another secret, so does the copy, until you empty the Trash.",
        );
    }
    let new: Vec<&Name> = plans
        .iter()
        .filter(|plan| plan.is_new)
        .map(|plan| &plan.path)
        .collect();
    if !new.is_empty() {
        text.push_str(&format!(
            "\n\nThese were never in Git, so only the copy in the Trash can bring them back:\n{}",
            list(&new, false)
        ));
    }
    text
}

#[cfg(test)]
mod tests;
