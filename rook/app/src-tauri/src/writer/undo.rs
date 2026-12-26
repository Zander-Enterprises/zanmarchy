//! Takes back one change Rook made (#59), at the owner's yes: a replaced file
//! gets its old version, and a file Rook created goes to the Trash. Only while
//! the file is still exactly what Rook wrote. See docs/rook-chat.md.

use std::ffi::{OsStr, OsString};
use std::io::{self, ErrorKind, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

#[cfg(not(test))]
use super::reached;
use super::recover::{tell, tell_unchecked};
#[cfg(test)]
use super::testing::reached;
use super::{
    Ended, FileOrder, Journal, NOT_REPLACED, Notes, Point, UNRECORDED, failed, first_look,
    is_the_old_one, left_words, put, read_old_version, sentences,
};
use crate::change::{Before, Form, SIZE_LIMIT};
use crate::git::trash::Trash;
use crate::policy::{Policy, WriteOrder};
use crate::replacer::{self, Folder, Seen, fd_path, identity};
use crate::store::changes::{ChangeId, ChangeState, Undoable, Undoing};
use crate::store::{MessageId, Store, StoreError};

/// Where the record of an undo goes, and `tell` of a write's journal.
pub(crate) trait UndoJournal: Journal {
    /// Saves that the undo is under way, before anything on the disk changes.
    /// An error for a change that isn't written, so none is undone twice.
    fn begin(&self, change: ChangeId, temp: Option<&OsStr>) -> Result<(), String>;
    /// Saves the temporary name, before the file is touched.
    fn name_temp(&self, change: ChangeId, temp: &OsStr) -> Result<(), String>;
    /// Saves which file goes back, before it is in its place.
    fn name_undo_file(&self, change: ChangeId, inode: u64) -> Result<(), String>;
    /// Whether the file may still be changed.
    fn may_go_on(&self) -> bool;
    /// Saves how the undo ended, and says whether it could.
    fn settle_undo(&self, change: ChangeId, state: ChangeState, words: Option<&str>) -> bool;
}

/// A change that can be undone as the disk is now.
pub(crate) struct Ready {
    change: ChangeId,
    order: WriteOrder,
    /// Rook created the file, so it goes to the Trash.
    pub(crate) is_created: bool,
}

impl Ready {
    /// The whole path of the file.
    pub(crate) fn file(&self) -> PathBuf {
        let file = self.order.file();
        file.chat_folder.join(&file.below)
    }

    /// Which file is there and what it allows, for the owner's yes to hold to.
    pub(crate) fn mark(&self) -> String {
        let before = self.order.file().before.as_ref();
        before.map_or_else(String::new, |before| {
            format!("{:?} {:o}", before.file, before.mode)
        })
    }
}

/// Why the file at `file` stays as it is, and what an undo that stopped left
/// behind, if anything.
fn not_undone(file: &Path, why: &str, left: Option<String>) -> String {
    let after = left.unwrap_or_else(|| "Nothing was changed.".to_string());
    format!("Rook did not undo the change to {file:?}: {why} {after}")
}

/// Whether `record` can be undone now. Changes nothing. The error is for the
/// owner.
pub(crate) fn look(policy: &Policy, record: &Undoable) -> Result<Ready, String> {
    let file = record.folder.join(&record.path);
    let order = order_for(policy, record).map_err(|why| not_undone(&file, &why, None))?;
    Ok(Ready {
        change: record.id,
        order,
        is_created: record.old_hash.is_none(),
    })
}

/// Why a change in this state can't be undone.
fn why_not(state: ChangeState) -> &'static str {
    match state {
        ChangeState::Written => "",
        ChangeState::Undone => "It was undone already.",
        ChangeState::NotWritten => "The file was not written, so there is nothing to undo.",
        ChangeState::Undoing | ChangeState::UndoUnknown => {
            "Rook can't tell whether it was undone already."
        }
        ChangeState::Planned | ChangeState::Unknown => "Rook can't tell whether it was written.",
    }
}

/// The order to undo `record`, after every check a write gets.
fn order_for(policy: &Policy, record: &Undoable) -> Result<WriteOrder, String> {
    if record.state != ChangeState::Written {
        return Err(why_not(record.state).to_string());
    }
    let old = match record.old_hash {
        None => Vec::new(),
        Some(hash) => kept_version(record, hash)?,
    };
    let below = record.path.to_str().ok_or("Its name isn't text.")?;
    let order = policy.approve_undo(record.folder.clone(), below, old);
    let order = order.map_err(|why| why.for_owner())?;
    let before = still_as_written(order.file(), record)?;
    nothing_left(order.file(), record)?;
    let order = order.replacing(before);
    // The writer's own first look: the drive, the owner and the permissions.
    match first_look(order.file()) {
        Ok(_) => Ok(order),
        Err(Ended::NotIn(why, detail)) => {
            Err(sentences(Some(why.to_string()), detail).unwrap_or_default())
        }
        Err(_) => Err("Rook couldn't check the file.".to_string()),
    }
}

/// That the last try left no file beside this one. Another try would record its
/// own temporary name over that one, and a file that can hold the owner's text
/// would no longer be listed when the chat is deleted.
fn nothing_left(file: &FileOrder, record: &Undoable) -> Result<(), String> {
    let Some(temp) = &record.undo_temp else {
        return Ok(());
    };
    match file.folder.hold(temp) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        _ => {
            let parent = record.path.parent().unwrap_or(Path::new(""));
            let left = record.folder.join(parent).join(temp);
            Err(format!(
                "An earlier try left {left:?} there. Look at it and remove it, then try again."
            ))
        }
    }
}

/// The old version, if the record holds it whole.
fn kept_version(record: &Undoable, hash: [u8; 32]) -> Result<Vec<u8>, String> {
    let is_whole = |bytes: &&Vec<u8>| <[u8; 32]>::from(Sha256::digest(bytes)) == hash;
    let bytes = record.old_bytes.as_ref().filter(is_whole).cloned();
    bytes.ok_or_else(|| "The old version Rook kept isn't whole.".to_string())
}

/// The file that is there, if it is the one Rook wrote and holds what Rook
/// wrote. The error says which it isn't.
fn still_as_written(file: &FileOrder, record: &Undoable) -> Result<Before, String> {
    let Some(written) = record.file_inode else {
        return Err("Rook didn't note which file it wrote.".to_string());
    };
    let gone = || "The file is gone.".to_string();
    if !file.missing.is_empty() {
        return Err(gone());
    }
    let unchecked = |error: io::Error| format!("Rook couldn't check it: {error}.");
    if Some(file.folder.inode().map_err(unchecked)?) != record.folder_inode {
        return Err("Its folder was replaced by another one.".to_string());
    }
    // Held, so that each question below is about the same file.
    let held = match file.folder.hold(&file.name) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Err(gone()),
        held => held.map_err(unchecked)?,
    };
    let meta = held.metadata().map_err(unchecked)?;
    let another = || "Another file is there now.".to_string();
    if !meta.is_file() {
        return Err(another());
    }
    let mut bytes = Vec::new();
    let most = SIZE_LIMIT as u64 + 1;
    std::fs::File::open(fd_path(&held))
        .and_then(|opened| opened.take(most).read_to_end(&mut bytes))
        .map_err(unchecked)?;
    if <[u8; 32]>::from(Sha256::digest(&bytes)) != record.new_hash {
        return Err("It was changed since Rook wrote it.".to_string());
    }
    // The same bytes in another file: one Rook didn't write.
    if meta.ino() != written {
        return Err(another());
    }
    Ok(Before {
        hash: record.new_hash,
        size: meta.len(),
        mode: meta.mode() & 0o7777,
        form: Form::of(&bytes),
        file: identity(&meta),
    })
}

/// Undoes `ready`: records it, changes the disk, records how that ended. The
/// error is for the owner.
pub(crate) fn undo(ready: Ready, journal: &dyn UndoJournal, trash: &Trash) -> Result<(), String> {
    let file = ready.order.file();
    let path = ready.file();
    let temp = replacer::own_name().map_err(|error| {
        let why = format!("Rook couldn't name a file: {error}.");
        not_undone(&path, &why, None)
    })?;
    // For a file to take away, the name is saved only once its copy is safe.
    let first = (!ready.is_created).then_some(temp.as_os_str());
    journal.begin(ready.change, first).map_err(|error| {
        let why = format!("Rook couldn't record it first: {error}.");
        not_undone(&path, &why, None)
    })?;
    reached(&file.chat_folder, Point::Recorded);

    let (ended, left) = match ready.is_created {
        false => put_back(&ready, &temp, journal),
        true => take_away(&ready, temp, journal, trash),
    };
    finish(&ready, ended, left, journal)
}

/// Puts the old version in the file's place, as a write of it would.
fn put_back(ready: &Ready, temp: &OsStr, journal: &dyn UndoJournal) -> (Ended, Vec<PathBuf>) {
    // The folder was compared already, and is held.
    let note_folder = |_| Ok(());
    let note_file = |inode| journal.name_undo_file(ready.change, inode);
    let notes = Notes {
        folder: &note_folder,
        file: &note_file,
    };
    let mut wanted = || journal.may_go_on();
    put(ready.order.file(), temp, &notes, &mut wanted)
}

/// Moves a file Rook created to the Trash: a whole copy there first, and only
/// then is the file taken from its place.
fn take_away(
    ready: &Ready,
    temp: OsString,
    journal: &dyn UndoJournal,
    trash: &Trash,
) -> (Ended, Vec<PathBuf>) {
    let file = ready.order.file();
    let Some(before) = &file.before else {
        return (Ended::Unwanted, Vec::new());
    };
    let copied = match trash.copy_file(&ready.file(), before.hash, before.mode) {
        Ok(copied) => copied,
        Err(error) => {
            let why = "Rook couldn't put it in the Trash.";
            return (Ended::NotIn(why, Some(error.to_string())), Vec::new());
        }
    };
    reached(&file.chat_folder, Point::Trashed);
    let ended = remove(ready, before, temp.clone(), journal);
    if matches!(ended, Ended::In) {
        return (ended, Vec::new());
    }
    // The file is still at its name, so the copy goes again.
    if !matches!(ended, Ended::Unsure(_)) {
        copied.take_back();
    }
    let parent = file.below.parent().unwrap_or(Path::new(""));
    let aside = file.chat_folder.join(parent).join(&temp);
    let left = file.folder.hold(&temp).is_ok().then_some(aside);
    (ended, left.into_iter().collect())
}

/// Takes the file from its place, if it is still what was looked at.
fn remove(ready: &Ready, before: &Before, temp: OsString, journal: &dyn UndoJournal) -> Ended {
    let file = ready.order.file();
    if let Err(error) = journal.name_temp(ready.change, &temp) {
        return failed(UNRECORDED, error);
    }
    reached(&file.chat_folder, Point::Temporary);

    let mut refusal = None;
    let go = |_: &Seen| {
        refusal = read_old_version(file, before).err();
        if refusal.is_none() && !journal.may_go_on() {
            refusal = Some(Ended::Unwanted);
        }
        if refusal.is_some() {
            return Err(io::Error::other("it may no longer be taken away"));
        }
        reached(&file.chat_folder, Point::LastLook);
        Ok(())
    };
    let came_out = |path: &Path| {
        reached(&file.chat_folder, Point::Moved);
        is_the_old_one(&file.folder, path.file_name().unwrap_or_default(), before)
    };
    match replacer::take_away(&file.folder, &file.name, temp, go, came_out) {
        Ok(()) => {
            reached(&file.chat_folder, Point::Added);
            Ended::In
        }
        Err(stopped) if stopped.is_changed => Ended::Unsure(stopped.why),
        Err(stopped) => refusal.unwrap_or_else(|| {
            let why = format!("Why: {}.", stopped.why);
            Ended::NotIn(NOT_REPLACED, Some(why))
        }),
    }
}

/// Saves how the undo ended, the owner told first, and says it.
fn finish(
    ready: &Ready,
    ended: Ended,
    left: Vec<PathBuf>,
    journal: &dyn UndoJournal,
) -> Result<(), String> {
    let path = ready.file();
    let left = left_words(&left);
    let kept = |why: String| not_undone(&path, &why, left.clone());
    let (state, words, result) = match ended {
        Ended::In => (ChangeState::Undone, left.clone(), Ok(())),
        Ended::Unwanted => {
            let why = "Rook is closing.".to_string();
            (ChangeState::Written, left.clone(), Err(kept(why)))
        }
        Ended::NotIn(why, detail) => {
            let why = sentences(Some(why.to_string()), detail).unwrap_or_default();
            (ChangeState::Written, left.clone(), Err(kept(why)))
        }
        Ended::Unsure(found) => {
            let why = format!(
                "Rook can't tell whether it undid the change to {path:?}. Read the file before \
                 you change it. Rook found that {found}."
            );
            let why = sentences(Some(why), left.clone()).unwrap_or_default();
            (ChangeState::UndoUnknown, Some(why.clone()), Err(why))
        }
    };
    if let Some(words) = &words {
        journal.tell(words);
    }
    let is_saved = journal.settle_undo(ready.change, state, words.as_deref());
    reached(&ready.order.file().chat_folder, Point::Settled);
    if is_saved {
        return result;
    }
    Err(format!(
        "Rook couldn't save how the undo of {path:?} ended. Read the file; Rook looks again when \
         it next starts."
    ))
}

/// Settles the undos a crash left open: says from the disk what became of each.
pub(super) fn recover(store: &mut Store) {
    let Ok(rows) = store.unsettled_undos() else {
        return;
    };
    for (answer, row) in rows {
        let is_settled = row
            .as_ref()
            .is_ok_and(|undoing| settle(store, answer, undoing).is_ok());
        if !is_settled {
            let undo = match row.ok() {
                Some(undoing) => format!("its undo of {:?}", undoing.folder.join(&undoing.path)),
                None => "one of its unfinished undos".to_string(),
            };
            tell_unchecked(store, answer, &undo);
        }
    }
}

fn settle(store: &mut Store, answer: MessageId, undoing: &Undoing) -> Result<(), StoreError> {
    let found = clear_up(undoing);
    let unsure = (found.state == ChangeState::UndoUnknown).then(|| {
        let file = undoing.folder.join(&undoing.path);
        let rest = if found.is_gone {
            ". The file isn't at its place now, and Rook put a copy of it in the Trash."
        } else {
            ", and can't tell whether it was undone. Read it before you change it."
        };
        format!("Rook didn't record how its undo of {file:?} ended{rest}")
    });
    // Told first, as for a write.
    let words = tell(store, answer, unsure, &found.left, found.unseen)?;
    store.settle_undo(undoing.id, found.state, words.as_deref())
}

/// What the disk says of an unfinished undo.
struct Found {
    state: ChangeState,
    /// The temporary file that stays, and the one Rook couldn't look for.
    left: Vec<PathBuf>,
    unseen: Option<PathBuf>,
    /// A file Rook created is not at its place.
    is_gone: bool,
}

/// Returns what became of an unfinished undo, taking away what Rook can.
fn clear_up(undoing: &Undoing) -> Found {
    let found = |state, left, unseen| Found {
        state,
        left,
        unseen,
        is_gone: false,
    };
    // With no name saved, the file was never touched.
    let Some(temp_name) = &undoing.temp else {
        return found(ChangeState::Written, Vec::new(), None);
    };
    let parent = undoing.path.parent().unwrap_or(Path::new(""));
    let temp = undoing.folder.join(parent).join(temp_name);
    // Through no link, and only in the folder the change was made in.
    let folder = Folder::real(&undoing.folder).and_then(|top| top.down_while_there(parent));
    let folder = folder
        .ok()
        .filter(|folder| folder.below() == parent && folder.inode().ok() == undoing.folder_inode);
    let Some(folder) = folder else {
        return found(ChangeState::UndoUnknown, Vec::new(), Some(temp));
    };
    let at = folder.hash(undoing.path.file_name().unwrap_or_default());
    let aside = folder.hash(temp_name);
    let state = state_of(undoing, &at, &aside);

    // The old version Rook was writing goes, and what Rook wrote once the end is
    // known. Anything else stays.
    let is_known = state != ChangeState::UndoUnknown;
    let is_rooks =
        |hash: [u8; 32]| Some(hash) == undoing.old_hash || (is_known && hash == undoing.new_hash);
    let stays = match aside {
        Ok(None) => false,
        Ok(Some(hash)) if is_rooks(hash) => folder.remove(temp_name).is_err(),
        _ => true,
    };
    Found {
        is_gone: undoing.old_hash.is_none() && matches!(at, Ok(None)),
        ..found(state, stays.then_some(temp).into_iter().collect(), None)
    }
}

/// What the file and the temporary name say of an unfinished undo.
fn state_of(
    undoing: &Undoing,
    at: &io::Result<Option<[u8; 32]>>,
    aside: &io::Result<Option<[u8; 32]>>,
) -> ChangeState {
    let is_created = undoing.old_hash.is_none();
    match at {
        Ok(Some(hash)) if Some(*hash) == undoing.old_hash => ChangeState::Undone,
        Ok(Some(hash)) if *hash == undoing.new_hash => ChangeState::Written,
        // A created file that Rook moved aside. With nothing under either name,
        // the owner may have moved it, so Rook doesn't say it did.
        Ok(None) if is_created && matches!(aside, Ok(Some(hash)) if *hash == undoing.new_hash) => {
            ChangeState::Undone
        }
        _ => ChangeState::UndoUnknown,
    }
}
