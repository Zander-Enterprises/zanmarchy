//! Undo for one change of a chat (#59): the question, the owner's one-use yes,
//! and the record. The page names a change by its number, never a file.

use std::ffi::OsStr;
use std::path::Path;

use serde::Serialize;

use super::ledger::Ledger;
use super::view::{ChatError, ErrorKind};
use super::{Chats, Inner};
use crate::confirm::{Action, Dangerous, Refused, State};
use crate::git::trash::Trash;
use crate::policy::Policy;
use crate::store::SessionId;
use crate::store::changes::{ChangeId, ChangeState, Undoable};
use crate::writer::{self, Ready, UndoJournal};

/// What the owner is asked before a change is undone.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct UndoQuestion {
    /// The whole path of the file.
    pub file: String,
    /// Rook created the file, so a yes moves it to the Trash.
    pub to_trash: bool,
    /// The yes carries it back. It counts once.
    pub token: String,
}

/// Keeps answers out of a chat until the undo is over, however it ends.
pub(super) struct Busy<'a> {
    inner: &'a Inner,
    session: SessionId,
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        let mut now = self.inner.lock();
        if let Some(live) = now.live.get_mut(&self.session) {
            live.is_undoing = false;
        }
    }
}

impl Chats {
    /// Whether the change can be undone, and if so the question for the owner.
    /// Changes nothing.
    pub fn undo_ask(&self, id: i64, change: i64) -> Result<UndoQuestion, ChatError> {
        let (id, change) = (SessionId(id), ChangeId(change));
        let (record, ready) = self.inner.look_to_undo(id, change)?;
        let asked = self.inner.asked.ask(
            &record.folder.join(&record.path),
            undo_of(id, change),
            state_of(&ready),
            String::new(),
        );
        let asked = asked.map_err(|error| {
            ChatError::new(ErrorKind::Internal, format!("Rook couldn't ask: {error}"))
        })?;
        Ok(UndoQuestion {
            file: ready.file().display().to_string(),
            to_trash: ready.is_created,
            token: asked.token,
        })
    }

    /// Undoes the change, at the owner's yes to the question with `token`.
    pub fn undo(&self, id: i64, change: i64, token: &str) -> Result<(), ChatError> {
        let (inner, id, change) = (&self.inner, SessionId(id), ChangeId(change));
        let _busy = inner.begin_undo(id)?;
        let (record, ready) = inner.look_to_undo(id, change)?;
        let place = record.folder.join(&record.path);
        inner
            .asked
            .check(Some(token), &place, &undo_of(id, change), &state_of(&ready))
            .map_err(unconfirmed)?;
        let trash = Trash::of(|name| (inner.desk.var)(name))
            .map_err(|error| ChatError::new(ErrorKind::Refused, error.to_string()))?;
        let ledger = Ledger {
            inner,
            session: id,
            answer: record.answer,
        };
        writer::undo(ready, &ledger, &trash).map_err(|why| ChatError::new(ErrorKind::Refused, why))
    }
}

/// Why a yes doesn't count. `confirm` words a changed state for Git.
fn unconfirmed(why: Refused) -> ChatError {
    let why = match why {
        Refused::StateChanged => {
            "The file changed after you were asked, so nothing was done. Ask again.".to_string()
        }
        why => why.to_string(),
    };
    ChatError::new(ErrorKind::Refused, why)
}

/// What a question and its yes are about.
fn undo_of(session: SessionId, change: ChangeId) -> Action {
    Action {
        kind: Dangerous::UndoChange,
        target: format!("{} {}", session.0, change.0),
    }
}

fn state_of(ready: &Ready) -> State {
    State::new(&[("file", &ready.mark())])
}

impl Inner {
    /// Marks the chat as undoing, if nothing else is under way in it.
    pub(super) fn begin_undo(&self, id: SessionId) -> Result<Busy<'_>, ChatError> {
        let mut now = self.lock();
        now.at_rest(id)?;
        if !now.claimed.is_empty() {
            let why = "Rook is removing a worktree; try again in a moment";
            return Err(ChatError::new(ErrorKind::Busy, why));
        }
        now.live.entry(id).or_default().is_undoing = true;
        Ok(Busy {
            inner: self,
            session: id,
        })
    }

    /// The record of a change of this chat, and what undoing it takes, if the
    /// disk allows it now. `undo` calls it with the chat marked as undoing.
    fn look_to_undo(
        &self,
        id: SessionId,
        change: ChangeId,
    ) -> Result<(Undoable, Ready), ChatError> {
        let refused = |why: String| ChatError::new(ErrorKind::Refused, why);
        let mut now = self.lock();
        if now.closing {
            return Err(ChatError::new(ErrorKind::Closing, "Rook is closing"));
        }
        // An answer may write files, also while its thread ends it.
        let live = now.live.get(&id);
        if live.is_some_and(|live| live.writing.is_some() || live.has_thread) {
            return Err(ChatError::new(
                ErrorKind::Busy,
                "Rook is answering here; undo the change once the answer has ended",
            ));
        }
        let store = now.store(&self.desk)?;
        let session = store.session(id)?.ok_or(ChatError::no_session(id))?;
        let record = store.undoable(id, change)?;
        let record = record.ok_or_else(|| refused("this chat has no such change".into()))?;
        drop(now);
        // The chat's folder, as for a message: relinked, it is another one.
        if self.usable(&session.folder)? != record.folder {
            return Err(refused(other_folder(&record.folder)));
        }
        let policy = Policy::new(&self.desk.var).map_err(|why| refused(why.for_owner()))?;
        let ready = writer::look(&policy, &record).map_err(refused)?;
        Ok((record, ready))
    }
}

fn other_folder(folder: &Path) -> String {
    format!(
        "Rook did not undo the change: it was made in {folder:?}, and this conversation has \
         another folder now. Nothing was changed."
    )
}

impl UndoJournal for Ledger<'_> {
    fn begin(&self, change: ChangeId, temp: Option<&OsStr>) -> Result<(), String> {
        let mut now = self.inner.lock();
        let store = now.store(&self.inner.desk);
        let store = store.map_err(|error| error.message)?;
        let begun = store.begin_undo(change, temp);
        begun.map_err(|error| error.to_string())
    }

    fn name_temp(&self, change: ChangeId, temp: &OsStr) -> Result<(), String> {
        let mut now = self.inner.lock();
        let store = now.store(&self.inner.desk);
        let store = store.map_err(|error| error.message)?;
        let named = store.name_undo_temp(change, temp);
        named.map_err(|error| error.to_string())
    }

    fn name_undo_file(&self, change: ChangeId, inode: u64) -> Result<(), String> {
        let mut now = self.inner.lock();
        let store = now.store(&self.inner.desk);
        let store = store.map_err(|error| error.message)?;
        let named = store.name_undo_file(change, inode);
        named.map_err(|error| error.to_string())
    }

    fn may_go_on(&self) -> bool {
        !self.inner.lock().closing
    }

    fn settle_undo(&self, change: ChangeId, state: ChangeState, words: Option<&str>) -> bool {
        let mut now = self.inner.lock();
        let Ok(store) = now.store(&self.inner.desk) else {
            return false;
        };
        // One that can't be saved stays as undoing, and the next start settles it.
        let is_saved = store.settle_undo(change, state, words).is_ok();
        now.tell_change(self, change);
        is_saved
    }
}
