//! A chat's notes (#211): saved from what the owner asks it to remember, given
//! to its engine, held against the conversation that has them, and noted by
//! number under each answer. Which ones fit is decided in `prompt`.

use std::path::Path;

use super::view::{ChatError, What};
use super::{Chats, Inner};
use crate::engines::EngineError;
use crate::memory::{EngineKind, NoteText, for_chat, remember};
use crate::policy::Refusal;
use crate::store::notes::{Note, NoteId, NotesUsed, Remembered};
use crate::store::{Message, MessageId, Session, SessionId, Store};

/// The notes of one conversation of an engine.
pub(super) struct Given {
    /// Its place's notes as they were then, those that didn't fit included.
    pub eligible: Vec<Note>,
    /// What each of its answers got.
    pub used: NotesUsed,
}

impl Given {
    /// The notes the engine has the words of.
    pub fn sent(&self) -> Vec<Note> {
        let sent = self.eligible.iter();
        let sent = sent.filter(|note| self.used.used.contains(&note.id.0));
        sent.cloned().collect()
    }
}

/// Whether a chat has memory (#211): the switch for all chats and its own.
pub(super) fn has_memory(is_on_for_all: bool, chat: &Session) -> bool {
    is_on_for_all && !chat.memory_off
}

/// Which switch keeps a chat from saving notes, if one does.
pub(super) fn switched_off(is_on_for_all: bool, chat: &Session) -> Option<&'static str> {
    match (is_on_for_all, chat.memory_off) {
        (false, _) => Some("notes are off for all chats"),
        (true, true) => Some("notes are off for this chat"),
        (true, false) => None,
    }
}

/// Saves what the owner's new message asks Rook to remember, for the chat's
/// project or for everywhere, and marks the message with what came of it.
/// With notes off (`off` names the switch) it saves nothing and says so.
/// Returns a note made now.
pub(super) fn remember(
    store: &mut Store,
    message: &mut Message,
    project: Option<&Path>,
    off: Option<&str>,
) -> Option<NoteId> {
    let words = remember::asked(&message.content)?;
    let asked = match off {
        Some(why) => Err(why.into()),
        None => NoteText::new(words),
    };
    match store.remember(message, asked, project) {
        Ok(made) => made,
        // The question is saved and still goes, and the chat says so.
        Err(error) => {
            let why = format!("Rook could not save it: {error}");
            // Noted in the store if it still can; the window hears it either way.
            if store.remember(message, Err(why.clone()), project).is_err() {
                message.remembered = Some(Remembered::Refused(why));
            }
            None
        }
    }
}

/// The notes without `own`, and `own` if it is among them. A conversation that
/// gets the message which made a note has its words from the message.
pub(super) fn set_apart(notes: Vec<Note>, own: Option<NoteId>) -> (Vec<Note>, Vec<Note>) {
    notes.into_iter().partition(|note| Some(note.id) != own)
}

/// Whether each of `held` is still among `now`, reading as it did.
fn all_stand(held: &[Note], now: &[Note]) -> bool {
    let stands = |held: &Note| {
        now.iter()
            .any(|note| note.id == held.id && note.text == held.text)
    };
    held.iter().all(stands)
}

/// Whether two looks found the same notes. Their order doesn't count.
pub(super) fn are_the_same(one: &[Note], other: &[Note]) -> bool {
    one.len() == other.len() && all_stand(one, other)
}

impl Chats {
    /// Turns one chat's memory on or off. Only at rest, as its mode.
    pub fn set_memory(&self, id: i64, on: bool) -> Result<(), ChatError> {
        let (inner, id) = (&self.inner, SessionId(id));
        let mut now = inner.lock();
        now.may_ask(&inner.desk, id)?;
        now.store(&inner.desk)?.set_memory_off(id, !on)?;
        Ok(())
    }
}

impl Inner {
    /// The notes an engine of this kind may get now, for the chat `id` in the
    /// project folder `project`, or in Home with none. With memory off for all
    /// chats the store isn't asked.
    pub(super) fn notes_for(
        &self,
        id: SessionId,
        project: Option<&Path>,
        kind: EngineKind,
    ) -> Result<Vec<Note>, EngineError> {
        let is_on_for_all = (self.desk.memory_on)();
        let notes = match is_on_for_all {
            true => self.read_notes(id, is_on_for_all)?,
            false => Vec::new(),
        };
        Ok(for_chat(notes, is_on_for_all, project, kind).notes)
    }

    /// The store's notes, or none for a chat with memory off.
    fn read_notes(&self, id: SessionId, is_on_for_all: bool) -> Result<Vec<Note>, EngineError> {
        let mut now = self.lock();
        let store = now.store(&self.desk);
        store
            .and_then(|store| {
                let chat = store.session(id)?.ok_or(ChatError::no_session(id))?;
                match has_memory(is_on_for_all, &chat) {
                    true => Ok(store.notes()?),
                    false => Ok(Vec::new()),
                }
            })
            .map_err(|error| {
                refused(format!(
                    "Rook could not read its notes, so nothing was sent: {}",
                    error.message
                ))
            })
    }

    /// Refuses to send if a note that would go to the engine, or that its
    /// conversation has, was taken back meanwhile.
    pub(super) fn notes_stand(
        &self,
        id: SessionId,
        held: &[Note],
        project: Option<&Path>,
        kind: EngineKind,
    ) -> Result<(), EngineError> {
        if all_stand(held, &self.notes_for(id, project, kind)?) {
            return Ok(());
        }
        Err(refused(
            "a note was changed or deleted, or memory was turned off, while this question \
             waited, so nothing was sent. Press Retry"
                .into(),
        ))
    }

    /// Saves under `answer` which notes its engine has, and tells the window.
    /// Also if the answer was stopped meanwhile: the engine got them.
    pub(super) fn note_answer(
        &self,
        id: SessionId,
        answer: MessageId,
        used: &NotesUsed,
    ) -> Result<(), EngineError> {
        if used.is_empty() {
            return Ok(());
        }
        let mut now = self.lock();
        let store = now.store(&self.desk);
        store
            .and_then(|store| Ok(store.set_answer_notes(answer, used)?))
            .map_err(|error| {
                refused(format!(
                    "Rook could not save which notes this answer got, so it ended it: {}",
                    error.message
                ))
            })?;
        let notes = used.clone();
        let answer = answer.0;
        now.tell(id, What::Notes { answer, notes });
        Ok(())
    }
}

fn refused(why: String) -> EngineError {
    EngineError::Refused(Refusal::new(why))
}
