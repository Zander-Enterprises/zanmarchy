//! One chat's answer never ends another's: the engine has one server, so a chat
//! waits or is refused while another chat's answer is under way.

use super::cards::cards;
use super::*;

const PAUSE: Duration = Duration::from_millis(200);

fn read_note() -> Does {
    Does::Read("note.txt".into())
}

/// A room with `note.txt`, its chats, and two sessions in the project.
fn two(name: &str) -> (Chats, Room, i64, i64) {
    let room = Room::new(name);
    room.scratch
        .file(&room.scratch.project().join("note.txt"), "x");
    let chats = room.chats();
    let (first, second) = (room.session(), room.session());
    (chats, room, first, second)
}

/// Sends a message that plays `steps`, and returns once the engine is at the
/// first of them that waits for the test or for the owner.
fn under_way(chats: &Chats, room: &Room, id: i64, steps: impl IntoIterator<Item = Does>) -> i64 {
    let (cards_before, waits) = (cards(&room.events(|_| true)).len(), room.stage.log().waits);
    room.stage.plays(steps);
    let answer = chats.send(id, "go".into()).unwrap();
    let began = Instant::now();
    while room.stage.log().waits == waits && cards(&room.events(|_| true)).len() == cards_before {
        assert!(began.elapsed() < Duration::from_secs(10), "it never waited");
        thread::sleep(Duration::from_millis(10));
    }
    answer
}

fn yes(chats: &Chats, id: i64, answer: i64) {
    let number = chats.open(Some(id)).unwrap().card.unwrap().number;
    assert!(chats.decide(id, answer, number, Decision::Approve));
}

#[test]
fn a_card_refuses_a_message_and_a_retry_in_another_chat_and_saves_nothing() {
    let (chats, room, first, second) = two("other-card");
    // A question the second chat could ask again.
    room.stage.plays([Does::Crash]);
    let crashed = chats.send(second, "old".into()).unwrap();
    assert_eq!(room.end_of(crashed).0, State::Failed);
    let answer = under_way(&chats, &room, first, [read_note(), Does::Done(None)]);
    let (saved, prompts) = (room.saved(second), room.stage.log().prompts.len());

    for refused in [chats.send(second, "new".into()), chats.retry(second)] {
        let error = refused.unwrap_err();
        assert_eq!(
            (error.kind, error.chat),
            (ErrorKind::OtherChat, Some(first))
        );
        assert!(error.message.contains("waits for your answer"), "{error}");
    }
    assert_eq!(room.saved(second), saved);
    assert_eq!(room.stage.log().prompts.len(), prompts);

    yes(&chats, first, answer);
    assert_eq!(room.end_of(answer).0, State::Complete);
    room.stage.plays(complete("b"));
    let next = chats.send(second, "new".into()).unwrap();
    assert_eq!(room.end_of(next).0, State::Complete);
}

#[test]
fn a_message_waits_while_another_chat_writes_and_ends_if_that_one_asks() {
    let (chats, room, first, second) = two("other-asks");
    let steps = [Does::Wait, read_note(), Does::Done(None)];
    let answer = under_way(&chats, &room, first, steps);
    let waiting = chats.send(second, "later".into()).unwrap();
    thread::sleep(PAUSE);
    assert_eq!(room.stage.log().starts.len(), 1, "the engine heard of it");

    // The first chat asks only now, after the second was let in.
    room.stage.go();
    let (state, _, problem) = room.end_of(waiting);
    assert_eq!(state, State::Failed);
    assert!(problem.contains("did not reach the model"), "{problem}");
    assert_eq!(room.stage.log().starts.len(), 1);

    yes(&chats, first, answer);
    assert_eq!(room.end_of(answer).0, State::Complete);
    room.stage.plays(complete("b"));
    let again = chats.retry(second).unwrap();
    assert_eq!(room.end_of(again).0, State::Complete);
}

#[test]
fn a_waiting_message_goes_on_once_the_other_answer_ends_and_a_third_is_refused() {
    let (chats, room, first, second) = two("other-writes");
    let third = room.session();
    let answer = under_way(&chats, &room, first, [Does::Wait, Does::Done(None)]);
    room.stage.plays(complete("b"));
    let waiting = chats.send(second, "later".into()).unwrap();

    let error = chats.send(third, "too many".into()).unwrap_err();
    assert_eq!(
        (error.kind, error.chat),
        (ErrorKind::OtherChat, Some(first))
    );
    assert!(error.message.contains("still answering"), "{error}");
    assert!(room.saved(third).is_empty());
    thread::sleep(PAUSE);
    assert_eq!(room.stage.log().prompts.len(), 1);

    room.stage.go();
    assert_eq!(room.end_of(answer).0, State::Complete);
    assert_eq!(room.end_of(waiting).0, State::Complete);
    assert_eq!(room.stage.log().prompts[1], prompt(2, "later"));
}

#[test]
fn after_a_yes_the_other_chat_is_let_in_to_wait() {
    let (chats, room, first, second) = two("other-after-yes");
    let steps = [read_note(), Does::Wait, Does::Done(None)];
    let answer = under_way(&chats, &room, first, steps);
    let waits = room.stage.log().waits;
    yes(&chats, first, answer);
    room.engine_did(|log| log.waits > waits);
    room.stage.plays(complete("b"));
    let waiting = chats.send(second, "later".into()).unwrap();
    room.stage.go();
    assert_eq!(room.end_of(answer).0, State::Complete);
    assert_eq!(room.end_of(waiting).0, State::Complete);
}

#[test]
fn stop_and_delete_leave_nothing_in_the_way() {
    let (chats, room, first, second) = two("other-stopped");
    // At a card.
    let answer = under_way(&chats, &room, first, [read_note(), Does::Done(None)]);
    assert!(chats.stop(first, answer));
    room.stage.plays(complete("b"));
    let next = chats.send(second, "now".into()).unwrap();
    assert_eq!(room.end_of(next).0, State::Complete);
    let began = Instant::now();
    while chats.delete_seen(first).is_err() {
        assert!(began.elapsed() < Duration::from_secs(10), "it never ended");
        thread::sleep(Duration::from_millis(10));
    }

    // While it writes, with a message that waits for it.
    let third = room.session();
    let answer = under_way(&chats, &room, third, [Does::Wait, Does::Done(None)]);
    room.stage.plays(complete("c"));
    let waiting = chats.send(second, "later".into()).unwrap();
    assert!(chats.stop(third, answer));
    assert_eq!(room.end_of(waiting).0, State::Complete);
}

#[test]
fn a_waiting_message_can_be_stopped_and_closing_ends_it() {
    let (chats, room, first, second) = two("other-stop-waiting");
    let answer = under_way(&chats, &room, first, [Does::Wait, Does::Done(None)]);
    let waiting = chats.send(second, "later".into()).unwrap();
    assert!(chats.stop(second, waiting));
    assert_eq!(room.end_of(waiting).0, State::Stopped);
    // Its thread is over, so it waits for nothing any more.
    let began = Instant::now();
    while chats.inner.lock().at_rest(SessionId(second)).is_err() {
        assert!(began.elapsed() < Duration::from_secs(10), "it still waits");
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(room.stage.log().starts.len(), 1);
    room.stage.go();
    assert_eq!(room.end_of(answer).0, State::Complete);

    let answer = under_way(&chats, &room, first, [Does::Wait, Does::Done(None)]);
    let waiting = chats.send(second, "later".into()).unwrap();
    chats.close();
    let began = Instant::now();
    while chats.inner.lock().at_rest(SessionId(second)).is_err() {
        assert!(began.elapsed() < Duration::from_secs(10), "it still waits");
        thread::sleep(Duration::from_millis(10));
    }
    for (id, answer) in [(first, answer), (second, waiting)] {
        let last = room.saved(id).pop().unwrap();
        assert_eq!((last.id.0, last.state), (answer, Progress::Stopped));
    }
}

// The first chat's thread may get to its retry only after another chat was let
// in. Waiting for that newer answer, which waits for this one, would hang both.
#[test]
fn an_older_answer_never_waits_for_a_newer_one() {
    let (chats, room, first, second) = two("other-order");
    let steps = [Does::WaitDeaf, Does::Done(None)];
    let stopped = under_way(&chats, &room, first, steps);
    assert!(chats.stop(first, stopped));
    room.stage.plays(complete("a"));
    let retried = chats.retry(first).unwrap();
    room.stage.plays(complete("b"));
    let waiting = chats.send(second, "later".into()).unwrap();
    room.stage.go();
    assert_eq!(room.end_of(retried).0, State::Complete);
    assert_eq!(room.end_of(waiting).0, State::Complete);
}
