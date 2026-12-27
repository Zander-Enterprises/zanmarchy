//! A chat's notes (#211): saved from what the owner asks it to remember, given
//! to its engine, held against the conversation that has them, and noted by
//! number under each answer. Which ones fit is decided in `prompt`.

use std::path::Path;

use super::Inner;
use super::view::What;
use crate::engines::EngineError;
use crate::memory::{EngineKind, NoteText, for_chat, remember};
use crate::policy::Refusal;
use crate::store::notes::{Note, NoteId, NotesUsed, Remembered};
use crate::store::{Message, MessageId, SessionId, Store};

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

/// Saves what the owner's new message asks Rook to remember, for the chat's
/// project or for everywhere, and marks the message with what came of it.
/// Returns a note made now.
pub(super) fn remember(
    store: &mut Store,
    message: &mut Message,
    project: Option<&Path>,
) -> Option<NoteId> {
    let words = remember::asked(&message.content)?;
    let asked = NoteText::new(words);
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

impl Inner {
    /// The notes an engine of this kind may get now, for a chat in the project
    /// folder `project`, or in Home with none. With memory off the store isn't
    /// asked.
    pub(super) fn notes_for(
        &self,
        project: Option<&Path>,
        kind: EngineKind,
    ) -> Result<Vec<Note>, EngineError> {
        let is_on = (self.desk.memory_on)();
        let notes = match is_on {
            true => {
                let mut now = self.lock();
                let store = now.store(&self.desk);
                store
                    .and_then(|store| Ok(store.notes()?))
                    .map_err(|error| {
                        refused(format!(
                            "Rook could not read its notes, so nothing was sent: {}",
                            error.message
                        ))
                    })?
            }
            false => Vec::new(),
        };
        Ok(for_chat(notes, is_on, project, kind).notes)
    }

    /// Refuses to send if a note that would go to the engine, or that its
    /// conversation has, was taken back meanwhile.
    pub(super) fn notes_stand(
        &self,
        held: &[Note],
        project: Option<&Path>,
        kind: EngineKind,
    ) -> Result<(), EngineError> {
        if all_stand(held, &self.notes_for(project, kind)?) {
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
