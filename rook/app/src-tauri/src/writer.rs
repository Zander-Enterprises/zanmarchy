//! Rook's one way to make a file at the owner's yes (#59). The store records it
//! first, so that after a crash Rook can still tell what happened to it. See
//! docs/rook-chat.md.

mod recover;
#[cfg(test)]
pub(crate) mod testing;

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::policy::{NewFile, Refusal, WriteOrder, not_written, system_said};
use crate::replacer::{self, Folder, Mode, New, Stopped};
use crate::store::changes::{ChangeId, ChangeState, Planned};

pub(crate) use recover::recover;
#[cfg(test)]
use testing::reached;

/// Where the writer's record goes. Each call locks what it needs by itself,
/// since the writer works on the disk between them.
pub trait Journal {
    /// Saves `planned` before anything on the disk changes.
    fn record(&self, planned: &Planned<'_>) -> Result<ChangeId, Unrecorded>;
    /// Saves which folder takes the file, before anything of the file is
    /// written. The error is what the system said.
    fn record_folder(&self, change: ChangeId, inode: u64) -> Result<(), String>;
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
    /// Just after the last look at whether the file is still wanted.
    LastLook,
    /// Between the move to its place and the look at what stands there.
    #[cfg(test)]
    Moved,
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
    /// Why not, as a sentence for the model too, and what the system said, for
    /// the owner alone: it can name paths.
    Failed(&'static str, String),
    /// Something changed, and Rook can't tell what. For the owner alone.
    Unsure(String),
}

/// Why a file that couldn't be recorded isn't written.
const UNRECORDED: &str = "Rook couldn't record the change first.";

/// Creates the file of `order`, and never overwrites one. `still_there` says
/// whether the engine can still be answered.
pub(crate) fn write(
    order: &WriteOrder,
    journal: &dyn Journal,
    still_there: &mut dyn FnMut() -> bool,
) -> Outcome {
    let file = order.file();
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
        new_hash: Sha256::digest(&file.bytes).into(),
        made_folders: &made_folders,
        added: file.added,
        removed: file.removed,
    };
    let change = match journal.record(&planned) {
        Ok(change) => change,
        Err(Unrecorded::Stopped) => return Outcome::Stopped,
        Err(Unrecorded::Failed(error)) => {
            return Outcome::NotWritten(refused(file, UNRECORDED, &error));
        }
    };
    reached(&file.chat_folder, Point::Recorded);

    // Change the disk. The chat is asked last, after the engine.
    let note_folder = |inode| journal.record_folder(change, inode);
    let mut wanted = || still_there() && journal.still_wanted();
    let (ended, left) = put(file, &temp, &note_folder, &mut wanted);

    // Save how it ended. The owner is told first, as in recovery: a crash in
    // between says it twice rather than never.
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
        Ended::Failed(why, error) => {
            let why = system_said(not_written(asked_path, why), &error, left);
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

/// The folders still to make, below the chat's folder, the outermost first.
fn missing_folders(file: &NewFile) -> Vec<PathBuf> {
    let mut below = file.folder.below().to_path_buf();
    let folders = file.missing.iter().map(|name| {
        below.push(name);
        below.clone()
    });
    folders.collect()
}

/// Saves which folder takes the file, by its number on the drive.
type NoteFolder<'a> = dyn Fn(u64) -> Result<(), String> + 'a;

/// Puts the file in. If it does not go in, takes away what was made and returns
/// what stays of it.
fn put(
    file: &NewFile,
    temp: &OsStr,
    note_folder: &NoteFolder<'_>,
    wanted: &mut dyn FnMut() -> bool,
) -> (Ended, Vec<PathBuf>) {
    let mut entered = Vec::new();
    let mut made = Vec::new();
    let ended = put_into(file, temp, &mut entered, &mut made, note_folder, wanted);
    if matches!(ended, Ended::In) {
        return (ended, Vec::new());
    }
    let folder = entered.last().unwrap_or(&file.folder);
    let mut left = Vec::new();
    if folder.hold(temp).is_ok() {
        left.push(file.chat_folder.join(folder.below()).join(temp));
    }
    left.extend(remove_folders(&file.chat_folder, &made));
    (ended, left)
}

/// The steps of `put`. `entered` gets each folder on the way, held open, and
/// `made` those of them that Rook made.
fn put_into(
    file: &NewFile,
    temp: &OsStr,
    entered: &mut Vec<Folder>,
    made: &mut Vec<PathBuf>,
    note_folder: &NoteFolder<'_>,
    wanted: &mut dyn FnMut() -> bool,
) -> Ended {
    let failed = |why, error: io::Error| Ended::Failed(why, error.to_string());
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
    if let Err(error) = inode.and_then(note_folder) {
        return Ended::Failed(UNRECORDED, error);
    }

    // Write it beside its place, saved on the disk.
    let mode = Mode::AsNew(0o666);
    let new = match New::file_named(folder, temp.into(), &file.bytes, mode) {
        Ok(new) => new,
        Err(error) => return failed("Rook couldn't write it.", error),
    };
    reached(&file.chat_folder, Point::Temporary);
    if !wanted() {
        new.remove(folder);
        return Ended::Unwanted;
    }
    reached(&file.chat_folder, Point::LastLook);

    // Move it to its place, which must still be free.
    let Err(stopped) = replacer::add(folder, &new, folder, &file.name) else {
        reached(&file.chat_folder, Point::Added);
        return Ended::In;
    };
    let ended = not_added(stopped, folder.hold(&file.name).is_ok());
    if matches!(ended, Ended::Failed(..)) {
        new.remove(folder);
    }
    ended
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
    Ended::Failed(why, stopped.why)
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
/// prove that they are only its own.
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
fn refused(file: &NewFile, why: &str, error: &str) -> Refusal {
    system_said(not_written(&file.asked_path, why), &error, None)
}
