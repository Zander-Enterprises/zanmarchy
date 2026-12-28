//! A chat's mode: which of its reads get no card, and the list of those.

use std::path::Path;

use super::view::{ChatError, ErrorKind, Private, What};
use super::{Card, Chats, Inner, Now};
use crate::engines::EngineError;
use crate::policy::{Mode, Policy};
use crate::store::{MessageId, SessionId};

/// The mode of a new chat, and of one with no mode kept, as after a restart.
/// The owner decided it (#59). Forgetting a picked mode can only ask more.
pub const NEW_CHAT_MODE: Mode = Mode::AskAlways;

/// The most files one answer reads without a card. One that goes on is ended.
pub(super) const MAX_UNASKED: usize = 200;

impl Chats {
    /// Sets the mode of a session's next answers. Not while one is written, so
    /// neither a running answer nor an open card changes its mode.
    pub fn set_mode(&self, id: i64, mode: Mode) -> Result<(), ChatError> {
        let (inner, id) = (&self.inner, SessionId(id));
        let session = inner.lock().may_ask(&inner.desk, id)?;
        if mode == Mode::ReadInFolder && session.cloud {
            return Err(ChatError::new(
                ErrorKind::Refused,
                "Rook always asks in a cloud chat, as each file it reads leaves this PC",
            ));
        }
        // Looking at the folder may be slow, so without the lock.
        if mode == Mode::ReadInFolder && !inner.offers_reading(&inner.usable(&session.folder)?) {
            return Err(ChatError::new(
                ErrorKind::Refused,
                "Rook always asks in a chat whose folder is your home folder or holds it",
            ));
        }
        let mut now = inner.lock();
        // An answer or a relink may have come since.
        now.may_ask_again(&inner.desk, id, &session)?;
        now.live.entry(id).or_default().mode = Some(mode);
        Ok(())
    }
}

impl Inner {
    /// Whether a chat in `folder`, a real path, can read without asking.
    pub(super) fn offers_reading(&self, folder: &Path) -> bool {
        Policy::new(&self.desk.var).is_ok_and(|policy| !policy.holds_home(folder))
    }

    /// Lists what the mode lets the engine read. It comes before the engine gets
    /// the yes, so that nothing is read unlisted.
    pub(super) fn add_unasked(
        &self,
        id: SessionId,
        answer: MessageId,
        card: Card,
    ) -> Result<(), EngineError> {
        let mut now = self.lock();
        now.writing(id, answer)?;
        let files = card.into_reads();
        let live = now.live.entry(id).or_default();
        let listed = live.unasked.entry(answer.0).or_default();
        if listed.len() + files.len() > MAX_UNASKED {
            return Err(EngineError::Failed(format!(
                "it went on to read more than {MAX_UNASKED} files without asking"
            )));
        }
        listed.extend(files.iter().cloned());
        let read = What::Unasked {
            answer: answer.0,
            files: Private(files),
        };
        now.tell(id, read);
        Ok(())
    }
}

impl Now {
    /// The mode of the session.
    pub(super) fn mode(&self, id: SessionId) -> Mode {
        let picked = self.live.get(&id).and_then(|live| live.mode);
        picked.unwrap_or(NEW_CHAT_MODE)
    }

    /// Takes the session back to the mode of a new chat.
    pub(super) fn forget_mode(&mut self, id: SessionId) {
        if let Some(live) = self.live.get_mut(&id) {
            live.mode = None;
        }
    }
}
