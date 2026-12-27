//! Which model answers: the owner's choice for all chats, and the model pinned
//! to one chat (#60). The runtime lists and loads them; this saves the choice
//! and refuses a change while any answer is being written.

use super::view::{ChatError, ErrorKind};
use super::{Chats, Desk, Now};
use crate::runtime::machines::ChosenMachine;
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

    /// Before this chat gets a pin: ends its cloud answer, then asks as for any
    /// change of the model.
    pub fn check_pin(&self, id: i64) -> Result<(), ChatError> {
        self.stop_cloud_answer(id);
        self.check_model_change(id)
    }

    /// Pins `model` to one chat, or unpins it with `None`. Only this chat is
    /// changed, and a pin wins over the choice for all chats. Both are a model of
    /// this PC, so a cloud chat is a local one from here on.
    pub fn pin_model(&self, id: i64, model: Option<&str>) -> Result<(), ChatError> {
        self.stop_cloud_answer(id);
        let (inner, id) = (&self.inner, SessionId(id));
        let mut now = inner.lock();
        now.may_change_model(&inner.desk, id)?;
        let store = now.store(&inner.desk)?;
        // The mark first: a failure in between leaves the chat on this PC.
        store.set_session_cloud(id, false)?;
        if !store.pin_model(id, model)? {
            return Err(ChatError::no_session(id));
        }
        Ok(())
    }

    /// The other machine the owner lets Rook use. None before the first choice,
    /// or if what is saved can't be read any more.
    pub(crate) fn machine(&self) -> Result<Option<ChosenMachine>, ChatError> {
        let inner = &self.inner;
        let saved = inner.lock().store(&inner.desk)?.machine()?;
        Ok(saved.and_then(|text| serde_json::from_str(&text).ok()))
    }

    pub(crate) fn set_machine(&self, machine: Option<&ChosenMachine>) -> Result<(), ChatError> {
        let text = machine.map(serde_json::to_string).transpose();
        let text = text.map_err(|error| ChatError::new(ErrorKind::Internal, error.to_string()))?;
        let inner = &self.inner;
        let mut now = inner.lock();
        Ok(now.store(&inner.desk)?.set_machine(text.as_deref())?)
    }
}
