//! The record of the changes one answer asks for (#59). Each call takes the
//! chat's lock by itself, so that none is held while the writer works on the
//! owner's files.

use super::view::{Private, What};
use super::{Inner, Now};
use crate::store::changes::{ChangeId, ChangeState, Planned};
use crate::store::{MessageId, SessionId};
use crate::writer::{Journal, Unrecorded};

pub(super) struct Ledger<'a> {
    pub(super) inner: &'a Inner,
    pub(super) session: SessionId,
    pub(super) answer: MessageId,
}

impl Journal for Ledger<'_> {
    fn record(&self, planned: &Planned<'_>) -> Result<ChangeId, Unrecorded> {
        let mut now = self.inner.lock();
        if now.writing(self.session, self.answer).is_err() {
            return Err(Unrecorded::Stopped);
        }
        let store = now.store(&self.inner.desk);
        let store = store.map_err(|error| Unrecorded::Failed(error.message))?;
        let recorded = store.record_change(self.session, self.answer, planned);
        let recorded = recorded.map_err(|error| Unrecorded::Failed(error.to_string()))?;
        recorded.ok_or(Unrecorded::Full)
    }

    fn record_folder(&self, change: ChangeId, inode: u64) -> Result<(), String> {
        let mut now = self.inner.lock();
        let store = now.store(&self.inner.desk);
        let store = store.map_err(|error| error.message)?;
        let recorded = store.record_folder(change, inode);
        recorded.map_err(|error| error.to_string())
    }

    fn record_file(&self, change: ChangeId, inode: u64) -> Result<(), String> {
        let mut now = self.inner.lock();
        let store = now.store(&self.inner.desk);
        let store = store.map_err(|error| error.message)?;
        let recorded = store.record_file(change, inode);
        recorded.map_err(|error| error.to_string())
    }

    fn still_wanted(&self) -> bool {
        self.inner.lock().writing(self.session, self.answer).is_ok()
    }

    fn tell(&self, words: &str) {
        let mut now = self.inner.lock();
        // A running answer keeps them under it until it ends (`Now::end`). A
        // refused call may show them too, but the window drops those of a chat
        // that isn't on the screen.
        let writing = now.writing(self.session, self.answer).ok();
        let is_running = writing.is_some();
        if let Some(writing) = writing {
            writing.owed.push(words.to_string());
        }
        // Under the answer at once too, so that a crash can't lose them.
        let store = now.store(&self.inner.desk).ok();
        let problem = store.and_then(|store| store.tell_owner(self.answer, words).ok());
        // An answer that has ended brings them to the window no other way.
        if let Some(problem) = problem.filter(|_| !is_running) {
            let told = What::Told {
                answer: self.answer.0,
                problem: Private(problem),
            };
            now.tell(self.session, told);
        }
    }

    fn settle(&self, change: ChangeId, state: ChangeState, note: Option<&str>) -> bool {
        let mut now = self.inner.lock();
        let Ok(store) = now.store(&self.inner.desk) else {
            return false;
        };
        // A row that can't be saved stays planned, and the next start settles
        // it from what is on the disk.
        let is_saved = store.settle_change(change, state, note).is_ok();
        // Listed either way: one that stays planned shows that Rook can't tell.
        now.tell_change(self, change);
        is_saved
    }
}

impl Now {
    /// Sends the window how a change of `ledger`'s answer is listed now.
    pub(super) fn tell_change(&mut self, ledger: &Ledger<'_>, change: ChangeId) {
        let Ok(store) = self.store(&ledger.inner.desk) else {
            return;
        };
        if let Ok(Some(listed)) = store.listed_change(change) {
            let changed = What::Changed {
                answer: ledger.answer.0,
                file: Private(listed.into()),
            };
            self.tell(ledger.session, changed);
        }
    }
}
