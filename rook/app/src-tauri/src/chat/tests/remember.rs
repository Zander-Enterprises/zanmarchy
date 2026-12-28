//! What a chat saves as a note when the owner asks it to remember, and what
//! that does to the conversation that heard it.

use super::super::folders::FolderPick;
use super::*;
use crate::memory::NoteText;
use crate::store::Role;
use crate::store::notes::{Note, NoteId};

const ASK: &str = "Remember that I use pnpm";

impl Room {
    fn kept_notes(&self) -> Vec<Note> {
        Store::open(&self.db()).unwrap().notes().unwrap()
    }

    fn forgets(&self, note: NoteId) {
        Store::open(&self.db()).unwrap().delete_note(note).unwrap();
    }

    fn breaks(&self, sql: &str) {
        let conn = rusqlite::Connection::open(self.db()).unwrap();
        conn.execute_batch(sql).unwrap();
    }

    /// Sends, and returns the engine's start and prompt once the answer is complete.
    fn says(&self, chats: &Chats, id: i64, message: &str) -> (usize, String) {
        self.stage.plays(complete("ok"));
        let answer = chats.send(id, message.into()).unwrap();
        assert_eq!(self.end_of(answer).0, State::Complete);
        let (start, _, prompt) = self.stage.log().prompts.pop().unwrap();
        (start, prompt)
    }

    /// What is saved under the owner's `nth` message of the chat.
    fn under(&self, id: i64, nth: usize) -> Option<Remembered> {
        let mine = self.saved(id).into_iter().filter(|m| m.role == Role::User);
        mine.collect::<Vec<_>>().swap_remove(nth).remembered
    }

    /// What the window heard of the last question that began.
    fn heard(&self, chats: &Chats) -> Option<Remembered> {
        chats.close();
        let events = self.events(|_| true);
        let mut questions = events.into_iter().filter_map(|event| match event.what {
            What::Started { question, .. } => question,
            _ => None,
        });
        questions.next_back().unwrap().remembered
    }
}

#[test]
fn a_request_is_saved_for_the_chats_project_and_starts_no_new_conversation() {
    let room = Room::new("remember-project");
    let chats = room.chats();
    let id = room.session();
    room.says(&chats, id, "one");
    // The message goes as it was written, to the same conversation.
    assert_eq!(room.says(&chats, id, ASK), (1, ASK.to_string()));
    let note = room.kept_notes().remove(0);
    assert_eq!(note.text.0, "I use pnpm");
    assert_eq!(note.project, Some(room.scratch.project()));
    assert_eq!(note.chat.map(|chat| chat.0), Some(id));
    assert!(!note.cloud);
    assert_eq!(room.under(id, 1), Some(Remembered::Saved(note.id.0)));
    assert_eq!(room.under(id, 0), None);

    // It has the words already, so it goes on.
    assert_eq!(room.says(&chats, id, "two"), (1, "two".to_string()));
    // Taken back, it doesn't: and the message, repeated, saves nothing again.
    room.forgets(note.id);
    let (start, prompt) = room.says(&chats, id, "three");
    assert_eq!(start, 2);
    assert!(prompt.contains(ASK));
    assert_eq!(room.kept_notes(), []);
}

#[test]
fn a_first_message_is_not_given_its_own_note_beside_it() {
    let room = Room::new("remember-first");
    let words = NoteText::new("Use tabs").unwrap();
    let mut store = Store::open(&room.db()).unwrap();
    store.add_note(&words, None, None).unwrap();
    drop(store);
    let chats = room.chats();
    let id = room.session();
    let (start, prompt) = room.says(&chats, id, ASK);
    assert_eq!(start, 1);
    assert!(prompt.contains("Use tabs"));
    assert!(!prompt.contains("{\"note\":\"I use pnpm\"}"), "{prompt}");
    assert_eq!(room.says(&chats, id, "two"), (1, "two".to_string()));

    // A chat that didn't hear it is given it.
    let other = room.session();
    let (_, prompt) = room.says(&chats, other, "one");
    assert!(prompt.contains("{\"note\":\"I use pnpm\"}"), "{prompt}");
}

#[test]
fn a_home_chat_saves_for_everywhere() {
    let room = Room::new("remember-home");
    let chats = room.chats();
    let id = chats.create(&FolderPick::Home, &[]).unwrap();
    room.says(&chats, id, ASK);
    assert_eq!(room.kept_notes()[0].project, None);
}

#[test]
fn the_same_words_twice_in_one_place_are_one_note() {
    let room = Room::new("remember-twice");
    let chats = room.chats();
    let id = room.session();
    room.says(&chats, id, ASK);
    room.says(&chats, id, "please remember: I use pnpm.");
    let kept = room.kept_notes();
    assert_eq!(kept.len(), 1);
    assert_eq!(room.under(id, 1), Some(Remembered::Saved(kept[0].id.0)));
}

#[test]
fn with_memory_off_nothing_is_saved_and_the_chat_says_which_switch() {
    let room = Room::new("remember-off");
    room.memory_off.store(true, Ordering::SeqCst);
    let chats = room.chats();
    let id = room.session();
    room.says(&chats, id, ASK);
    assert_eq!(room.kept_notes(), []);
    let why = Remembered::Refused("notes are off for all chats".to_string());
    assert_eq!(room.under(id, 0), Some(why.clone()));
    assert_eq!(room.heard(&chats), Some(why));
}

#[test]
fn what_the_rules_refuse_is_said_without_its_words() {
    for message in [
        "remember that my password is hunter2-Xq9",
        &format!("remember: {}", "long ".repeat(101)),
    ] {
        let room = Room::new("remember-refused");
        let chats = room.chats();
        let id = room.session();
        room.says(&chats, id, message);
        assert_eq!(room.kept_notes(), []);
        let Some(Remembered::Refused(why)) = room.under(id, 0) else {
            panic!("nothing says why");
        };
        assert!(
            !why.contains("hunter2") && !why.contains("long long"),
            "{why}"
        );
        assert_eq!(room.heard(&chats), Some(Remembered::Refused(why)));
    }
}

#[test]
fn asking_again_saves_nothing() {
    let room = Room::new("remember-retry");
    let chats = room.chats();
    let id = room.session();
    room.stage.fails_next_send();
    let answer = chats.send(id, ASK.into()).unwrap();
    assert_eq!(room.end_of(answer).0, State::Failed);
    let note = room.kept_notes().remove(0);
    room.forgets(note.id);
    room.stage.plays(complete("ok"));
    let again = chats.retry(id).unwrap();
    assert_eq!(room.end_of(again).0, State::Complete);
    assert_eq!(room.kept_notes(), []);
}

/// The words are in the message, so taking the note back stops nothing.
#[test]
fn its_note_deleted_while_the_question_waits_holds_nothing_up() {
    let room = Room::new("remember-wait");
    let chats = room.chats();
    let id = room.session();
    room.stage.sends_slowly(true);
    room.stage.plays(complete("ok"));
    let answer = chats.send(id, ASK.into()).unwrap();
    room.engine_did(|log| log.waits == 1);
    let note = room.kept_notes().remove(0);
    room.forgets(note.id);
    room.stage.go();
    assert_eq!(room.end_of(answer).0, State::Complete);
}

#[test]
fn a_cloud_engine_is_not_given_the_new_note() {
    let room = Room::new("remember-cloud");
    room.stage.runs_in_the_cloud();
    let chats = room.chats();
    let id = room.session();
    room.says(&chats, id, ASK);
    assert!(!room.kept_notes()[0].cloud);
    assert_eq!(room.says(&chats, id, "two"), (1, "two".to_string()));
    let other = room.session();
    assert_eq!(room.says(&chats, other, "one").1, "one");
}

#[test]
fn a_note_that_cant_be_saved_is_said_and_the_question_still_goes() {
    const NO_NOTE: &str =
        "CREATE TRIGGER no_note BEFORE INSERT ON notes BEGIN SELECT RAISE(ABORT, 'full'); END";
    const NO_MARK: &str = "CREATE TRIGGER no_mark BEFORE UPDATE OF memory_refused ON messages \
        BEGIN SELECT RAISE(ABORT, 'full'); END";
    for can_note_it in [true, false] {
        let room = Room::new("remember-full");
        let chats = room.chats();
        let id = room.session();
        room.says(&chats, id, "one");
        room.breaks(NO_NOTE);
        if !can_note_it {
            room.breaks(NO_MARK);
        }
        assert_eq!(room.says(&chats, id, ASK).1, ASK);
        let saved = room.under(id, 1);
        let Some(Remembered::Refused(why)) = room.heard(&chats) else {
            panic!("nothing says why");
        };
        assert!(why.starts_with("Rook could not save it: "), "{why}");
        assert_eq!(saved, can_note_it.then_some(Remembered::Refused(why)));
        assert_eq!(room.kept_notes(), []);
    }
}
