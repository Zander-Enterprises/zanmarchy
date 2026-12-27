//! Which notes a chat's engine gets, what becomes of a conversation when they
//! change, and what stands under each answer.

use super::super::folders::FolderPick;
use super::*;
use crate::memory::NoteText;
use crate::store::notes::NoteId;

/// What the prompt calls the notes.
const KEPT: &str = "The owner keeps these notes in Rook";

impl Room {
    fn keeps(&self) -> Store {
        Store::open(&self.db()).unwrap()
    }

    /// Saves a note for everywhere, or for the project folder `project`.
    fn note(&self, words: &str, project: Option<&Path>) -> NoteId {
        let words = NoteText::new(words).unwrap();
        self.keeps().add_note(&words, project, None).unwrap()
    }

    fn turns_memory(&self, on: bool) {
        self.memory_off.store(!on, Ordering::SeqCst);
    }

    /// Changes the database behind Rook's back.
    fn damages(&self, sql: &str) {
        let conn = rusqlite::Connection::open(self.db()).unwrap();
        conn.execute_batch(sql).unwrap();
    }

    /// Asks, waits for the complete answer and returns the last prompt, with the
    /// start it went to and what is saved of the answer's notes.
    fn asks(&self, chats: &Chats, id: i64, question: &str) -> (usize, String, NotesUsed) {
        self.stage.plays(complete("ok"));
        let answer = chats.send(id, question.into()).unwrap();
        assert_eq!(self.end_of(answer).0, State::Complete);
        let (start, _, prompt) = self.stage.log().prompts.pop().unwrap();
        let notes = self.saved(id).pop().unwrap().notes;
        (start, prompt, notes)
    }
}

fn used(numbers: &[NoteId], left_out: usize) -> NotesUsed {
    let used = numbers.iter().map(|id| id.0).collect();
    NotesUsed { used, left_out }
}

#[test]
fn a_chat_gets_the_notes_of_its_place_and_its_answer_says_which() {
    let room = Room::new("notes-place");
    let everywhere = room.note("Use tabs", None);
    let own = room.note("Port 8000", Some(&room.scratch.project()));
    room.note("Secret of another", Some(&room.home().join("other")));
    room.note("Secret of Home's folder", Some(&room.home()));
    let chats = room.chats();
    let id = room.session();
    let (_, prompt, notes) = room.asks(&chats, id, "why?");
    assert!(prompt.starts_with(KEPT), "{prompt}");
    assert!(prompt.contains("Use tabs") && prompt.contains("Port 8000"));
    assert!(!prompt.contains("Secret"), "{prompt}");
    assert!(prompt.ends_with("\n\nThe owner now says:\nwhy?"));
    let both = used(&[own, everywhere], 0);
    assert_eq!(notes, both);
    // The window hears it, and finds it again in a view. The question has none.
    let told =
        |event: &ChatEvent| matches!(&event.what, What::Notes { notes, .. } if *notes == both);
    room.events(|events| events.iter().any(told));
    let view = chats.open(Some(id)).unwrap();
    assert_eq!(view.messages[0].notes, NotesUsed::default());
    assert_eq!(view.messages[1].notes, both);

    // Home gets only what is for everywhere.
    let at_home = chats.create(&FolderPick::Home, &[]).unwrap();
    let (_, prompt, notes) = room.asks(&chats, at_home, "why?");
    assert!(prompt.contains("Use tabs"));
    assert!(!prompt.contains("Port 8000") && !prompt.contains("Secret"));
    assert_eq!(notes, used(&[everywhere], 0));
}

#[test]
fn a_change_of_the_notes_starts_a_new_conversation() {
    let room = Room::new("notes-change");
    let first = room.note("first note", None);
    let chats = room.chats();
    let id = room.session();
    let (start, ..) = room.asks(&chats, id, "one");
    assert_eq!(start, 1);
    // Unchanged, the engine's conversation goes on, and has them still.
    let (start, prompt, notes) = room.asks(&chats, id, "two");
    assert_eq!((start, prompt.as_str()), (1, "two"));
    assert_eq!(notes, used(&[first], 0));

    room.keeps().delete_note(first).unwrap();
    let (start, prompt, notes) = room.asks(&chats, id, "three");
    assert_eq!(start, 2);
    assert!(!prompt.contains("first note") && !prompt.contains(KEPT));
    // The earlier messages are repeated.
    assert!(prompt.contains("one") && prompt.ends_with("three"));
    assert_eq!(notes, NotesUsed::default());

    let second = room.note("second note", None);
    let (start, prompt, _) = room.asks(&chats, id, "four");
    assert_eq!(start, 3);
    assert!(prompt.contains("second note"));

    let words = NoteText::new("second, changed").unwrap();
    room.keeps().edit_note(second, &words).unwrap();
    let (start, prompt, _) = room.asks(&chats, id, "five");
    assert_eq!(start, 4);
    assert!(prompt.contains("second, changed") && !prompt.contains("second note"));

    room.turns_memory(false);
    let (start, prompt, notes) = room.asks(&chats, id, "six");
    assert_eq!(start, 5);
    assert!(!prompt.contains(KEPT) && !prompt.contains("second, changed"));
    assert_eq!(notes, NotesUsed::default());
    assert_eq!(room.asks(&chats, id, "seven").0, 5);

    room.turns_memory(true);
    let (start, prompt, notes) = room.asks(&chats, id, "eight");
    assert_eq!(start, 6);
    assert!(prompt.contains("second, changed"));
    assert_eq!(notes, used(&[second], 0));

    // Another note with the same words is another note.
    room.keeps().delete_note(second).unwrap();
    let again = room.note("second, changed", None);
    let (start, _, notes) = room.asks(&chats, id, "nine");
    assert_eq!(start, 7);
    assert_eq!(notes, used(&[again], 0));

    // Of no notes the window hears nothing.
    chats.close();
    let events = room.events(|_| true);
    let is_empty =
        |event: &ChatEvent| matches!(&event.what, What::Notes { notes, .. } if notes.is_empty());
    assert!(!events.iter().any(is_empty));
}

/// Starting can take long.
#[test]
fn a_note_deleted_while_the_engine_starts_is_not_sent() {
    let room = Room::new("notes-start");
    let note = room.note("taken back", None);
    let chats = room.chats();
    let id = room.session();
    room.stage.starts_slowly();
    room.stage.plays(complete("ok"));
    let answer = chats.send(id, "go".into()).unwrap();
    room.engine_did(|log| log.waits == 1);
    room.keeps().delete_note(note).unwrap();
    room.stage.go();
    assert_eq!(room.end_of(answer).0, State::Complete);
    assert_eq!(room.stage.log().prompts[0].2, "go");
}

#[test]
fn a_cloud_engine_gets_only_the_notes_the_owner_allowed() {
    let room = Room::new("notes-cloud");
    room.stage.runs_in_the_cloud();
    let allowed = room.note("may leave", None);
    room.note("stays here", None);
    room.note("stays here too", Some(&room.scratch.project()));
    room.keeps()
        .set_note_cloud(allowed, true, "may leave")
        .unwrap();
    let chats = room.chats();
    let id = room.session();
    let (_, prompt, notes) = room.asks(&chats, id, "one");
    assert!(prompt.contains("may leave"));
    assert_eq!(notes, used(&[allowed], 0));
    assert_eq!(room.asks(&chats, id, "two").0, 1);
    // A yes that is taken back ends the conversation that had the note.
    room.keeps()
        .set_note_cloud(allowed, false, "may leave")
        .unwrap();
    let (start, prompt, _) = room.asks(&chats, id, "three");
    assert_eq!(start, 2);
    assert!(!prompt.contains("may leave"));
    let sent = room.stage.log().prompts;
    assert!(
        sent.iter()
            .all(|(.., prompt)| !prompt.contains("stays here"))
    );
}

#[test]
fn a_note_that_doesnt_fit_is_counted_and_not_waited_for() {
    let room = Room::new("notes-long");
    let short = room.note("short", None);
    let long = room.note(&"long ".repeat(60), None);
    let chats = room.chats();
    let id = room.session();
    room.stage.sends_slowly(true);
    room.stage.plays(complete("ok"));
    let answer = chats.send(id, "go".into()).unwrap();
    room.engine_did(|log| log.waits == 1);
    // It isn't in the prompt, so deleting it holds nothing up.
    room.keeps().delete_note(long).unwrap();
    room.stage.go();
    assert_eq!(room.end_of(answer).0, State::Complete);
    assert!(!room.stage.log().prompts[0].2.contains("long long"));
    assert_eq!(room.saved(id)[1].notes, used(&[short], 1));

    // Also when none fits at all, it is said.
    room.stage.sends_slowly(false);
    room.keeps().delete_note(short).unwrap();
    room.note(&"long ".repeat(60), None);
    let (_, prompt, notes) = room.asks(&chats, id, "again");
    assert!(!prompt.contains(KEPT));
    assert_eq!(notes, used(&[], 1));
}

#[test]
fn a_note_taken_back_while_a_question_waits_is_not_sent() {
    for memory_goes_off in [false, true] {
        let room = Room::new("notes-wait");
        let note = room.note("taken back", None);
        let chats = room.chats();
        let id = room.session();
        room.stage.sends_slowly(true);
        let answer = chats.send(id, "go".into()).unwrap();
        room.engine_did(|log| log.waits == 1);
        match memory_goes_off {
            true => room.turns_memory(false),
            false => drop(room.keeps().delete_note(note).unwrap()),
        }
        room.stage.go();
        let (state, _, why) = room.end_of(answer);
        assert_eq!(state, State::Failed);
        assert!(why.contains("nothing was sent. Press Retry"), "{why}");
        assert!(room.stage.log().prompts.is_empty());
        assert_eq!(room.saved(id)[1].notes, NotesUsed::default());
    }
}

/// A new note takes nothing back.
#[test]
fn a_note_added_while_a_question_waits_holds_nothing_up() {
    let room = Room::new("notes-added");
    let note = room.note("there before", None);
    let chats = room.chats();
    let id = room.session();
    room.stage.sends_slowly(true);
    room.stage.plays(complete("ok"));
    let answer = chats.send(id, "go".into()).unwrap();
    room.engine_did(|log| log.waits == 1);
    room.note("added since", None);
    room.stage.go();
    assert_eq!(room.end_of(answer).0, State::Complete);
    assert_eq!(room.saved(id)[1].notes, used(&[note], 0));
}

/// The conversation the engine still knows has the note, so it gets no more.
#[test]
fn a_note_taken_back_while_a_follow_up_waits_ends_its_conversation() {
    for fails in [false, true] {
        let room = Room::new("notes-follow-up");
        let note = room.note("taken back", None);
        let chats = room.chats();
        let id = room.session();
        room.asks(&chats, id, "one");
        room.stage.sends_slowly(true);
        room.stage.plays(complete("ok"));
        let answer = chats.send(id, "two".into()).unwrap();
        room.engine_did(|log| log.waits == 1);
        room.keeps().delete_note(note).unwrap();
        room.stage.go();
        // The same question, to a new conversation.
        room.engine_did(|log| log.waits == 2);
        if fails {
            room.stage.fails_next_send();
        }
        room.stage.go();
        let (state, _, why) = room.end_of(answer);
        let log = room.stage.log();
        assert_eq!(log.starts.len(), 2);
        if fails {
            // It says why this one failed, not why the first was given up.
            assert!(why.contains("the prompt did not arrive"), "{why}");
            continue;
        }
        assert_eq!(state, State::Complete);
        let (start, _, prompt) = &log.prompts[1];
        assert_eq!(*start, 2);
        assert!(!prompt.contains("taken back"), "{prompt}");
        assert_eq!(room.saved(id)[3].notes, NotesUsed::default());
    }
}

#[test]
fn notes_that_cant_be_read_send_nothing_unless_memory_is_off() {
    let room = Room::new("notes-unreadable");
    let chats = room.chats();
    let id = room.session();
    room.asks(&chats, id, "one");
    room.damages("ALTER TABLE notes RENAME TO notes_gone");
    let answer = chats.send(id, "two".into()).unwrap();
    let (state, _, why) = room.end_of(answer);
    assert_eq!(state, State::Failed);
    assert!(
        why.starts_with("Rook could not read its notes, so nothing was sent"),
        "{why}"
    );
    assert_eq!(room.stage.log().prompts.len(), 1);
    // With memory off they aren't asked for.
    room.turns_memory(false);
    room.asks(&chats, id, "three");
}

#[test]
fn an_answer_whose_notes_cant_be_noted_ends_and_says_so() {
    let room = Room::new("notes-unsaved");
    room.note("a note", None);
    let chats = room.chats();
    let id = room.session();
    room.damages(
        "CREATE TRIGGER no_notes BEFORE UPDATE OF notes ON messages
         BEGIN SELECT RAISE(ABORT, 'on purpose'); END",
    );
    room.stage.plays(complete("ok"));
    let answer = chats.send(id, "go".into()).unwrap();
    let (state, _, why) = room.end_of(answer);
    assert_eq!(state, State::Failed);
    assert!(why.starts_with("Rook could not save which notes"), "{why}");
}
