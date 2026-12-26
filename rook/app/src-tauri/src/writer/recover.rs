//! Settles the changes a crash left open (#59): says from the disk what became
//! of each, takes away what Rook can prove it made, and tells the owner of what
//! it can't.

use std::path::{Path, PathBuf};

use super::{left_words, remove_folders, sentences, undo};
use crate::replacer::Folder;
use crate::store::changes::{ChangeState, Unsettled};
use crate::store::{MessageId, Store, StoreError};

/// Settles every write still recorded as planned and every undo that never
/// ended, one by one, so that one that fails holds up no other. Only for a store
/// that was just opened: nothing may be writing.
pub(crate) fn recover(store: &mut Store) {
    recover_writes(store);
    undo::recover(store);
}

fn recover_writes(store: &mut Store) {
    // With no list there is no answer to say it under: docs/rook-chat.md.
    let Ok(rows) = store.unsettled_changes() else {
        return;
    };
    for (answer, row) in rows {
        let is_settled = row
            .as_ref()
            .is_ok_and(|change| settle(store, answer, change).is_ok());
        if !is_settled {
            let write = match row.ok() {
                Some(change) => format!("its write of {:?}", change.folder.join(&change.path)),
                None => "one of its unfinished writes".to_string(),
            };
            tell_unchecked(store, answer, &write);
        }
    }
}

/// Settles one change: what the disk says of it, told and saved.
fn settle(store: &mut Store, answer: MessageId, change: &Unsettled) -> Result<(), StoreError> {
    let (state, left, unseen) = clear_up(change);
    let unsure = (state == ChangeState::Unknown).then(|| {
        let file = change.folder.join(&change.path);
        format!(
            "Rook didn't record how its write of {file:?} ended, and can't tell whether it was \
             written. Read it before you change it."
        )
    });
    let words = tell(store, answer, unsure, &left, unseen)?;
    store.settle_change(change.id, state, words.as_deref())
}

/// Tells the owner what Rook can say of a change, before how it ended is saved:
/// a crash in between loses no words, and the next start doesn't add the same
/// ones again. Returns the words, to keep with the change.
pub(super) fn tell(
    store: &mut Store,
    answer: MessageId,
    unsure: Option<String>,
    left: &[PathBuf],
    unseen: Option<PathBuf>,
) -> Result<Option<String>, StoreError> {
    let words = sentences(unsure, sentences(left_words(left), unseen.map(may_be_left)));
    if let Some(words) = &words {
        store.tell_owner(answer, words)?;
    }
    Ok(words)
}

/// Tells the owner of a change that stays as it was, which a later start takes
/// up.
pub(super) fn tell_unchecked(store: &mut Store, answer: MessageId, what: &str) {
    let words =
        format!("Rook couldn't finish checking {what}. It tries again when it next starts.");
    // If this can't be saved either, there is nowhere else to say it.
    let _ = store.tell_owner(answer, &words);
}

/// What is told of the temporary file Rook couldn't look for, since it isn't
/// sure of the folder it was in. `Store::kept_files` relies on its name here.
fn may_be_left(temp: PathBuf) -> String {
    format!(
        "A file Rook was writing may be left: {temp:?}, or under that name wherever its folder \
         is now."
    )
}

/// Takes away what Rook can prove it made for a change. Returns what became of
/// the change, what stays of it that Rook can't remove, and the temporary file
/// it couldn't look for.
fn clear_up(change: &Unsettled) -> (ChangeState, Vec<PathBuf>, Option<PathBuf>) {
    let parent = change.path.parent().unwrap_or(Path::new(""));
    let temp = change.folder.join(parent).join(&change.temp);
    // Nothing of the file is written before its folder is noted.
    let may_have_temp = || change.folder_inode.map(|_| temp.clone());
    // Through no link: one put in the folder's place since leads nowhere.
    let folder = Folder::real(&change.folder).and_then(|top| top.down_while_there(parent));
    let Ok(folder) = folder else {
        return (ChangeState::Unknown, Vec::new(), may_have_temp());
    };
    // The recorded place is the path, and the folder noted for it: one renamed,
    // moved or replaced since then says nothing of the file.
    let is_noted =
        |noted| folder.below() == parent && folder.inode().is_ok_and(|inode| inode == noted);
    let mut left = Vec::new();
    let mut unseen = None;
    let state = match change.folder_inode {
        None => ChangeState::NotWritten,
        Some(noted) if is_noted(noted) => {
            let state = state_of(&folder, change);
            if keeps_temp(&folder, change, state) {
                left.push(temp.clone());
            }
            state
        }
        Some(_) => {
            unseen = may_have_temp();
            ChangeState::Unknown
        }
    };
    // Only empty ones go, so those that hold the file stay.
    left.extend(remove_folders(&change.folder, &change.made_folders));
    (state, left, unseen)
}

/// Removes the temporary file if it holds what Rook was writing, or the old
/// version once the change is known. True if something under its name stays.
fn keeps_temp(folder: &Folder, change: &Unsettled, state: ChangeState) -> bool {
    let is_known = state != ChangeState::Unknown;
    match folder.hash(&change.temp) {
        Ok(None) => false,
        Ok(Some(hash))
            if hash == change.new_hash || (is_known && Some(hash) == change.old_hash) =>
        {
            folder.remove(&change.temp).is_err()
        }
        _ => true,
    }
}

/// What the name the file was to have says of the change.
fn state_of(folder: &Folder, change: &Unsettled) -> ChangeState {
    match folder.hash(change.path.file_name().unwrap_or_default()) {
        // A file that was there and is gone says nothing of what Rook did.
        Ok(None) if change.old_hash.is_none() => ChangeState::NotWritten,
        Ok(Some(hash)) if hash == change.new_hash => ChangeState::Written,
        Ok(Some(hash)) if Some(hash) == change.old_hash => ChangeState::NotWritten,
        _ => ChangeState::Unknown,
    }
}
