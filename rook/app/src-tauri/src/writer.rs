//! Rook's one way to write a file at the owner's yes (#59): a new one, or one
//! that replaces a file whose old version is kept. The store records it first,
//! so that after a crash Rook can still tell what happened to it. See
//! docs/rook-chat.md.

mod recover;
#[cfg(test)]
pub(crate) mod testing;
mod undo;

use std::ffi::OsStr;
use std::fmt::Display;
use std::fs::File;
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::change::{Before, SIZE_LIMIT, why_impossible_in};
use crate::policy::{
    FileOrder, Refusal, WriteOrder, not_written, said_by_system, with_system_words,
};
use crate::replacer::{self, Folder, Mode, New, OwnName, Seen, Stopped, fd_path, identity};
use crate::store::changes::{ChangeId, ChangeState, NO_ROOM, OldVersion, Planned};

pub(crate) use recover::recover;
#[cfg(test)]
use testing::reached;
pub(crate) use undo::{Ready, UndoJournal, look, undo};

/// Where the writer's record goes. Each call locks what it needs by itself,
/// since the writer works on the disk between them.
pub trait Journal {
    /// Saves `planned` before anything on the disk changes.
    fn record(&self, planned: &Planned<'_>) -> Result<ChangeId, Unrecorded>;
    /// Saves which folder takes the file, before anything of the file is
    /// written. The error is what the system said.
    fn record_folder(&self, change: ChangeId, inode: u64) -> Result<(), String>;
    /// Saves which file takes the change, before it is in its place.
    fn record_file(&self, change: ChangeId, inode: u64) -> Result<(), String>;
    /// Whether the answer that asked for the file still runs.
    fn still_wanted(&self) -> bool;
    /// Puts `words` of the change under the answer, for the owner, however the
    /// answer goes on.
    fn tell(&self, words: &str);
    /// Saves how the change ended, and says whether it could. `note` is what
    /// the owner is told of it.
    fn settle(&self, change: ChangeId, state: ChangeState, note: Option<&str>) -> bool;
}

/// Why nothing was recorded, so that nothing may be written.
pub enum Unrecorded {
    /// The answer has ended.
    Stopped,
    /// The old version doesn't fit in the room for them.
    Full,
    Failed(String),
}

/// That the file is written, after its record. Only this module makes one, and
/// an engine hears of a write only along with it.
#[derive(Debug)]
pub struct Written(());

/// How a write ended.
pub(crate) enum Outcome {
    Written(Written),
    NotWritten(Refusal),
    /// Rook can't tell whether the file was written.
    Unknown(Refusal),
    /// The answer ended first, and nothing was written.
    Stopped,
}

/// The moments of a write at which a test can act, or crash.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Point {
    Recorded,
    Folders,
    Temporary,
    /// The copy of a file that an undo takes away is in the Trash.
    Trashed,
    /// Before the last look at whether a replaced file is still wanted.
    #[cfg(test)]
    Checked,
    /// Just after the last look at whether the file is still wanted.
    LastLook,
    /// Between the move to its place and the look at what stands there.
    Moved,
    /// After the look at the file that came out, before it is removed.
    #[cfg(test)]
    Looked,
    /// The file is in its place.
    Added,
    Settled,
}

#[cfg(not(test))]
fn reached(_: &Path, _: Point) {}

/// How putting the file in ended.
enum Ended {
    In,
    Unwanted,
    /// Why not, as a sentence for the model too, and more of it for the owner
    /// alone, such as what the system said: that can name paths.
    NotIn(&'static str, Option<String>),
    /// Something changed, and Rook can't tell what. For the owner alone.
    Unsure(String),
}

/// Not in, since the system gave `error`.
fn failed(why: &'static str, error: impl Display) -> Ended {
    Ended::NotIn(why, Some(said_by_system(&error)))
}

/// Why a file Rook couldn't ask about isn't changed.
const UNCHECKED: &str = "Rook couldn't check whether it can change this file safely.";

/// Why a file that couldn't be recorded isn't written.
const UNRECORDED: &str = "Rook couldn't record the change first.";

/// Why a file that could not be swapped in isn't written.
const NOT_REPLACED: &str = "Rook couldn't replace it.";

/// Writes the file of `order`. A new one never overwrites a file, and one that
/// is there goes only if it is still what the card was made from.
/// `still_there` says whether the engine can still be answered.
pub(crate) fn write(
    order: &WriteOrder,
    journal: &dyn Journal,
    still_there: &mut dyn FnMut() -> bool,
) -> Outcome {
    let file = order.file();
    let old_bytes = match first_look(file) {
        Ok(bytes) => bytes,
        Err(ended) => return how_it_ended(&file.asked_path, ended, None).1,
    };
    let old = old_bytes.as_deref().zip(file.before.as_ref());
    let old = old.map(|(bytes, before)| OldVersion {
        hash: Sha256::digest(bytes).into(),
        bytes,
        inode: before.file.1,
    });
    // Record it, with the temporary name and the folders it will make.
    let named = replacer::own_name();
    #[cfg(test)]
    let named = testing::name_unless_asked(&file.chat_folder, named);
    let temp = match named {
        Ok(temp) => temp,
        Err(error) => {
            let why = "Rook couldn't name its temporary file.";
            return Outcome::NotWritten(refused(file, why, &error.to_string()));
        }
    };
    let made_folders = missing_folders(file);
    let planned = Planned {
        folder: &file.chat_folder,
        path: &file.below,
        temp: &temp,
        old,
        new_hash: Sha256::digest(&file.bytes).into(),
        made_folders: &made_folders,
        added: file.added,
        removed: file.removed,
    };
    let change = match journal.record(&planned) {
        Ok(change) => change,
        Err(Unrecorded::Stopped) => return Outcome::Stopped,
        Err(Unrecorded::Full) => {
            return Outcome::NotWritten(not_written(&file.asked_path, NO_ROOM));
        }
        Err(Unrecorded::Failed(error)) => {
            return Outcome::NotWritten(refused(file, UNRECORDED, &error));
        }
    };
    reached(&file.chat_folder, Point::Recorded);

    // Change the disk. The chat is asked last, after the engine.
    let note_folder = |inode| journal.record_folder(change, inode);
    let note_file = |inode| journal.record_file(change, inode);
    let mut wanted = || still_there() && journal.still_wanted();
    let notes = Notes {
        folder: &note_folder,
        file: &note_file,
    };
    let (ended, left) = put(file, &temp, &notes, &mut wanted);

    // Save how it ended. The owner is told first, as in recovery: a crash in
    // between can't lose the words.
    let left = left_words(&left);
    let (state, outcome) = how_it_ended(&file.asked_path, ended, left.clone());
    let note = match &outcome {
        Outcome::NotWritten(why) | Outcome::Unknown(why) => Some(why.for_owner()),
        Outcome::Written(_) | Outcome::Stopped => left,
    };
    if let Some(note) = &note {
        journal.tell(note);
    }
    let is_saved = journal.settle(change, state, note.as_deref());
    reached(&file.chat_folder, Point::Settled);
    match outcome {
        Outcome::Written(_) if !is_saved => unsaved(&file.asked_path, journal),
        outcome => outcome,
    }
}

/// What the record and the caller are told. `asked_path` names the file as the
/// engine did, and `left` says what stayed behind.
fn how_it_ended(asked_path: &str, ended: Ended, left: Option<String>) -> (ChangeState, Outcome) {
    match ended {
        Ended::In => (ChangeState::Written, Outcome::Written(Written(()))),
        Ended::Unwanted => (ChangeState::NotWritten, Outcome::Stopped),
        Ended::NotIn(why, detail) => {
            let why = not_written(asked_path, why);
            let why = match sentences(detail, left) {
                Some(detail) => Refusal::with_detail(why.to_string(), detail),
                None => why,
            };
            (ChangeState::NotWritten, Outcome::NotWritten(why))
        }
        Ended::Unsure(found) => {
            let why = unsure(asked_path, &found, left);
            (ChangeState::Unknown, Outcome::Unknown(why))
        }
    }
}

/// The file is in, but its record doesn't say so: Rook doesn't vouch for a
/// write it couldn't record. The next start settles it from the disk.
fn unsaved(asked_path: &str, journal: &dyn Journal) -> Outcome {
    let why = unsure(asked_path, "it couldn't save how the write ended", None);
    journal.tell(&why.for_owner());
    Outcome::Unknown(why)
}

/// That Rook can't tell. What it `found` is for the owner alone.
fn unsure(asked_path: &str, found: &str, left: Option<String>) -> Refusal {
    let why = format!(
        "Rook can't tell whether {asked_path:?} was written. Read it before changing it again."
    );
    let detail = sentences(Some(format!("Rook found that {found}.")), left);
    Refusal::with_detail(why, detail.unwrap_or_default())
}

/// What is asked before anything is recorded or made. Gives the bytes of the
/// old version to keep, and none for a new file.
fn first_look(file: &FileOrder) -> Result<Option<Vec<u8>>, Ended> {
    match &file.before {
        Some(before) => read_old_version(file, before).map(Some),
        None => ask_place(file, None).map(|()| None),
    }
}

/// Whether Rook can change `held` safely where it is, or make a new file there.
fn ask_place(file: &FileOrder, held: Option<&File>) -> Result<(), Ended> {
    match why_impossible_in(&file.folder, held, &file.home) {
        Ok(None) => Ok(()),
        Ok(Some(why)) => Err(Ended::NotIn(why, None)),
        Err(error) => Err(failed(UNCHECKED, error)),
    }
}

/// The bytes of the file that is there, if it is still the one the card was
/// made from and Rook may still replace it.
fn read_old_version(file: &FileOrder, before: &Before) -> Result<Vec<u8>, Ended> {
    let refusal = |why| Err(Ended::NotIn(why, None));
    let unchecked = |error: io::Error| failed(UNCHECKED, error);
    // Held, so that each question below is about the same file.
    let held = file.folder.hold(&file.name).map_err(unchecked)?;
    let meta = held.metadata().map_err(unchecked)?;
    if identity(&meta) != before.file {
        return refusal("Another file is there now.");
    }
    ask_place(file, Some(&held))?;
    if meta.nlink() != 1 {
        return refusal("It has a second name now.");
    }
    if meta.mode() & 0o7777 != before.mode {
        return refusal("Its permissions were changed since you were asked.");
    }
    let mut bytes = Vec::new();
    // One byte more than a card shows, so that a longer file never passes.
    let most = SIZE_LIMIT as u64 + 1;
    File::open(fd_path(&held))
        .and_then(|opened| opened.take(most).read_to_end(&mut bytes))
        .map_err(unchecked)?;
    if <[u8; 32]>::from(Sha256::digest(&bytes)) != before.hash {
        return refusal("It was changed since you were asked.");
    }
    Ok(bytes)
}

/// The folders still to make, below the chat's folder, the outermost first.
fn missing_folders(file: &FileOrder) -> Vec<PathBuf> {
    let mut below = file.folder.below().to_path_buf();
    let folders = file.missing.iter().map(|name| {
        below.push(name);
        below.clone()
    });
    folders.collect()
}

/// Saves the number on the drive of the folder that takes the file, or of the
/// file.
type Note<'a> = dyn Fn(u64) -> Result<(), String> + 'a;

/// What `put` writes down on the way.
struct Notes<'a> {
    folder: &'a Note<'a>,
    file: &'a Note<'a>,
}

/// Puts the file in. If it does not go in, takes away what was made and returns
/// what stays of it.
fn put(
    file: &FileOrder,
    temp: &OwnName,
    notes: &Notes<'_>,
    wanted: &mut dyn FnMut() -> bool,
) -> (Ended, Vec<PathBuf>) {
    let mut entered = Vec::new();
    let mut made = Vec::new();
    let ended = put_into(file, temp, &mut entered, &mut made, notes, wanted);
    if matches!(ended, Ended::In) {
        return (ended, Vec::new());
    }
    let folder = entered.last().unwrap_or(&file.folder);
    let mut left = Vec::new();
    if folder.hold(temp).is_ok() {
        left.push(file.chat_folder.join(folder.below()).join(&**temp));
    }
    left.extend(remove_folders(&file.chat_folder, &made));
    (ended, left)
}

/// The steps of `put`. `entered` gets each folder on the way, held open, and
/// `made` those of them that Rook made.
fn put_into(
    file: &FileOrder,
    temp: &OwnName,
    entered: &mut Vec<Folder>,
    made: &mut Vec<PathBuf>,
    notes: &Notes<'_>,
    wanted: &mut dyn FnMut() -> bool,
) -> Ended {
    // Make the missing folders.
    for name in &file.missing {
        match entered.last().unwrap_or(&file.folder).make_one(name) {
            Ok((folder, is_made)) => {
                made.extend(is_made.then(|| folder.below().to_path_buf()));
                entered.push(folder);
            }
            Err(error) => return failed("Rook couldn't make its folder.", error),
        }
    }
    reached(&file.chat_folder, Point::Folders);

    // Note which folder takes the file, so that recovery can tell it from
    // another one at the same path.
    let folder = entered.last().unwrap_or(&file.folder);
    let inode = folder.inode().map_err(|error| error.to_string());
    if let Err(error) = inode.and_then(notes.folder) {
        return failed(UNRECORDED, error);
    }

    // Write it beside its place, saved on the disk. A replaced file's
    // permissions stay, a new one gets what any new file gets.
    let mode = match &file.before {
        Some(before) => Mode::Exactly(before.mode),
        None => Mode::AsNew(0o666),
    };
    let new = match New::file_named(folder, temp.clone(), &file.bytes, mode) {
        Ok(new) => new,
        Err(error) => return failed("Rook couldn't write it.", error),
    };
    // Which file it is, so that an undo can tell it from another one.
    if let Err(error) = (notes.file)(new.inode()) {
        new.remove(folder);
        return failed(UNRECORDED, error);
    }
    reached(&file.chat_folder, Point::Temporary);

    // Move it to its place, and take it away if it didn't go.
    let ended = match &file.before {
        Some(before) => replace(file, before, folder, &new, wanted),
        None => add(file, folder, &new, wanted),
    };
    if !matches!(ended, Ended::In | Ended::Unsure(_)) {
        new.remove(folder);
    }
    ended
}

/// Moves `new` to its place, which must still be free.
fn add(file: &FileOrder, folder: &Folder, new: &New, wanted: &mut dyn FnMut() -> bool) -> Ended {
    if !wanted() {
        return Ended::Unwanted;
    }
    reached(&file.chat_folder, Point::LastLook);
    let Err(stopped) = replacer::add(folder, new, folder, &file.name) else {
        reached(&file.chat_folder, Point::Added);
        return Ended::In;
    };
    not_added(stopped, folder.hold(&file.name).is_ok())
}

/// Swaps `new` for the file that is there, and puts that one back if what came
/// out isn't the one the card was made from.
fn replace(
    file: &FileOrder,
    before: &Before,
    folder: &Folder,
    new: &New,
    wanted: &mut dyn FnMut() -> bool,
) -> Ended {
    let mut refusal = None;
    let go = |seen: &Seen| {
        refusal = last_look(file, before, new, seen, wanted).err();
        if refusal.is_some() {
            return Err(io::Error::other("it may no longer be replaced"));
        }
        reached(&file.chat_folder, Point::LastLook);
        Ok(())
    };
    let came_out = |path: &Path| {
        reached(&file.chat_folder, Point::Moved);
        is_the_old_one(folder, path.file_name().unwrap_or_default(), before)
    };
    // Watched, so that what a program writes to the old file late is kept.
    let swapped = replacer::swap_watching(folder, &file.name, Some((folder, new)), go, came_out);
    match swapped {
        Ok(()) => {
            reached(&file.chat_folder, Point::Added);
            Ended::In
        }
        Err(stopped) if stopped.is_changed => Ended::Unsure(stopped.why),
        // The last look's reason, or else the swap's: the system's words or its own.
        Err(stopped) => refusal.unwrap_or_else(|| {
            let why = format!("Why: {}.", stopped.why);
            Ended::NotIn(NOT_REPLACED, Some(why))
        }),
    }
}

/// What is asked just before the swap: the file itself, whether `new` can take
/// over what it has besides its text, and whether the change is still wanted.
fn last_look(
    file: &FileOrder,
    before: &Before,
    new: &New,
    seen: &Seen,
    wanted: &mut dyn FnMut() -> bool,
) -> Result<(), Ended> {
    read_old_version(file, before)?;
    let lost = new.keep(&file.folder, seen);
    let lost = lost.map_err(|error| failed(NOT_REPLACED, error))?;
    #[cfg(test)]
    let lost = testing::lost_unless_asked(&file.chat_folder, lost);
    if let Some(lost) = lost {
        let why = "Rook can't keep all that the file has besides its text.";
        return Err(Ended::NotIn(why, Some(format!("{lost}."))));
    }
    #[cfg(test)]
    reached(&file.chat_folder, Point::Checked);
    // Asked last, so that a stop during all of the above counts.
    if !wanted() {
        return Err(Ended::Unwanted);
    }
    Ok(())
}

/// Whether what came out, `name` in `folder`, holds and allows what was read.
/// Which file it is, the swap looks at itself.
fn is_the_old_one(folder: &Folder, name: &OsStr, before: &Before) -> bool {
    let meta = folder.path(name).symlink_metadata();
    meta.is_ok_and(|meta| meta.mode() & 0o7777 == before.mode)
        && folder
            .hash(name)
            .is_ok_and(|hash| hash == Some(before.hash))
}

/// What became of a file that could not be moved into its place. `is_taken`
/// says whether something stands there now.
fn not_added(stopped: Stopped, is_taken: bool) -> Ended {
    if stopped.is_changed {
        return Ended::Unsure(stopped.why);
    }
    let why = match is_taken {
        true => "Another program made something there first.",
        false => "Rook couldn't put it in its place.",
    };
    failed(why, stopped.why)
}

/// Removes those of `folders`, below `chat_folder` and the outermost first,
/// that are empty. Returns those Rook could not remove; one that holds
/// something is not Rook's to speak of.
fn remove_folders(chat_folder: &Path, folders: &[PathBuf]) -> Vec<PathBuf> {
    let remove = |folder: &PathBuf| -> io::Result<()> {
        let parent = folder.parent().unwrap_or(Path::new(""));
        let name = folder.file_name().unwrap_or_default();
        Folder::real(chat_folder)?.down(parent)?.remove_folder(name)
    };
    let is_expected = |error: io::Error| {
        use io::ErrorKind::{DirectoryNotEmpty, NotFound};
        matches!(error.kind(), NotFound | DirectoryNotEmpty)
    };
    let stays = |folder: &&PathBuf| remove(folder).is_err_and(|error| !is_expected(error));
    let left = folders.iter().rev().filter(stays);
    left.map(|folder| chat_folder.join(folder)).collect()
}

/// What the owner is told of files and folders that stay, since Rook can't
/// prove that they are only its own. `Store::kept_files` relies on the names.
fn left_words(left: &[PathBuf]) -> Option<String> {
    let named: Vec<_> = left.iter().map(|path| format!("{path:?}")).collect();
    (!named.is_empty())
        .then(|| format!("Rook left these for you to look at: {}.", named.join(", ")))
}

/// The sentences there are, as one text.
pub(crate) fn sentences(first: Option<String>, second: Option<String>) -> Option<String> {
    let both: Vec<_> = first.into_iter().chain(second).collect();
    (!both.is_empty()).then(|| both.join(" "))
}

/// The refusal for a file that wasn't written, with what the system said.
fn refused(file: &FileOrder, why: &str, error: &str) -> Refusal {
    with_system_words(not_written(&file.asked_path, why), &error)
}
