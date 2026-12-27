//! What a question to the cloud takes along (#253): nothing said on this PC.
//! The engine is the stand-in; nothing in Rook can reach a cloud one yet.

use super::*;
use crate::chat::prompt::LEAST_HISTORY;
use crate::memory::NoteText;
use crate::store::{Answer, Progress};

/// In everything said or kept on this PC that no cloud prompt may hold.
const MARK: &str = "STAYS-HERE";
const EARLIER: &str = "This goes on an earlier conversation.";

/// Adds a question and its answer, as cloud ones or local ones.
fn said_before(room: &Room, id: i64, cloud: bool, question: &str, answer: &str, state: Progress) {
    let mut store = Store::open(&room.db()).unwrap();
    let id = SessionId(id);
    store.set_session_cloud(id, cloud).unwrap();
    let (_, begun) = store.begin_answer(id, Some(question)).unwrap();
    let ended = Answer {
        content: answer,
        state,
        engine: None,
        model: None,
        problem: Some(MARK),
    };
    assert!(store.save_answer(begun.id, &ended).unwrap());
}

/// From here on the chat and the stand-in engine are cloud ones.
pub(super) fn goes_to_the_cloud(room: &Room, id: i64) {
    let mut store = Store::open(&room.db()).unwrap();
    store.set_session_cloud(SessionId(id), true).unwrap();
    room.stage.runs_in_the_cloud();
}

/// Waits for `answer`, and returns the prompt it was asked with.
fn prompt_of(room: &Room, answer: i64) -> String {
    assert_eq!(room.end_of(answer).0, State::Complete);
    room.stage.log().prompts.pop().unwrap().2
}

#[test]
fn a_cloud_question_takes_nothing_said_on_this_pc() {
    let room = Room::new("cloud-mixed");
    let chats = room.chats();
    let id = room.session();
    let local = format!("{MARK} asked here");
    let here = format!("{MARK} answered here, with what a tool read in a file");
    said_before(&room, id, false, &local, &here, Progress::Complete);
    said_before(
        &room,
        id,
        true,
        "cloud one",
        "cloud answer one",
        Progress::Complete,
    );
    // A local answer between two cloud ones, and one that ended early.
    said_before(&room, id, false, &local, &here, Progress::Complete);
    said_before(&room, id, false, &local, &here, Progress::Failed);
    said_before(
        &room,
        id,
        true,
        "cloud two",
        "cloud answer two",
        Progress::Complete,
    );
    chats.rename(id, MARK).unwrap();
    let mut store = Store::open(&room.db()).unwrap();
    let note = |words: &str| NoteText::new(words).unwrap();
    store.add_note(&note(MARK), None, None).unwrap();
    let allowed = store.add_note(&note("Use tabs"), None, None).unwrap();
    assert!(store.set_note_cloud(allowed, true, "Use tabs").unwrap());
    goes_to_the_cloud(&room, id);

    room.stage.plays(complete("ok"));
    let prompt = prompt_of(&room, chats.send(id, "and now?".into()).unwrap());
    assert!(!prompt.contains(MARK), "{prompt}");
    for said in [
        "cloud one",
        "cloud answer one",
        "cloud two",
        "cloud answer two",
        "Use tabs",
    ] {
        assert!(prompt.contains(said), "{said}: {prompt}");
    }
    assert!(prompt.ends_with("\nand now?"), "{prompt}");
}

#[test]
fn a_cloud_question_with_nothing_said_in_the_cloud_goes_without_history() {
    let room = Room::new("cloud-none");
    let chats = room.chats();
    let id = room.session();
    said_before(&room, id, false, MARK, MARK, Progress::Complete);
    goes_to_the_cloud(&room, id);

    room.stage.plays(complete("ok"));
    let prompt = prompt_of(&room, chats.send(id, "why?".into()).unwrap());
    assert!(
        !prompt.contains(MARK) && !prompt.contains(EARLIER),
        "{prompt}"
    );
    assert!(prompt.ends_with("why?"), "{prompt}");
}

/// Filtered after clipping, the local answer would use up all the room.
#[test]
fn what_was_said_here_takes_no_room_in_a_cloud_prompt() {
    let room = Room::new("cloud-room");
    let chats = room.chats();
    let id = room.session();
    said_before(
        &room,
        id,
        true,
        "cloud-old",
        "old answer",
        Progress::Complete,
    );
    let long = MARK.repeat(2 * LEAST_HISTORY / MARK.len());
    said_before(&room, id, false, "here", &long, Progress::Complete);
    goes_to_the_cloud(&room, id);

    room.stage.plays(complete("ok"));
    let answer = chats.send(id, "why?".into()).unwrap();
    let prompt = prompt_of(&room, answer);
    assert!(prompt.contains("cloud-old"), "{prompt}");
    assert!(!prompt.contains(MARK), "{prompt}");
    // Nothing of what may go was cut, so nothing says so.
    assert_eq!(room.saved(id).last().unwrap().problem, None);
}

#[test]
fn a_local_question_still_takes_all_that_was_said() {
    let room = Room::new("cloud-back");
    let chats = room.chats();
    let id = room.session();
    said_before(
        &room,
        id,
        false,
        "asked here",
        "answered here",
        Progress::Complete,
    );
    said_before(
        &room,
        id,
        true,
        "asked there",
        "answered there",
        Progress::Complete,
    );

    room.stage.plays(complete("ok"));
    let prompt = prompt_of(&room, chats.send(id, "why?".into()).unwrap());
    for said in [
        "asked here",
        "answered here",
        "asked there",
        "answered there",
    ] {
        assert!(prompt.contains(said), "{said}: {prompt}");
    }
}

#[test]
fn a_question_asked_here_is_not_asked_again_in_the_cloud() {
    let room = Room::new("cloud-retry-local");
    let chats = room.chats();
    let id = room.session();
    said_before(&room, id, false, MARK, "half", Progress::Failed);
    goes_to_the_cloud(&room, id);
    let before = room.saved(id);

    let refused = chats.retry(id).unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Refused);
    assert!(refused.message.contains("send it again"), "{refused:?}");
    assert!(!refused.message.contains(MARK));
    assert_eq!(room.saved(id), before);
    assert!(room.stage.log().prompts.is_empty());
}

#[test]
fn a_question_asked_in_the_cloud_is_asked_again_there() {
    let room = Room::new("cloud-retry");
    let chats = room.chats();
    let id = room.session();
    said_before(&room, id, false, MARK, MARK, Progress::Complete);
    said_before(&room, id, true, "cloud question", "half", Progress::Failed);
    goes_to_the_cloud(&room, id);

    room.stage.plays(complete("ok"));
    let prompt = prompt_of(&room, chats.retry(id).unwrap());
    assert!(prompt.ends_with("cloud question"), "{prompt}");
    assert!(!prompt.contains(MARK), "{prompt}");
}

/// The engine that answered here has heard it all.
#[test]
fn a_conversation_from_this_pc_does_not_go_on_in_the_cloud() {
    let room = Room::new("cloud-kept");
    let chats = room.chats();
    let id = room.session();
    room.stage.plays(complete("ok"));
    room.end_of(chats.send(id, MARK.into()).unwrap());
    goes_to_the_cloud(&room, id);

    room.stage.plays(complete("ok"));
    let answer = chats.send(id, "why?".into()).unwrap();
    assert_eq!(room.end_of(answer).0, State::Complete);
    let (start, _, prompt) = room.stage.log().prompts.pop().unwrap();
    assert_eq!(start, 2, "it must be a conversation of its own");
    assert!(!prompt.contains(MARK), "{prompt}");
}
