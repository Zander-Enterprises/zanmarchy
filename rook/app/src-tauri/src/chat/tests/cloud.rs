//! Cloud chats (#253): which engine answers, and that nothing said on this PC
//! goes along. The engines are stand-ins.

use super::*;
use crate::chat::folders::project_of_chat;
use crate::chat::prompt::LEAST_HISTORY;
use crate::chat::view::LEFT_LOCAL;
use crate::memory::NoteText;
use crate::policy::Refusal;
use crate::store::cloud::identity;
use crate::store::{Answer, Progress};
use engine::CLOUD;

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

/// From here on the chat is a cloud one, and its project is allowed.
pub(super) fn goes_to_the_cloud(room: &Room, id: i64) {
    let mut store = Store::open(&room.db()).unwrap();
    store.set_session_cloud(SessionId(id), true).unwrap();
    let session = store.session(SessionId(id)).unwrap().unwrap();
    if let Some(project) = project_of_chat(&session.folder) {
        room.scratch.dir(&project);
        let seen = identity(&project).unwrap();
        store.allow_cloud(&project, seen).unwrap();
    }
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
    // Nothing of what may go was cut, so nothing says so. That the local turn
    // was left out is said.
    let problem = room.saved(id).pop().unwrap().problem;
    assert_eq!(problem.as_deref(), Some(LEFT_LOCAL));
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
    chats.pin_model(id, None).unwrap();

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
    // The same model on both sides, so that only the kind of engine differs.
    chats.pin_model(id, Some(CLOUD)).unwrap();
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

/// Sends `text`, which is answered with `answer`.
fn says(room: &Room, chats: &Chats, id: i64, text: &str, answer: &'static str) {
    room.stage.plays(complete(answer));
    let sent = chats.send(id, text.into()).unwrap();
    assert_eq!(room.end_of(sent).0, State::Complete);
}

fn session(room: &Room, id: i64) -> store::Session {
    let store = Store::open(&room.db()).unwrap();
    store.session(SessionId(id)).unwrap().unwrap()
}

#[test]
fn a_chat_is_answered_where_it_is_marked_and_nothing_local_ever_goes_to_the_cloud() {
    let room = Room::new("cloud-turns");
    let chats = room.chats();
    let id = room.session();
    let mut store = Store::open(&room.db()).unwrap();
    let note = |words: &str| NoteText::new(words).unwrap();
    store.add_note(&note(MARK), None, None).unwrap();

    says(&room, &chats, id, MARK, MARK);
    goes_to_the_cloud(&room, id);
    says(&room, &chats, id, "cloud one", "answer one");
    // The same cloud conversation goes on.
    says(&room, &chats, id, "cloud again", "answer again");
    chats.pin_model(id, Some("mine")).unwrap();
    assert!(!session(&room, id).cloud);
    says(&room, &chats, id, MARK, MARK);
    goes_to_the_cloud(&room, id);
    says(&room, &chats, id, "cloud two", "answer two");
    chats.pin_model(id, None).unwrap();
    assert!(!session(&room, id).cloud);
    says(&room, &chats, id, MARK, MARK);

    let log = room.stage.log();
    assert_eq!(log.clouds, [2, 4]);
    assert_eq!(log.starts.len(), 5);
    let in_cloud: Vec<_> = log
        .prompts
        .iter()
        .filter(|(start, ..)| log.clouds.contains(start))
        .collect();
    assert_eq!(in_cloud.len(), 3);
    for (_, model, prompt) in &in_cloud {
        assert_eq!(model, CLOUD);
        assert!(!prompt.contains(MARK), "{prompt}");
    }
    assert!(in_cloud[2].2.contains("cloud one"), "{:?}", in_cloud[2]);
    // The engine of this PC was asked for by the three local questions alone.
    let asked = log.asked_models;
    assert_eq!(asked, [None, Some("mine".to_string()), None]);
    let marks: Vec<_> = room.saved(id).iter().map(|m| m.cloud).collect();
    let turns = [false, true, true, false, true, false];
    let both: Vec<_> = turns.iter().flat_map(|&cloud| [cloud, cloud]).collect();
    assert_eq!(marks, both);
}

/// Refused with `words`, and nothing is saved or asked of any engine.
fn nothing_goes(room: &Room, chats: &Chats, id: i64, words: &str) {
    let before = room.saved(id);
    for refused in [chats.send(id, "go".into()), chats.retry(id)] {
        let error = refused.unwrap_err();
        if error.kind == ErrorKind::NothingToRetry {
            continue;
        }
        assert_eq!(error.kind, ErrorKind::Refused, "{error:?}");
        assert!(error.message.contains(words), "{error:?}");
        let project = room.scratch.project().display().to_string();
        assert!(!error.message.contains(&project), "{error:?}");
    }
    assert_eq!(room.saved(id), before);
    let log = room.stage.log();
    assert!(log.starts.is_empty() && log.asked_models.is_empty());
}

#[test]
fn a_project_that_is_not_allowed_now_sends_nothing_and_no_engine_stands_in() {
    let room = Room::new("cloud-not-allowed");
    let chats = room.chats();
    let id = room.session();
    let project = room.scratch.project();
    room.scratch.dir(&project);
    let mut store = Store::open(&room.db()).unwrap();
    store.set_session_cloud(SessionId(id), true).unwrap();
    nothing_goes(&room, &chats, id, "isn't allowed");

    // A yes for the folder that was there before this one.
    let (inode, born) = identity(&project).unwrap();
    store.allow_cloud(&project, (inode + 1, born)).unwrap();
    nothing_goes(&room, &chats, id, "isn't allowed");

    let db = rusqlite::Connection::open(room.db()).unwrap();
    db.execute_batch("DROP TABLE cloud_allowed").unwrap();
    nothing_goes(&room, &chats, id, "couldn't check");
}

#[test]
fn a_failure_on_one_side_is_never_answered_by_the_other() {
    let room = Room::new("cloud-no-fallback");
    let chats = room.chats();
    let id = room.session();
    for is_cloud in [false, true] {
        if is_cloud {
            goes_to_the_cloud(&room, id);
        }
        let before = room.stage.log();
        room.stage.plays([Does::Say("part"), Does::Crash]);
        let answer = chats.send(id, "go".into()).unwrap();
        let (state, _, why) = room.end_of(answer);
        assert_eq!(state, State::Failed);
        assert!(why.contains("crashed"), "{why}");
        assert_eq!(room.saved(id).pop().unwrap().content, "part");
        let log = room.stage.log();
        let cloud = usize::from(is_cloud);
        assert_eq!(log.clouds.len(), cloud);
        assert_eq!(
            log.asked_models.len(),
            before.asked_models.len() + 1 - cloud
        );
        // Once: nothing is tried again.
        assert_eq!(log.starts.len(), before.starts.len() + 1);
        assert_eq!(log.prompts.len(), before.prompts.len() + 1);
    }
}

/// Only an engine that failed has its reason put in place of the error.
#[test]
fn an_engine_that_knows_why_it_failed_says_it_in_rooks_words() {
    let room = Room::new("cloud-why");
    let chats = room.chats();
    let id = room.session();
    goes_to_the_cloud(&room, id);
    let refused = EngineError::Refused(Refusal::new("a rule of Rook's".into()));
    for (does, said) in [
        (Does::Crash, "the words Rook has for it"),
        (Does::Fail(refused), "a rule of Rook's"),
    ] {
        room.stage.knows_why("the words Rook has for it");
        room.stage.plays([does]);
        let answer = chats.send(id, "go".into()).unwrap();
        let (state, _, why) = room.end_of(answer);
        assert_eq!((state, why.as_str()), (State::Failed, said));
    }
}

#[test]
fn an_answer_that_lost_a_request_is_not_complete_whatever_the_engine_says() {
    const WHY: &str = "the answer was cut short";
    let room = Room::new("cloud-lost");
    let chats = room.chats();
    let id = room.session();
    goes_to_the_cloud(&room, id);
    let done = Does::Done(Some("m"));
    let say = Does::Say("part");
    let lose = Does::Lose(WHY);
    let before = vec![lose.clone(), say.clone(), done.clone()];
    let between = vec![say.clone(), lose.clone(), say.clone(), done.clone()];
    let after = vec![say.clone(), lose, done.clone()];
    for (plays, text) in [(before, "part"), (between, "partpart"), (after, "part")] {
        room.stage.plays(plays);
        let answer = chats.send(id, "go".into()).unwrap();
        let (state, _, why) = room.end_of(answer);
        assert_eq!((state, why.as_str()), (State::Failed, WHY));
        assert_eq!(room.saved(id).pop().unwrap().content, text);
    }
    // Nothing lost, and a failed answer's conversation was not kept.
    let starts = room.stage.log().starts.len();
    says(&room, &chats, id, "go", "whole");
    assert_eq!(room.stage.log().starts.len(), starts + 1);
}

#[test]
fn a_model_chosen_for_all_chats_leaves_a_cloud_chat_in_the_cloud() {
    let room = Room::new("cloud-all-chats");
    let chats = room.chats();
    let id = room.session();
    goes_to_the_cloud(&room, id);
    chats.choose_model(id, "mine").unwrap();
    assert!(session(&room, id).cloud);
    says(&room, &chats, id, "go", "ok");
    let log = room.stage.log();
    assert_eq!(log.prompts[0].1, CLOUD);
    assert!(log.asked_models.is_empty());
}

/// The line under the newest answer of chat `id`.
fn note_of(room: &Room, id: i64) -> Option<String> {
    room.saved(id).pop().unwrap().problem
}

#[test]
fn a_cloud_answer_says_when_what_was_said_here_was_left_out() {
    let room = Room::new("cloud-left-out");
    let chats = room.chats();
    let id = room.session();
    says(&room, &chats, id, "here", "answered here");
    assert_eq!(note_of(&room, id), None, "a local answer");
    goes_to_the_cloud(&room, id);
    says(&room, &chats, id, "one", "answer one");
    assert_eq!(note_of(&room, id).as_deref(), Some(LEFT_LOCAL));
    // The conversation that goes on was given nothing again.
    says(&room, &chats, id, "two", "answer two");
    assert_eq!(note_of(&room, id), None, "a follow-up");

    // Also under an answer that failed, after the reason.
    chats.pin_model(id, None).unwrap();
    says(&room, &chats, id, "here again", "answered");
    goes_to_the_cloud(&room, id);
    room.stage.plays([Does::Say("part"), Does::Crash]);
    let answer = chats.send(id, "four".into()).unwrap();
    let (state, _, why) = room.end_of(answer);
    assert_eq!(state, State::Failed);
    assert!(
        why.contains("crashed") && why.ends_with(LEFT_LOCAL),
        "{why}"
    );

    // The window hears which messages are cloud ones, and what the chat is.
    let view = chats.open(Some(id)).unwrap();
    assert!(view.cloud);
    let marks: Vec<_> = view.messages.iter().map(|m| m.cloud).collect();
    assert_eq!(marks[..4], [false, false, true, true]);
    chats.pin_model(id, None).unwrap();
    assert!(!chats.open(Some(id)).unwrap().cloud);
}

#[test]
fn a_chat_of_the_cloud_alone_says_nothing_was_left_out() {
    let room = Room::new("cloud-nothing-left");
    let chats = room.chats();
    let id = room.session();
    goes_to_the_cloud(&room, id);
    says(&room, &chats, id, "one", "answer one");
    assert_eq!(note_of(&room, id), None);
}

/// The engine is picked before the lock under which the message is saved.
#[test]
fn a_chat_switched_or_withdrawn_while_the_engine_is_picked_sends_nothing() {
    let room = Room::new("cloud-switched");
    let id = room.session();
    goes_to_the_cloud(&room, id);
    let store = |db: &Path| Store::open(db).unwrap();
    let (db, stage) = (room.db(), room.stage.clone());
    let to_local = Chats::new(Desk {
        cloud: Box::new(move |_| {
            store(&db).set_session_cloud(SessionId(id), false).unwrap();
            stage.cloud_chosen()
        }),
        ..room.desk()
    })
    .unwrap();
    let refused = to_local.send(id, "go".into()).unwrap_err();
    assert!(refused.message.contains("switched"), "{refused:?}");
    assert!(room.saved(id).is_empty() && room.stage.log().starts.is_empty());

    let (db, stage) = (room.db(), room.stage.clone());
    let to_cloud = Chats::new(Desk {
        engine: Box::new(move |pinned| {
            store(&db).set_session_cloud(SessionId(id), true).unwrap();
            Ok(stage.chosen(pinned))
        }),
        ..room.desk()
    })
    .unwrap();
    let refused = to_cloud.send(id, "go".into()).unwrap_err();
    assert!(refused.message.contains("switched"), "{refused:?}");
    assert!(room.saved(id).is_empty() && room.stage.log().starts.is_empty());

    goes_to_the_cloud(&room, id);
    let (db, stage, project) = (room.db(), room.stage.clone(), room.scratch.project());
    let withdrawn = Chats::new(Desk {
        cloud: Box::new(move |_| {
            store(&db).withdraw_cloud(&project).unwrap();
            stage.cloud_chosen()
        }),
        ..room.desk()
    })
    .unwrap();
    let refused = withdrawn.send(id, "go".into()).unwrap_err();
    assert!(refused.message.contains("isn't allowed"), "{refused:?}");
    assert!(room.saved(id).is_empty() && room.stage.log().starts.is_empty());
}

#[test]
fn switching_to_a_model_of_this_pc_stops_the_running_cloud_answer_first() {
    let room = Room::new("cloud-switch-stops");
    let chats = room.chats();
    let id = room.session();
    goes_to_the_cloud(&room, id);
    for (stops, pins) in [(1, true), (2, false)] {
        goes_to_the_cloud(&room, id);
        room.stage.plays([Does::Say("part"), Does::Wait]);
        let answer = chats.send(id, "go".into()).unwrap();
        room.hears(answer, "part");
        let may_send = room.may_send.lock().unwrap().clone().unwrap();
        assert!(may_send());
        match pins {
            true => chats.check_pin(id).unwrap(),
            false => chats.pin_model(id, Some("mine")).unwrap(),
        }
        assert_eq!(room.end_of(answer).0, State::Stopped);
        assert_eq!(room.stage.log().stops, stops);
        assert!(!may_send());
        // Asking first changes nothing; the pin does.
        assert_eq!(session(&room, id).cloud, pins);
    }

    // A local answer is not stopped, and the pin waits for it.
    room.stage
        .plays([Does::Say("part"), Does::Wait, Does::Done(None)]);
    let answer = chats.send(id, "go".into()).unwrap();
    room.hears(answer, "part");
    assert_eq!(kind(chats.check_pin(id)), ErrorKind::Busy);
    assert_eq!(kind(chats.pin_model(id, None)), ErrorKind::Busy);
    room.stage.go();
    assert_eq!(room.end_of(answer).0, State::Complete);
    assert_eq!(room.stage.log().stops, 2);
}
