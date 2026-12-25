//! What a yes can be given to (#59), and when: each part asked of
//! `Chats::decide`, which the window's command calls.

use super::replace::fill;
use super::*;
use crate::change::SIZE_LIMIT;

/// What a case finds in the project before the engine asks.
enum Found {
    Nothing,
    File(&'static str),
    /// A file too large for a card to show.
    Huge,
    /// A file in a folder that nothing can be written in.
    Closed,
    /// A file, and no room left for its old version.
    Full,
}

/// A chat at the card for `does`, which asks to write `path`.
fn at_the_card(name: &str, found: Found, path: &'static str, does: Does) -> Asking {
    let room = Room::new(&format!("gate-{name}"));
    let file = room.scratch.project().join(path);
    let folder = file.parent().unwrap().to_path_buf();
    let closed = fs::Permissions::from_mode(0o500);
    match found {
        Found::Nothing => {}
        Found::File(text) => room.scratch.file(&file, text),
        Found::Huge => room.scratch.file(&file, &"x".repeat(SIZE_LIMIT + 1)),
        Found::Closed => {
            room.scratch.dir(&folder);
            fs::set_permissions(&folder, closed).unwrap();
        }
        Found::Full => {
            room.scratch.file(&file, "old\n");
            fill(&room, 0);
        }
    }
    let asking = Asking::with(room, path, does, []);
    // Open again, so that the folder can be removed.
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
    asking
}

/// The open card, as a view gives it.
fn open_card(asking: &Asking) -> Card {
    asking.chats.open(Some(asking.id)).unwrap().card.unwrap()
}

#[test]
fn a_write_takes_a_yes_if_its_lines_show_a_new_file_or_a_change() {
    let make = || Does::Make("note.txt");
    let cases = [
        ("new", Found::Nothing, make()),
        // No line is added, and yet the file would be there.
        ("new-empty", Found::Nothing, Does::Write(0)),
        ("added", Found::File("one\n"), make()),
        ("removed", Found::File("one\ntwo\nthree\n"), make()),
    ];
    for (name, found, does) in cases {
        let asking = at_the_card(name, found, "note.txt", does);
        let card = open_card(&asking);
        assert!(card.can_allow, "{name}");
        assert!(asking.changes().is_empty(), "{name}");

        let (id, answer) = (asking.id, asking.answer);
        let yes = asking
            .chats
            .decide(id, answer, card.number, Decision::Approve);

        assert!(yes, "{name}");
        assert_eq!(asking.ends(), State::Complete, "{name}");
        assert_eq!(asking.changes(), ["written"], "{name}");
    }
}

#[test]
fn a_write_takes_no_yes_if_it_shows_no_lines_or_changes_nothing() {
    let make = || Does::Make("a/note.txt");
    let cases = [
        ("same", Found::File("one\ntwo\n"), make()),
        ("same-empty", Found::File(""), Does::Write(0)),
        ("huge", Found::Huge, make()),
        ("closed", Found::Closed, make()),
        ("full", Found::Full, make()),
    ];
    for (name, found, does) in cases {
        // `Does::Write` writes the project's `note.txt`, the others below it.
        let path = match does {
            Does::Write(_) => "note.txt",
            _ => "a/note.txt",
        };
        let asking = at_the_card(name, found, path, does);
        let card = open_card(&asking);
        assert!(!card.can_allow, "{name}");
        let before = fs::read(asking.file()).ok();
        let recorded = asking.changes();

        let (id, answer) = (asking.id, asking.answer);
        let yes = asking
            .chats
            .decide(id, answer, card.number, Decision::Approve);

        assert!(!yes, "{name}");
        assert_eq!(open_card(&asking).number, card.number, "{name}");
        assert!(asking.chats.decide(id, answer, card.number, Decision::Deny));
        assert_eq!(asking.ends(), State::Complete, "{name}");
        assert_eq!(fs::read(asking.file()).ok(), before, "{name}");
        assert_eq!(asking.changes(), recorded, "{name}");
        assert_eq!(asking.told(), (0, vec![false]), "{name}");
    }
}

#[test]
fn a_card_takes_one_yes() {
    let asking = Asking::for_file("gate-twice", "new.txt");
    let (id, answer) = (asking.id, asking.answer);
    let number = open_number(&asking.chats, id, answer);
    let yes = |asking: &Asking| asking.chats.decide(id, answer, number, Decision::Approve);

    // The writer waits, so that the second click comes while the yes is on its way.
    let (reached, waits) = mpsc::channel();
    let (goes, go) = mpsc::channel::<()>();
    writer::testing::at(&asking.project(), Point::Temporary, move || {
        reached.send(()).unwrap();
        let _ = go.recv_timeout(PATIENCE);
    });
    assert!(yes(&asking));
    assert!(!yes(&asking), "a second click");
    waits.recv_timeout(PATIENCE).unwrap();
    assert!(!yes(&asking), "while Rook writes");
    goes.send(()).unwrap();
    assert_eq!(asking.ends(), State::Complete);

    assert!(!yes(&asking), "after the answer ended");
    assert_eq!(asking.changes(), ["written"]);
    assert_eq!(asking.told(), (1, vec![]));
}

#[test]
fn a_yes_that_comes_after_its_card_is_gone_writes_nothing() {
    type Gone = fn(&Asking);
    let ways: [(&str, Gone); 4] = [
        ("stop", stop),
        ("close", |asking| asking.chats.close()),
        ("reload", |asking| asking.chats.page_lost()),
        ("refused", |asking| {
            let (id, answer) = (asking.id, asking.answer);
            let number = open_number(&asking.chats, id, answer);
            assert!(asking.chats.decide(id, answer, number, Decision::Deny));
            assert_eq!(asking.ends(), State::Complete);
        }),
    ];
    for (name, gone) in ways {
        let asking = Asking::for_file(&format!("gate-gone-{name}"), "new.txt");
        let (id, answer) = (asking.id, asking.answer);
        let number = open_number(&asking.chats, id, answer);
        gone(&asking);

        let yes = asking.chats.decide(id, answer, number, Decision::Approve);

        assert!(!yes, "{name}");
        asking.room.rests(&asking.chats, asking.id);
        assert!(!asking.file().exists(), "{name}");
        assert!(asking.changes().is_empty(), "{name}");
    }
}

#[test]
fn the_number_of_a_replaced_card_says_yes_to_nothing() {
    let room = Room::new("gate-replaced");
    let asking = Asking::in_room(room, "a.txt", [Does::Make("b.txt")]);
    asking.room.may_make("b.txt");
    let (id, answer) = (asking.id, asking.answer);
    let first = open_number(&asking.chats, id, answer);
    assert!(asking.chats.decide(id, answer, first, Decision::Deny));
    asking.room.events(|events| cards(events).len() == 2);

    assert!(!asking.chats.decide(id, answer, first, Decision::Approve));

    assert_ne!(open_number(&asking.chats, id, answer), first);
    assert!(asking.changes().is_empty());
    assert_eq!(asking.yes_to_the_end(), State::Complete);
    assert!(!asking.file().exists());
    assert!(asking.project().join("b.txt").exists());
}
