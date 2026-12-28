//! The memory switch of one chat (#211): what its engine then gets, what it
//! saves, when it can be turned, and that nothing goes while it can't be read.

use std::sync::atomic::Ordering;

use super::*;
use crate::memory::NoteText;
use crate::store::Role;
use crate::store::notes::{Note, NoteId, Remembered};

/// What the prompt calls the notes.
const KEPT: &str = "The owner keeps these notes in Rook";
const ASK: &str = "Remember that I use pnpm";

impl Room {
    fn chat_store(&self) -> Store {
        Store::open(&self.db()).unwrap()
    }

    fn a_note(&self, words: &str) -> NoteId {
        let words = NoteText::new(words).unwrap();
        self.chat_store().add_note(&words, None, None).unwrap()
    }

    fn all_notes(&self) -> Vec<Note> {
        self.chat_store().notes().unwrap()
    }

    /// Sends, and returns the engine's start and prompt once the answer is complete.
    fn ask_and_hear(&self, chats: &Chats, id: i64, message: &str) -> (usize, String) {
        self.stage.plays(complete("ok"));
        let answer = chats.send(id, message.into()).unwrap();
        assert_eq!(self.end_of(answer).0, State::Complete);
        let (start, _, prompt) = self.stage.log().prompts.pop().unwrap();
        (start, prompt)
    }

    /// Breaks the reading of every chat's memory switch, behind Rook's back.
    fn hides_the_switch(&self) {
        let conn = rusqlite::Connection::open(self.db()).unwrap();
        conn.execute_batch("ALTER TABLE sessions RENAME COLUMN memory_off TO hidden")
            .unwrap();
    }
}

#[test]
fn a_chat_with_memory_off_gets_no_notes_and_another_chat_still_does() {
    let room = Room::new("chat-memory-off");
    let note = room.a_note("Use tabs");
    let chats = room.chats();
    let (id, other) = (room.session(), room.session());
    chats.set_memory(id, false).unwrap();
    let (_, prompt) = room.ask_and_hear(&chats, id, "why?");
    assert!(
        !prompt.contains(KEPT) && !prompt.contains("Use tabs"),
        "{prompt}"
    );
    assert_eq!(room.saved(id)[1].notes, NotesUsed::default());
    assert!(
        room.ask_and_hear(&chats, other, "why?")
            .1
            .contains("Use tabs")
    );
    // The note stays, and the chat gets it again once switched back.
    assert_eq!(room.all_notes()[0].id, note);
    chats.set_memory(id, true).unwrap();
    assert!(room.ask_and_hear(&chats, id, "and?").1.contains("Use tabs"));
}

#[test]
fn switching_off_ends_the_use_of_the_conversation_that_has_the_notes() {
    let room = Room::new("chat-memory-kept");
    room.a_note("Use tabs");
    let chats = room.chats();
    let id = room.session();
    assert_eq!(room.ask_and_hear(&chats, id, "one").0, 1);
    assert_eq!(room.ask_and_hear(&chats, id, "two").0, 1);
    chats.set_memory(id, false).unwrap();
    let (start, prompt) = room.ask_and_hear(&chats, id, "three");
    assert_eq!(start, 2);
    assert!(
        !prompt.contains(KEPT) && !prompt.contains("Use tabs"),
        "{prompt}"
    );
}

#[test]
fn a_retry_gets_no_notes_once_the_chats_memory_is_off() {
    let room = Room::new("chat-memory-retry");
    room.a_note("Use tabs");
    let chats = room.chats();
    let id = room.session();
    room.stage.plays([Does::Say("a bad part"), Does::Crash]);
    let failed = chats.send(id, "why?".into()).unwrap();
    assert_eq!(room.end_of(failed).0, State::Failed);
    assert!(room.stage.log().prompts[0].2.contains("Use tabs"));
    chats.set_memory(id, false).unwrap();
    room.stage.plays(complete("good"));
    let again = chats.retry(id).unwrap();
    assert_eq!(room.end_of(again).0, State::Complete);
    let (_, _, prompt) = room.stage.log().prompts.pop().unwrap();
    assert!(prompt.contains("why?"), "{prompt}");
    assert!(!prompt.contains("Use tabs"), "{prompt}");
}

#[test]
fn with_the_chats_memory_off_nothing_is_saved_and_the_chat_says_why() {
    let room = Room::new("chat-memory-remember");
    let chats = room.chats();
    let id = room.session();
    chats.set_memory(id, false).unwrap();
    assert_eq!(room.ask_and_hear(&chats, id, ASK).1, ASK);
    assert!(room.all_notes().is_empty());
    let mine = room.saved(id).into_iter().find(|m| m.role == Role::User);
    let why = "notes are off for this chat".to_string();
    assert_eq!(mine.unwrap().remembered, Some(Remembered::Refused(why)));
}

/// The switch is turned after the chat was looked at, and before the question is saved.
#[test]
fn a_switch_turned_while_a_question_is_prepared_holds_for_it() {
    let room = Room::new("chat-memory-meanwhile");
    room.a_note("Use tabs");
    let id = room.session();
    let db = room.db();
    let mut desk = room.desk();
    let engine = desk.engine;
    desk.engine = Box::new(move |pinned| {
        let mut store = Store::open(&db).unwrap();
        store.set_memory_off(SessionId(id), true).unwrap();
        engine(pinned)
    });
    let chats = Chats::new(desk).unwrap();
    let (_, prompt) = room.ask_and_hear(&chats, id, ASK);
    assert_eq!(prompt, ASK);
    assert_eq!(room.all_notes().len(), 1);
}

#[test]
fn a_chats_memory_switch_changes_only_at_rest() {
    let room = Room::new("chat-memory-rest");
    let chats = room.chats();
    let id = room.session();
    let is_off = || {
        room.chat_store()
            .session(SessionId(id))
            .unwrap()
            .unwrap()
            .memory_off
    };
    let kind = |change: Result<(), ChatError>| change.unwrap_err().kind;

    room.stage.plays([Does::Wait, Does::Done(None)]);
    let answer = chats.send(id, "go".into()).unwrap();
    assert_eq!(kind(chats.set_memory(id, false)), ErrorKind::Busy);
    assert!(!is_off());
    room.stage.go();
    assert_eq!(room.end_of(answer).0, State::Complete);

    assert_eq!(kind(chats.set_memory(99, false)), ErrorKind::NoSession);
    chats.close();
    assert_eq!(kind(chats.set_memory(id, false)), ErrorKind::Closing);
    assert!(!is_off());
}

#[test]
fn the_view_says_both_switches() {
    let room = Room::new("chat-memory-view");
    let chats = room.chats();
    let id = room.session();
    let both = || {
        let view = chats.open(Some(id)).unwrap();
        (view.memory_on, view.memory_off)
    };
    assert_eq!(both(), (true, false));
    chats.set_memory(id, false).unwrap();
    assert_eq!(both(), (true, true));
    room.memory_off.store(true, Ordering::SeqCst);
    assert_eq!(both(), (false, true));
}

#[test]
fn a_chat_whose_switch_cant_be_read_sends_nothing() {
    let room = Room::new("chat-memory-unreadable");
    let chats = room.chats();
    let id = room.session();
    chats.open(Some(id)).unwrap();
    room.hides_the_switch();
    let sent = chats.send(id, "go".into());
    assert_eq!(sent.unwrap_err().kind, ErrorKind::Store);
    assert!(room.stage.log().prompts.is_empty());
    assert!(room.saved(id).is_empty());
}

/// Starting can take long, and the switch is read again after it.
#[test]
fn a_switch_that_cant_be_read_when_the_engine_has_started_sends_nothing() {
    let room = Room::new("chat-memory-unreadable-late");
    room.a_note("Use tabs");
    let chats = room.chats();
    let id = room.session();
    room.stage.starts_slowly();
    room.stage.plays(complete("ok"));
    let answer = chats.send(id, "go".into()).unwrap();
    room.engine_did(|log| log.waits == 1);
    room.hides_the_switch();
    room.stage.go();
    let (state, _, problem) = room.end_of(answer);
    assert_eq!(state, State::Failed);
    assert!(problem.contains("so nothing was sent"), "{problem}");
    assert!(room.stage.log().prompts.is_empty());
}
