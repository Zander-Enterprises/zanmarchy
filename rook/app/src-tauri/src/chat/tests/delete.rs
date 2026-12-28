//! Deleting a chat: what goes, what stays, and when it is refused. Nothing here
//! starts a process.

use std::sync::mpsc;

use rusqlite::Connection;

use super::*;
use crate::memory::NoteText;
use crate::store::Holds;

impl Chats {
    /// A yes to a question that counted the chat just now.
    pub(crate) fn delete_seen(&self, id: i64) -> Result<Option<String>, ChatError> {
        self.delete(id, self.holds(id)?.messages)
    }
}

impl Room {
    /// Waits until the session's thread is over. It may still be on its way out
    /// when the end of its answer is told.
    pub(super) fn rests(&self, chats: &Chats, id: i64) {
        for _ in 0..1000 {
            let now = chats.inner.lock();
            let live = now.live.get(&SessionId(id));
            if !live.is_some_and(|live| live.has_thread) {
                return;
            }
            drop(now);
            thread::sleep(Duration::from_millis(10));
        }
        panic!("the thread never ended");
    }

    /// One whole answer in the session, with its thread over.
    fn talks(&self, chats: &Chats, id: i64, text: &str) {
        self.stage.plays(complete("yes"));
        self.end_of(chats.send(id, text.into()).unwrap());
        self.rests(chats, id);
    }

    fn has_session(&self, id: i64) -> bool {
        let store = Store::open(&self.db()).unwrap();
        store.session(SessionId(id)).unwrap().is_some()
    }
}

fn refused_as_busy(chats: &Chats, id: i64, why: &str) {
    let error = chats.delete_seen(id).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Busy);
    assert_eq!(error.message, why);
}

const STOP_FIRST: &str = "stop the answer first";

#[test]
fn a_deleted_chat_is_gone_with_all_its_messages_and_no_other() {
    let room = Room::new("delete");
    let chats = room.chats();
    let (id, other) = (room.session(), room.session());
    room.talks(&chats, id, "one");
    room.talks(&chats, id, "two");
    room.talks(&chats, other, "kept");
    for chat in [id, other] {
        chats.set_mode(chat, Mode::ReadInFolder).unwrap();
    }
    let before = room.saved(other);

    chats.delete_seen(id).unwrap();

    assert!(!room.has_session(id));
    assert!(room.saved(id).is_empty());
    assert!(!chats.inner.lock().live.contains_key(&SessionId(id)));
    assert_eq!(kind(chats.open(Some(id))), ErrorKind::NoSession);
    assert_eq!(kind(chats.send(id, "go".into())), ErrorKind::NoSession);
    let listed = chats.sessions().unwrap().into_iter().map(|one| one.session);
    assert_eq!(listed.collect::<Vec<_>>(), [other]);
    assert_eq!(room.saved(other), before);
    assert_eq!(chats.open(Some(other)).unwrap().mode, Mode::ReadInFolder);
    // Deleted twice, and one that never was.
    for gone in [id, 999] {
        chats.delete_seen(gone).unwrap();
    }
    assert_eq!(room.saved(other), before);
}

#[test]
fn the_messages_and_the_notes_of_one_chat_are_counted() {
    let room = Room::new("deletecount");
    let chats = room.chats();
    let (id, other) = (room.session(), room.session());
    let holds = |chat| chats.holds(chat).unwrap();
    let nothing = Holds {
        messages: 0,
        notes: 0,
        old_versions: 0,
    };
    assert_eq!(holds(id), nothing);
    assert_eq!(holds(999), nothing);
    room.talks(&chats, id, "one");
    room.talks(&chats, id, "two");
    room.talks(&chats, other, "kept");
    let mut store = Store::open(&room.db()).unwrap();
    for (text, chat) in [
        ("from this one", Some(SessionId(id))),
        ("from the other", Some(SessionId(other))),
        ("typed", None),
    ] {
        store
            .add_note(&NoteText::new(text).unwrap(), None, chat)
            .unwrap();
    }

    assert_eq!(
        holds(id),
        Holds {
            messages: 4,
            notes: 1,
            old_versions: 0
        }
    );
    assert_eq!(
        holds(other),
        Holds {
            messages: 2,
            notes: 1,
            old_versions: 0
        }
    );
    // The notes of a deleted chat stay.
    chats.delete(id, 4).unwrap();
    assert_eq!(store.notes().unwrap().len(), 3);
}

#[test]
fn a_yes_for_another_number_of_messages_deletes_nothing() {
    let room = Room::new("deletestale");
    let chats = room.chats();
    let id = room.session();
    room.talks(&chats, id, "one");
    let seen = chats.holds(id).unwrap().messages;
    room.talks(&chats, id, "added after the question");
    chats.set_mode(id, Mode::ReadInFolder).unwrap();
    let before = room.saved(id);

    // Fewer than there are now, and more.
    for stale in [seen, 5] {
        let error = chats.delete(id, stale).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Changed);
        assert!(error.message.contains("Read the question again"), "{error}");
    }

    assert_eq!(room.saved(id), before);
    assert_eq!(chats.open(Some(id)).unwrap().mode, Mode::ReadInFolder);
    assert_eq!(room.stage.log().ended, 0);
    assert!(room.stage.log().discarded.is_empty());
    chats.delete(id, 4).unwrap();
    assert!(!room.has_session(id));
    // Gone already, whatever the question said.
    chats.delete(id, 4).unwrap();
}

#[test]
fn a_chat_that_cant_be_counted_is_not_deleted() {
    let room = Room::new("deleteuncounted");
    let chats = room.chats();
    let id = room.session();
    room.talks(&chats, id, "one");
    let other = Connection::open(room.db()).unwrap();
    other
        .execute_batch("ALTER TABLE notes RENAME TO away")
        .unwrap();

    assert_eq!(kind(chats.holds(id)), ErrorKind::Store);
    assert_eq!(kind(chats.delete(id, 2)), ErrorKind::Store);

    assert!(room.has_session(id));
    assert_eq!(room.saved(id).len(), 2);
    assert!(room.stage.log().discarded.is_empty());
}

#[test]
fn the_engines_conversation_of_a_deleted_chat_is_ended_and_no_other() {
    let room = Room::new("deletekept");
    let chats = room.chats();
    let (id, other) = (room.session(), room.session());
    room.talks(&chats, other, "first");

    // The conversation that is kept is the other chat's, and stays.
    assert_eq!(chats.delete_seen(id).unwrap(), None);
    assert_eq!(room.stage.log().ended, 0);
    assert!(room.stage.log().discarded.is_empty());
    room.talks(&chats, other, "again");
    assert_eq!(room.stage.log().starts.len(), 1);

    assert_eq!(chats.delete_seen(other).unwrap(), None);
    assert_eq!(room.stage.log().ended, 1);
    assert_eq!(room.stage.log().discarded, [1]);
    assert!(chats.inner.lock().kept.is_none());
    // A later chat has another number and starts with nothing said.
    let later = room.session();
    assert!(later > other);
    room.talks(&chats, later, "new");
    let log = room.stage.log();
    assert_eq!(log.starts.len(), 2);
    assert_eq!(log.prompts.last(), Some(&prompt(2, "new")));
}

#[test]
fn the_copy_of_the_newest_start_of_an_engine_is_the_one_removed() {
    let room = Room::new("deletenewest");
    let chats = room.chats();
    let id = room.session();
    room.stage.plays([Does::Say("half"), Does::Wait]);
    let answer = chats.send(id, "go".into()).unwrap();
    room.hears(answer, "half");
    assert!(chats.stop(id, answer));
    room.rests(&chats, id);
    // Nothing was kept of the stopped one, so this starts a second.
    room.talks(&chats, id, "again");
    assert_eq!(room.stage.log().starts.len(), 2);

    assert_eq!(chats.delete_seen(id).unwrap(), None);

    assert_eq!(room.stage.log().discarded, [2]);
}

#[test]
fn the_engines_copy_goes_also_when_its_first_message_did_not_arrive() {
    let room = Room::new("deletenosend");
    let chats = room.chats();
    let id = room.session();
    room.stage.fails_next_send();
    let answer = chats.send(id, "go".into()).unwrap();
    assert_eq!(room.end_of(answer).0, State::Failed);
    room.rests(&chats, id);

    assert_eq!(chats.delete_seen(id).unwrap(), None);

    assert_eq!(room.stage.log().discarded, [1]);
}

#[test]
fn the_engines_copy_goes_also_when_no_conversation_was_kept() {
    let room = Room::new("deletestopped");
    let chats = room.chats();
    let id = room.session();
    room.stage.plays([Does::Say("half"), Does::Wait]);
    let answer = chats.send(id, "go".into()).unwrap();
    room.hears(answer, "half");
    assert!(chats.stop(id, answer));
    room.rests(&chats, id);
    assert!(chats.inner.lock().kept.is_none());

    assert_eq!(chats.delete_seen(id).unwrap(), None);

    assert_eq!(room.stage.log().discarded, [1]);
}

#[test]
fn another_chats_running_answer_is_left_alone() {
    let room = Room::new("deletebeside");
    let chats = room.chats();
    let (id, other) = (room.session(), room.session());
    room.talks(&chats, id, "one");
    room.stage
        .plays([Does::Say("x"), Does::Wait, Does::Done(Some("m"))]);
    let answer = chats.send(other, "go".into()).unwrap();
    room.hears(answer, "x");

    assert_eq!(chats.delete_seen(id).unwrap(), None);

    // Only the deleted chat's engine was told to go.
    assert_eq!(room.stage.log().discarded, [1]);
    assert_eq!(room.stage.log().stops, 0);
    room.stage.go();
    assert_eq!(room.end_of(answer).0, State::Complete);
    room.rests(&chats, other);
    // Its conversation is still there.
    room.talks(&chats, other, "again");
    assert_eq!(room.stage.log().starts.len(), 2);
}

#[test]
fn another_chat_is_answered_while_a_deleted_ones_engine_still_ends() {
    let room = Room::new("deleteslow");
    let chats = room.chats();
    let (id, other) = (room.session(), room.session());
    room.talks(&chats, id, "one");
    room.stage.discards_slowly();
    thread::scope(|scope| {
        let delete = scope.spawn(|| chats.delete_seen(id));
        room.engine_did(|log| log.waits == 1);
        // Neither the lock nor the chat waits for the engine.
        assert!(!room.has_session(id));
        room.talks(&chats, other, "now");
        assert!(room.stage.log().discarded.is_empty());
        room.stage.go();
        assert_eq!(delete.join().unwrap().unwrap(), None);
    });
    assert_eq!(room.stage.log().discarded, [1]);
}

#[test]
fn an_engine_that_keeps_its_copy_is_reported_and_the_chat_is_gone() {
    let room = Room::new("deletestays");
    let chats = room.chats();
    let id = room.session();
    room.talks(&chats, id, "one");
    room.stage.keeps_its_copies("it won't end");

    let said = chats.delete_seen(id).unwrap().unwrap();

    assert!(said.starts_with("The chat is deleted, but"), "{said}");
    assert!(
        said.contains("may still be on this PC: it won't end"),
        "{said}"
    );
    assert!(!room.has_session(id));
    assert!(!chats.inner.lock().live.contains_key(&SessionId(id)));
}

#[test]
fn a_chat_that_answers_is_not_deleted() {
    let room = Room::new("deletebusy");
    room.stage.starts_slowly();
    let chats = room.chats();
    let id = room.session();
    room.stage
        .plays([Does::Say("x"), Does::Wait, Does::Done(None)]);
    let answer = chats.send(id, "go".into()).unwrap();
    // About to begin: the engine is still starting.
    room.engine_did(|log| log.waits == 1);
    refused_as_busy(&chats, id, STOP_FIRST);
    room.stage.go();
    // Being written.
    room.hears(answer, "x");
    refused_as_busy(&chats, id, STOP_FIRST);
    assert_eq!(room.saved(id).len(), 2);
    assert!(room.stage.log().discarded.is_empty());
    room.stage.go();
    assert_eq!(room.end_of(answer).0, State::Complete);
    room.rests(&chats, id);
    chats.delete_seen(id).unwrap();
    assert!(!room.has_session(id));
}

#[test]
fn a_chat_that_waits_for_a_permission_is_not_deleted_and_keeps_its_card() {
    let room = Room::new("deletecard");
    let chats = room.chats();
    let (id, other) = (room.session(), room.session());
    room.talks(&chats, other, "other");
    room.stage.plays([Does::Write(1), Does::Done(None)]);
    let answer = chats.send(id, "write".into()).unwrap();
    room.events(|events| events.iter().any(|e| matches!(e.what, What::Ask { .. })));

    refused_as_busy(&chats, id, STOP_FIRST);
    // Another chat goes while this one waits, which changes nothing here.
    chats.delete_seen(other).unwrap();
    let card = chats.open(Some(id)).unwrap().card.unwrap();
    assert!(chats.decide(id, answer, card.number, Decision::Deny));
    assert_eq!(room.end_of(answer).0, State::Complete);
    room.rests(&chats, id);
    chats.delete_seen(id).unwrap();
}

#[test]
fn a_chat_whose_stopped_answer_still_ends_is_not_deleted() {
    let room = Room::new("deleteending");
    let chats = room.chats();
    let id = room.session();
    room.stage
        .plays([Does::Say("x"), Does::WaitDeaf, Does::Say("late")]);
    let answer = chats.send(id, "go".into()).unwrap();
    room.hears(answer, "x");
    room.engine_did(|log| log.waits == 1);
    assert!(chats.stop(id, answer));
    refused_as_busy(
        &chats,
        id,
        "Rook is still ending the last answer here; try again in a moment",
    );
    assert!(room.has_session(id));
    room.stage.go();
    room.rests(&chats, id);
    chats.delete_seen(id).unwrap();
    assert!(!room.has_session(id));
}

#[test]
fn a_send_that_a_delete_overtakes_saves_and_asks_nothing() {
    let room = Room::new("deletesend");
    let id = room.session();
    let stage = room.stage.clone();
    let (reached, at_engine) = mpsc::channel();
    let (go, wait) = mpsc::channel();
    let wait = Mutex::new(wait);
    // The engine is picked between the two looks at whether an answer may begin.
    let chats = Chats::new(Desk {
        engine: Box::new(move |pinned| {
            reached.send(()).unwrap();
            wait.lock().unwrap().recv().unwrap();
            Ok(stage.chosen(pinned))
        }),
        ..room.desk()
    })
    .unwrap();
    thread::scope(|scope| {
        let send = scope.spawn(|| chats.send(id, "go".into()));
        at_engine.recv_timeout(Duration::from_secs(10)).unwrap();
        chats.delete_seen(id).unwrap();
        go.send(()).unwrap();
        assert_eq!(kind(send.join().unwrap()), ErrorKind::NoSession);
    });
    assert!(room.saved(id).is_empty());
    assert!(room.stage.log().starts.is_empty());
    assert!(!chats.inner.lock().live.contains_key(&SessionId(id)));
}

#[test]
fn a_store_that_fails_leaves_the_chat_whole() {
    let room = Room::new("deletefails");
    let chats = room.chats();
    let id = room.session();
    room.talks(&chats, id, "one");
    chats.set_mode(id, Mode::ReadInFolder).unwrap();
    let before = room.saved(id);
    // It fails at the second message, after the first one was taken.
    let other = Connection::open(room.db()).unwrap();
    other
        .execute_batch(
            "CREATE TRIGGER broken BEFORE DELETE ON messages WHEN old.role = 'assistant'
             BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;",
        )
        .unwrap();

    let error = chats.delete_seen(id).unwrap_err();

    assert_eq!(error.kind, ErrorKind::Store);
    assert!(error.message.contains("the disk is full"), "{error}");
    assert!(room.has_session(id));
    assert_eq!(room.saved(id), before);
    assert_eq!(chats.open(Some(id)).unwrap().mode, Mode::ReadInFolder);
    assert_eq!(room.stage.log().ended, 0);
    assert!(room.stage.log().discarded.is_empty());
    other.execute_batch("DROP TRIGGER broken").unwrap();
    // The engine still has its conversation.
    room.talks(&chats, id, "two");
    assert_eq!(room.stage.log().starts.len(), 1);
}

#[test]
fn what_the_window_has_not_had_yet_of_a_deleted_chat_is_never_told() {
    let room = Room::new("deleteevents");
    let chats = room.chats();
    let (id, other) = (room.session(), room.session());
    // The first event is on its way and stays there; the rest waits behind it.
    let stuck = room.ears.lock().unwrap();
    room.stage.plays(complete("secret"));
    let answer = chats.send(id, "go".into()).unwrap();
    room.engine_did(|log| log.prompts.len() == 1);
    room.rests(&chats, id);
    chats.delete_seen(id).unwrap();
    drop(stuck);

    room.stage.plays(complete("yes"));
    let next = chats.send(other, "go".into()).unwrap();
    room.end_of(next);
    let events = room.events(|_| true);
    assert_eq!(said(&events, answer), "");
    assert_eq!(said(&events, next), "yes");
}
