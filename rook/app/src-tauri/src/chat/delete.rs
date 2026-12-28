//! Deleting a chat: when it is refused, and what goes with its rows in the store.

use super::view::{ChatError, ErrorKind};
use super::{Chats, Now};
use crate::store::{Holds, SessionId, Store};

impl Chats {
    /// The files Rook may have left in this chat's folder, which deleting it
    /// leaves there. Some can hold the owner's text.
    pub fn kept_files(&self, id: i64) -> Result<Vec<String>, ChatError> {
        let mut now = self.inner.lock();
        let kept = now.store(&self.inner.desk)?.kept_files(SessionId(id))?;
        let kept = kept.iter().map(|path| path.to_string_lossy().into_owned());
        Ok(kept.collect())
    }

    /// How many messages a delete of this chat would take, and how many notes
    /// saved from it would stay.
    pub fn holds(&self, id: i64) -> Result<Holds, ChatError> {
        let mut now = self.inner.lock();
        Ok(now.store(&self.inner.desk)?.holds(SessionId(id))?)
    }

    /// Deletes a chat with its messages, and forgets what Rook holds of it. Not
    /// while it answers, nor if it holds another number of `messages` than the
    /// owner was asked about. One that is gone already is no error. The chat is
    /// deleted also if the engine's copy of it stays; then this says so.
    pub fn delete(&self, id: i64, messages: u32) -> Result<Option<String>, ChatError> {
        let (inner, id) = (&self.inner, SessionId(id));
        let mut now = inner.lock();
        now.at_rest(id)?;
        let store = now.store(&inner.desk)?;
        as_asked(store, id, messages)?;
        // First, so that a store that fails leaves everything as it was.
        store.delete_session(id)?;
        let live = now.live.remove(&id);
        // What the window hasn't had yet holds the chat's words.
        now.events.retain(|event| event.session != id.0);
        let kept = now.kept.take_if(|kept| kept.session == id);
        drop(now);
        // Ending a conversation or an engine may take a while, so not under
        // the lock. The conversation first, which may still use its engine.
        drop(kept);
        let discarder = live.and_then(|live| live.discarder);
        let why = discarder.and_then(|discard| discard().err());
        Ok(why.map(copy_stays))
    }
}

/// Refuses a yes for a chat that is still there with another number of messages
/// than the question said. Called under the lock that adds messages.
fn as_asked(store: &Store, id: SessionId, messages: u32) -> Result<(), ChatError> {
    if store.session(id)?.is_none() || store.holds(id)?.messages == messages {
        return Ok(());
    }
    Err(ChatError::new(
        ErrorKind::Changed,
        "this chat's messages changed after you were asked. Read the question again",
    ))
}

/// What the owner is told when a chat is deleted and the engine's copy may not
/// be: another start may be removing it just then. Rook clears old folders when
/// it starts OpenCode. That of one that did not end stays locked until Rook closes.
fn copy_stays(why: String) -> String {
    format!(
        "The chat is deleted, but a copy of it that OpenCode kept may still be on this PC: {why}. \
         Rook tries again when it next starts OpenCode; if OpenCode did not end, only after \
         you close and reopen Rook."
    )
}

impl Now {
    /// Refuses while the chat answers or waits for a permission, while its
    /// thread still ends an answer, which holds the chat's words and may yet
    /// write a file or keep its conversation, and while a change is undone.
    pub(super) fn at_rest(&self, id: SessionId) -> Result<(), ChatError> {
        let live = self.live.get(&id);
        let busy = |why: &str| Err(ChatError::new(ErrorKind::Busy, why));
        if live.is_some_and(|live| live.is_undoing) {
            return busy("Rook is undoing a change here; try again in a moment");
        }
        if live.is_some_and(|live| live.writing.is_some()) {
            return busy("stop the answer first");
        }
        if live.is_some_and(|live| live.has_thread) {
            return busy("Rook is still ending the last answer here; try again in a moment");
        }
        Ok(())
    }
}
