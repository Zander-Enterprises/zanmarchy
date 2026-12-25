//! The list of the files each answer changed (#59), and the events that keep it
//! and the words under an ended answer up to date.

use super::recovery::{crashed, reopen, stuck};
use super::*;
use crate::chat::view::ChangedFile;

/// Path, lines added and removed, state and note.
type Line = (String, usize, usize, &'static str, Option<String>);

fn line(file: &ChangedFile) -> Line {
    let note = file.note.clone();
    (
        file.path.clone(),
        file.added,
        file.removed,
        file.state,
        note,
    )
}

/// What a view of the chat lists under the answer.
fn listed(asking: &Asking) -> Vec<Line> {
    let view = asking.chats.open(Some(asking.id)).unwrap();
    let files = view.changed.0.get(&asking.answer);
    files.into_iter().flatten().map(line).collect()
}

/// What the `changed` events about the answer said.
fn heard(asking: &Asking) -> Vec<Line> {
    let file = |event: &ChatEvent| match &event.what {
        What::Changed { answer, file } if *answer == asking.answer => Some(line(&file.0)),
        _ => None,
    };
    asking
        .room
        .events(|_| true)
        .iter()
        .filter_map(file)
        .collect()
}

/// What the `told` events said.
fn told_later(asking: &Asking) -> Vec<String> {
    let words = |event: &ChatEvent| match &event.what {
        What::Told { problem, .. } => Some(problem.0.clone()),
        _ => None,
    };
    asking
        .room
        .events(|_| true)
        .iter()
        .filter_map(words)
        .collect()
}

#[test]
fn a_written_file_is_listed_by_an_event_and_by_a_view_after_a_restart() {
    let mut asking = Asking::for_file("listed", "a/new.txt");
    assert!(listed(&asking).is_empty());

    assert_eq!(asking.yes_to_the_end(), State::Complete);

    let path = asking.file().display().to_string();
    let wanted = [(path, 2, 0, "written", None)];
    assert_eq!(heard(&asking), wanted);
    assert_eq!(listed(&asking), wanted);
    let other = asking.room.session();
    let view = asking.chats.open(Some(other)).unwrap();
    assert!(view.changed.0.is_empty(), "another chat lists none");
    // A Rook that starts later reads it from the store.
    asking.chats = asking.room.chats();
    assert_eq!(listed(&asking), wanted);
}

#[test]
fn a_file_that_wasnt_written_is_listed_with_why() {
    let asking = Asking::for_file("listed-not", "new.txt");

    asking.yes_and_at(Point::LastLook, |asking| {
        fs::write(asking.file(), "theirs").unwrap();
    });

    let why = "Rook did not write \"new.txt\": Another program made something there first. The \
               file was not changed. The system said: File exists (os error 17).";
    let path = asking.file().display().to_string();
    let wanted = [(path, 2, 0, "not_written", Some(why.to_string()))];
    assert_eq!(heard(&asking), wanted);
    assert_eq!(listed(&asking), wanted);
    // A running answer gets its words when it ends.
    assert!(told_later(&asking).is_empty());
}

/// The model may take long to say more, and the list mustn't wait for that.
#[test]
fn a_written_file_reaches_the_window_while_the_model_says_no_more() {
    let asking = Asking::in_room(Room::new("listed-silent"), "new.txt", [Does::Wait]);
    // Held until the window has the yes, so that nothing else is on its way
    // when the write ends.
    let (goes, go) = mpsc::channel::<()>();
    writer::testing::at(&asking.project(), Point::Temporary, move || {
        let _ = go.recv_timeout(PATIENCE);
    });
    asking.yes();
    let answered = |event: &ChatEvent| matches!(event.what, What::Answered { .. });
    asking.room.events(|events| events.iter().any(answered));
    goes.send(()).unwrap();

    let changed = |event: &ChatEvent| matches!(event.what, What::Changed { .. });
    let events = asking.room.events(|events| events.iter().any(changed));
    // It came by itself, not with the end of the answer.
    let ended = |event: &ChatEvent| matches!(event.what, What::Ended { .. });
    assert!(!events.iter().any(ended), "{events:?}");
    asking.room.stage.go();
    assert_eq!(asking.ends(), State::Complete);
}

/// The write ends after its answer was stopped, so only the events can show it
/// without a reload.
#[test]
fn what_comes_of_a_write_after_its_answer_ended_reaches_the_window() {
    let asking = Asking::for_file("listed-late", "a/new.txt");
    spoil_after_the_move(&asking);

    asking.yes_and_at(Point::LastLook, stop);

    let problem = asking.problem();
    assert!(problem.contains(CANT_TELL), "{problem}");
    assert_eq!(told_later(&asking), [problem]);
    let states: Vec<_> = heard(&asking).iter().map(|file| file.3).collect();
    assert_eq!(states, ["unknown"]);
}

/// Recovery knows that nothing was written, not why, so the row has no note and
/// the window says no more than that (`changed.test.ts`).
#[test]
fn a_write_a_crash_cut_short_is_listed_as_not_written_without_a_reason() {
    let mut asking = crashed("listed-crashed", Point::Recorded);

    reopen(&mut asking);

    let path = asking.file().display().to_string();
    assert_eq!(listed(&asking), [(path, 2, 0, "not_written", None)]);
}

#[test]
fn a_write_whose_end_cant_be_saved_is_listed_as_one_rook_cant_tell_of() {
    let asking = Asking::for_file("listed-unsaved", "a/new.txt");
    let _db = stuck(&asking.room.db());

    assert_eq!(asking.yes_to_the_end(), State::Complete);

    let path = asking.file().display().to_string();
    let wanted = [(path, 2, 0, "unknown", None)];
    assert_eq!(heard(&asking), wanted);
    assert_eq!(listed(&asking), wanted);
}
