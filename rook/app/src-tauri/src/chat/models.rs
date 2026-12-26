//! Which model answers: the owner's choice for all chats, and the model pinned
//! to one chat (#60). The runtime lists and loads them; this saves the choice
//! and refuses a change while any answer is being written.

use super::view::{ChatError, ErrorKind};
use super::{Chats, Desk, Now};
use crate::store::SessionId;

impl Now {
    /// One model is loaded at a time, so an answer in any chat holds it.
    fn may_change_model(&mut self, desk: &Desk, id: SessionId) -> Result<(), ChatError> {
        if self.live.values().any(|live| live.writing.is_some()) {
            return Err(ChatError::new(
                ErrorKind::Busy,
                "an answer is still being written; stop it or wait",
            ));
        }
        self.may_ask(desk, id).map(drop)
    }
}

impl Chats {
    /// The model chosen for every chat, which Rook's start loads. A store that
    /// can't be read counts as no choice; a conversation says what is wrong.
    pub fn chosen_model(&self) -> Option<String> {
        let inner = &self.inner;
        let mut now = inner.lock();
        now.store(&inner.desk).ok()?.chosen_model().ok()?
    }

    /// Asked before the runtime loads the model, which the save below follows.
    pub fn check_model_change(&self, id: i64) -> Result<(), ChatError> {
        let (inner, id) = (&self.inner, SessionId(id));
        inner.lock().may_change_model(&inner.desk, id)
    }

    /// Saves `model` as the choice for every chat. Messages after this use it,
    /// unless the chat has a pin of its own.
    pub fn choose_model(&self, id: i64, model: &str) -> Result<(), ChatError> {
        let (inner, id) = (&self.inner, SessionId(id));
        let mut now = inner.lock();
        now.may_change_model(&inner.desk, id)?;
        now.store(&inner.desk)?.set_chosen_model(Some(model))?;
        Ok(())
    }

    /// Pins `model` to one chat, or unpins it with `None`. Only this chat is
    /// changed, and a pin wins over the choice for all chats.
    pub fn pin_model(&self, id: i64, model: Option<&str>) -> Result<(), ChatError> {
        let (inner, id) = (&self.inner, SessionId(id));
        let mut now = inner.lock();
        now.may_change_model(&inner.desk, id)?;
        if !now.store(&inner.desk)?.pin_model(id, model)? {
            return Err(ChatError::no_session(id));
        }
        Ok(())
    }
}
