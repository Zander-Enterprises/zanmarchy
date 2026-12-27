//! A yes to a file that is there (#59): the old version is kept, and the file
//! goes only while it is still what the card was made from.

use std::io::Write;
use std::os::unix::fs::MetadataExt;

use sha2::{Digest, Sha256};

use super::*;
use crate::change::SIZE_LIMIT;
use crate::git::patch::{Hunk, LineKind};
use crate::replacer::tests::{get, set};
use crate::store::changes::{COPIES_LIMIT, NO_ROOM};

/// The file's text before. The stand-in engine writes `MADE` over it.
const OLD: &str = "one\ntree\n";
const FILE: &str = "a/note.txt";

/// A room whose `a/note.txt` holds `text`.
fn room_with(name: &str, text: &str) -> Room {
    let room = Room::new(name);
    let file = room.scratch.project().join(FILE);
    room.scratch.file(&file, text);
    chmod(&file, 0o644);
    room
}

/// A chat at the card for replacing that file, which holds `OLD`.
fn replacing(name: &str) -> Asking {
    Asking::in_room(room_with(name, OLD), FILE, [])
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().mode() & 0o7777
}

fn chmod(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

/// One column of the newest change.
fn column(db: &Path, name: &str) -> Option<Vec<u8>> {
    let db = Connection::open(db).unwrap();
    let query = format!("SELECT {name} FROM changes ORDER BY id DESC LIMIT 1");
    db.query_row(&query, [], |row| row.get(0)).unwrap()
}

/// The old version the newest change keeps.
fn copy(asking: &Asking) -> Option<Vec<u8>> {
    column(&asking.room.db(), "old_bytes")
}

fn folder(asking: &Asking) -> PathBuf {
    asking.project().join("a")
}

/// Rook's one temporary file, to be removed with the room.
fn temp(asking: &Asking) -> PathBuf {
    let temp = temps(&folder(asking)).remove(0);
    asking.room.scratch.adopt(&temp);
    temp
}

/// What the owner and the model read when the file isn't written.
fn not_written(why: &str) -> String {
    format!("Rook did not write \"a/note.txt\": {why} The file was not changed.")
}

/// Fills the room for old versions with another chat's, so that `left` bytes
/// fit, and gives that chat.
pub(super) fn fill(room: &Room, left: u64) -> i64 {
    let other = room.session();
    let db = Connection::open(room.db()).unwrap();
    db.execute(
        "INSERT INTO changes (session_id, answer_id, folder, path, temp_name, new_hash, old_bytes,
             made_folders, lines_added, lines_removed, state, created_ms)
         VALUES (?1, 0, x'', x'', x'', x'', zeroblob(?2), x'', 0, 0, 'written', 0)",
        [other, (COPIES_LIMIT - left).cast_signed()],
    )
    .unwrap();
    other
}

/// What the first card shows of its change.
fn card(asking: &Asking) -> CardChange {
    let card = cards(&asking.room.events(|_| true)).remove(0);
    card.change.unwrap().0
}

#[test]
fn a_yes_replaces_the_file_and_keeps_the_old_version() {
    let room = room_with("replace", OLD);
    let file = room.scratch.project().join(FILE);
    chmod(&file, 0o640);
    set(&file, "user.note", b"mine");
    let asking = Asking::in_room(room, FILE, []);
    let before = fs::metadata(&file).unwrap().ino();
    // The old version is saved before anything on the disk changes.
    let (seen, saw) = mpsc::channel();
    let (db, looked_at) = (asking.room.db(), file.clone());
    writer::testing::at(&asking.project(), Point::Recorded, move || {
        let temps = temps(looked_at.parent().unwrap()).len();
        let old = column(&db, "old_bytes");
        seen.send((read(&looked_at), temps, old)).unwrap();
    });

    assert_eq!(asking.yes_to_the_end(), State::Complete);

    let old = Some(OLD.as_bytes().to_vec());
    assert_eq!(saw.try_recv().unwrap(), (OLD.to_string(), 0, old.clone()));
    assert_eq!(read(&file), MADE);
    assert_eq!(mode(&file), 0o640);
    assert_eq!(get(&file, "user.note"), Some(b"mine".to_vec()));
    assert_ne!(fs::metadata(&file).unwrap().ino(), before);
    assert!(temps(&folder(&asking)).is_empty());
    assert_eq!(asking.changes(), ["written"]);
    assert_eq!(copy(&asking), old);
    let hash = Sha256::digest(OLD).to_vec();
    assert_eq!(column(&asking.room.db(), "old_hash"), Some(hash));
    assert_eq!(asking.told(), (1, vec![]));
    assert!(asking.refused().is_empty());
    assert_eq!(asking.chats.kept_files(asking.id).unwrap(), [""; 0]);
}

/// `old` with the lines of a card applied.
fn applied(old: &[u8], hunks: &[Hunk]) -> Vec<u8> {
    let old: Vec<&[u8]> = old.split_inclusive(|&byte| byte == b'\n').collect();
    let (mut new, mut done) = (Vec::new(), 0);
    for hunk in hunks {
        let start = hunk.old_start as usize - usize::from(hunk.old_lines > 0);
        new.extend(old[done..start].concat());
        done = start + hunk.old_lines as usize;
        let lines = hunk.lines.iter();
        for line in lines.filter(|line| line.kind != LineKind::Removed) {
            new.extend(&line.bytes);
            new.extend((!line.no_newline).then_some(b'\n'));
        }
    }
    new.extend(old[done..].concat());
    new
}

#[test]
fn the_written_file_is_the_old_one_with_the_cards_lines_applied() {
    let cases = [
        ("unix", "one\ntree\n", "one\ntwo\n"),
        (
            "windows",
            "\u{feff}one\r\ntree\r\n",
            "\u{feff}one\r\ntwo\r\n",
        ),
        // The new text ends its last line, and so the file does.
        ("unended", "one\ntree", "one\ntwo\n"),
    ];
    for (name, old, new) in cases {
        let room = room_with(&format!("replace-lines-{name}"), old);
        let asking = Asking::in_room(room, FILE, []);
        let CardChange::Lines(lines) = card(&asking) else {
            panic!("{name}: the card shows no lines");
        };

        assert_eq!(asking.yes_to_the_end(), State::Complete);

        assert_eq!(read(&asking.file()), new, "{name}");
        let applied = applied(old.as_bytes(), &lines.hunks);
        assert_eq!(applied, new.as_bytes(), "{name}");
        assert_eq!(copy(&asking), Some(old.as_bytes().to_vec()), "{name}");
    }
}

#[test]
fn a_file_changed_between_the_card_and_the_yes_is_not_recorded_or_written() {
    let asking = replacing("replace-stale");
    fs::write(asking.file(), "theirs\n").unwrap();

    assert_eq!(asking.yes_to_the_end(), State::Complete);

    assert_eq!(read(&asking.file()), "theirs\n");
    assert!(asking.changes().is_empty());
    asking.refused_saying(&[&not_written("It was changed since you were asked.")]);
    assert_eq!(asking.told(), (0, vec![false]));
}

/// Read only as far as a card can show, the longer file would look unchanged.
#[test]
fn a_file_that_grew_past_what_a_card_shows_is_not_the_old_one() {
    let old = format!("{}\n", "x".repeat(SIZE_LIMIT - 1));
    let room = room_with("replace-grown", &old);
    let asking = Asking::in_room(room, FILE, []);
    let grown = format!("{old}theirs\n");
    fs::write(asking.file(), &grown).unwrap();

    assert_eq!(asking.yes_to_the_end(), State::Complete);

    assert_eq!(read(&asking.file()), grown);
    assert!(asking.changes().is_empty());
    asking.refused_saying(&[&not_written("It was changed since you were asked.")]);
}

/// The yes looks for the file the card named before the writer does.
#[test]
fn a_file_removed_while_the_card_is_open_is_not_recorded_or_written() {
    let asking = replacing("replace-gone");
    fs::remove_file(asking.file()).unwrap();

    assert_eq!(asking.yes_to_the_end(), State::Complete);

    assert!(!asking.file().exists());
    assert!(asking.changes().is_empty());
    asking.refused_saying(&[
        "a file changed place while the card was open, so it is not what you approved",
    ]);
    assert_eq!(asking.told(), (0, vec![false]));
}

/// What another program does to the file while Rook writes beside it, and why
/// the last look then says no.
#[test]
fn a_file_that_is_no_longer_the_one_asked_about_stays() {
    type Meddle = fn(&Asking);
    let text: Meddle = |asking| fs::write(asking.file(), "theirs\n").unwrap();
    let allowed: Meddle = |asking| chmod(&asking.file(), 0o664);
    let second: Meddle = |asking| {
        let other = folder(asking).join("other");
        asking.room.scratch.hard_link(&asking.file(), &other);
    };
    // The same text and permissions, and yet not the file that was read.
    let another: Meddle = |asking| {
        let copy = folder(asking).join("copy");
        asking.room.scratch.file(&copy, OLD);
        chmod(&copy, 0o644);
        fs::rename(copy, asking.file()).unwrap();
    };
    let removed: Meddle = |asking| fs::remove_file(asking.file()).unwrap();
    // Both are asked of the held file, and said before its permissions are.
    let sticky: Meddle = |asking| chmod(&asking.file(), 0o1644);
    let read_only: Meddle = |asking| chmod(&asking.file(), 0o444);
    let cases = [
        ("text", text, "It was changed since you were asked."),
        (
            "allowed",
            allowed,
            "Its permissions were changed since you were asked.",
        ),
        ("second", second, "It has a second name now."),
        ("another", another, "Another file is there now."),
        // The swap looks first, and finds nothing to look at.
        ("removed", removed, "Rook couldn't replace it."),
        (
            "sticky",
            sticky,
            "The file has a special permission that Rook can't keep safely.",
        ),
        ("read-only", read_only, "The file is read-only."),
    ];
    for (name, meddle, why) in cases {
        let asking = replacing(&format!("replace-go-{name}"));
        let file = asking.file();
        let left = |file: &Path| fs::read_to_string(file).ok();
        let mut theirs = None;

        asking.yes_and_at(Point::Temporary, |asking| {
            meddle(asking);
            theirs = left(&file);
        });

        assert_eq!(left(&file), theirs, "{name}");
        assert!(temps(&folder(&asking)).is_empty(), "{name}");
        assert_eq!(asking.changes(), ["not_written"], "{name}");
        assert_eq!(copy(&asking), None, "{name}");
        asking.refused_saying(&[&not_written(why)]);
        assert_eq!(asking.told(), (0, vec![false]), "{name}");
    }
}

/// The last look asks about the folder too, not the card alone.
#[test]
fn a_folder_that_turns_read_only_while_rook_writes_gets_nothing() {
    let asking = replacing("replace-go-folder");

    let in_use = |path: &Path| crate::replacer::is_in_use(path.file_name().unwrap());
    asking.yes_and_at(Point::Temporary, |asking| {
        // The write holds its name, so that it is not listed as left.
        assert!(in_use(&temps(&folder(asking))[0]));
        chmod(&folder(asking), 0o500);
    });
    chmod(&folder(&asking), 0o755);
    // The file is kept, and its name is free: now it can be listed.
    assert!(!in_use(&temps(&folder(&asking))[0]));

    assert_eq!(read(&asking.file()), OLD);
    assert_eq!(asking.changes(), ["not_written"]);
    let why = "The folder the file is in is read-only, and Rook would have to write in it to \
               change the file.";
    let temp = temp(&asking);
    let left = format!("Rook left these for you to look at: {temp:?}.");
    asking.refused_saying(&[&not_written(why), &left]);
    assert_eq!(asking.room.stage.log().refused, [not_written(why)]);
    let kept = asking.chats.kept_files(asking.id).unwrap();
    assert_eq!(kept, [temp.to_str().unwrap()]);
}

#[test]
fn a_stop_before_the_swap_leaves_the_file() {
    let asking = replacing("replace-stop");

    asking.yes_and_at(Point::Temporary, stop);

    assert_eq!(read(&asking.file()), OLD);
    assert!(temps(&folder(&asking)).is_empty());
    assert_eq!(asking.changes(), ["not_written"]);
    assert_eq!(copy(&asking), None);
}

/// "Still wanted?" is asked last, so a stop that comes while the last look asks
/// the rest still counts.
#[test]
fn a_stop_during_the_last_look_leaves_the_file() {
    let asking = replacing("replace-stop-last");

    asking.yes_and_at(Point::Checked, stop);

    assert_eq!(read(&asking.file()), OLD);
    assert!(temps(&folder(&asking)).is_empty());
    assert_eq!(asking.changes(), ["not_written"]);
}

/// Both cards show the same old text. The second yes is given between the last
/// look of the first write and its swap, so the first then finds the other's
/// file there and takes its own back.
#[test]
fn of_two_chats_that_replace_one_file_at_once_one_writes() {
    let first = replacing("replace-two");
    let other = first.room.session();
    let steps = [Does::Make(FILE), Does::Done(None)];
    first.room.stage.plays(steps);
    // One Rook lets only one chat wait at a card, so the other is a second one.
    let rival = first.room.chats();
    let second = rival.send(other, "go".into()).unwrap();
    first.room.events(|events| cards(events).len() == 2);

    first.yes_and_at(Point::LastLook, move |first| {
        say_yes(&rival, other, second);
        assert_eq!(first.room.end_of(second).0, State::Complete);
    });
    assert_eq!(first.room.end_of(first.answer).0, State::Complete);

    assert_eq!(read(&first.file()), MADE);
    assert_eq!(first.changes(), ["not_written", "written"]);
    assert!(temps(&folder(&first)).is_empty());
    assert_eq!(first.told(), (1, vec![false]));
    // Only the write that happened keeps an old version.
    let db = Connection::open(first.room.db()).unwrap();
    let kept = "SELECT count(*) FROM changes WHERE old_bytes IS NOT NULL";
    let kept: i64 = db.query_row(kept, [], |row| row.get(0)).unwrap();
    assert_eq!(kept, 1);
}

#[test]
fn a_file_with_something_a_new_one_cant_be_given_stays() {
    let asking = replacing("replace-lost");
    writer::testing::that_loses_something(&asking.project());

    assert_eq!(asking.yes_to_the_end(), State::Complete);

    assert_eq!(read(&asking.file()), OLD);
    assert!(temps(&folder(&asking)).is_empty());
    assert_eq!(asking.changes(), ["not_written"]);
    let why = not_written("Rook can't keep all that the file has besides its text.");
    asking.refused_saying(&[&why, "Rook can't keep its group."]);
    assert_eq!(asking.room.stage.log().refused, [why]);
}

#[test]
fn a_new_file_that_cant_be_given_the_old_ones_attributes_stops_the_swap() {
    let asking = replacing("replace-keep");

    // Something else takes the name of Rook's new file.
    let mut theirs = PathBuf::new();
    asking.yes_and_at(Point::Temporary, |asking| {
        theirs = temp(asking);
        fs::remove_file(&theirs).unwrap();
        fs::write(&theirs, "theirs").unwrap();
    });

    assert_eq!(read(&asking.file()), OLD);
    assert_eq!(read(&theirs), "theirs");
    assert_eq!(asking.changes(), ["not_written"]);
    // Said by the step that hands over the attributes: the swap's own look at
    // the new file would find it too, and word it otherwise.
    asking.refused_saying(&[
        &not_written("Rook couldn't replace it."),
        "The system said: something else took the place of Rook's new file",
    ]);
}

/// Saved between the last look and the swap: what came out isn't what was read,
/// so it goes back.
#[test]
fn what_is_saved_just_before_the_swap_is_put_back() {
    type Meddle = fn(&Path);
    let text: Meddle = |file| fs::write(file, "theirs\n").unwrap();
    let allowed: Meddle = |file| chmod(file, 0o600);
    for (name, meddle) in [("text", text), ("allowed", allowed)] {
        let asking = replacing(&format!("replace-between-{name}"));
        let file = asking.file();
        let mut theirs = (String::new(), 0);

        asking.yes_and_at(Point::LastLook, |_| {
            meddle(&file);
            theirs = (read(&file), mode(&file));
        });

        assert_eq!((read(&file), mode(&file)), theirs, "{name}");
        assert!(temps(&folder(&asking)).is_empty(), "{name}");
        assert_eq!(asking.changes(), ["not_written"], "{name}");
        asking.refused_saying(&[
            &not_written("Rook couldn't replace it."),
            "it changed in the last moment, so Rook took its change back",
        ]);
    }
}

/// Saved between the swap and the look at it: their save stays, and so does the
/// old file, which the owner is told of.
#[test]
fn what_is_saved_just_after_the_swap_stays_and_so_does_the_old_file() {
    type Meddle = fn(&Asking);
    let in_place: Meddle = |asking| fs::write(asking.file(), "theirs\n").unwrap();
    let over_it: Meddle = |asking| {
        let copy = folder(asking).join("copy");
        asking.room.scratch.file(&copy, "theirs\n");
        fs::rename(copy, asking.file()).unwrap();
    };
    for (name, meddle) in [("in-place", in_place), ("over", over_it)] {
        let asking = replacing(&format!("replace-after-{name}"));

        asking.yes_and_at(Point::Moved, meddle);

        let old = temp(&asking);
        assert_eq!(read(&asking.file()), "theirs\n", "{name}");
        assert_eq!(read(&old), OLD, "{name}");
        assert_eq!(asking.changes(), ["unknown"], "{name}");
        assert_eq!(copy(&asking), Some(OLD.as_bytes().to_vec()), "{name}");
        let cant_tell = "Rook can't tell whether \"a/note.txt\" was written.";
        let at = format!("the old version is now at {}", old.display());
        asking.refused_saying(&[cant_tell, &at]);
        assert_eq!(times(&asking, &at), 1, "{name}: {}", asking.problem());
        let kept = asking.chats.kept_files(asking.id).unwrap();
        assert_eq!(kept, [old.to_str().unwrap()], "{name}");
    }
}

#[test]
fn what_a_program_writes_late_to_the_old_file_it_holds_open_is_kept() {
    let asking = replacing("replace-held-open");
    let mut held = fs::OpenOptions::new()
        .append(true)
        .open(asking.file())
        .unwrap();

    asking.yes_and_at(Point::Looked, |_| held.write_all(b"theirs\n").unwrap());

    let old = temp(&asking);
    assert_eq!(read(&asking.file()), MADE);
    assert_eq!(read(&old), format!("{OLD}theirs\n"));
    assert_eq!(asking.changes(), ["unknown"]);
    assert_eq!(copy(&asking), Some(OLD.as_bytes().to_vec()));
    let at = format!(
        "the new file is in its place, but the old file changed at the same moment, so it was \
         kept at {}",
        old.display()
    );
    asking.refused_saying(&["Rook can't tell whether \"a/note.txt\" was written.", &at]);
    let kept = asking.chats.kept_files(asking.id).unwrap();
    assert_eq!(kept, [old.to_str().unwrap()]);
}

/// Only a card that would keep an old version asks the store how much fits, so a
/// store that can't say ends no other answer.
#[test]
fn only_a_card_that_replaces_a_file_asks_how_much_room_is_left() {
    let cases = [
        ("read", Does::Read(FILE.into()), false),
        ("new", Does::Make("new.txt"), false),
        ("replace", Does::Make(FILE), true),
    ];
    for (name, does, asks) in cases {
        let room = room_with(&format!("replace-room-{name}"), OLD);
        let chats = room.chats();
        let id = room.session();
        chats.open(Some(id)).unwrap();
        let db = Connection::open(room.db()).unwrap();
        db.execute_batch("ALTER TABLE changes RENAME TO elsewhere")
            .unwrap();
        room.stage.plays([does, Does::Done(None)]);

        let answer = chats.send(id, "go".into()).unwrap();

        if !asks {
            let card = cards(&room.events(|events| !cards(events).is_empty())).remove(0);
            assert!(chats.decide(id, answer, card.number, Decision::Deny));
        }
        let state = room.end_of(answer).0;
        assert_eq!(state == State::Failed, asks, "{name}");
    }
}

#[test]
fn an_old_version_that_just_fits_is_kept() {
    let room = room_with("replace-fits", OLD);
    fill(&room, OLD.len() as u64);
    let asking = Asking::in_room(room, FILE, []);
    assert!(matches!(card(&asking), CardChange::Lines(_)));

    assert_eq!(asking.yes_to_the_end(), State::Complete);

    assert_eq!(read(&asking.file()), MADE);
    assert_eq!(copy(&asking), Some(OLD.as_bytes().to_vec()));
}

#[test]
fn a_file_one_byte_too_large_for_the_room_has_a_card_that_says_so() {
    let room = room_with("replace-full", OLD);
    fill(&room, OLD.len() as u64 - 1);
    let asking = Asking::in_room(room, FILE, []);
    let CardChange::Unshown(unshown) = card(&asking) else {
        panic!("the card shows lines");
    };
    assert_eq!(
        (unshown.why_unshown.as_str(), unshown.is_impossible),
        (NO_ROOM, true)
    );

    // A yes that reaches the answer's thread all the same is a no there.
    force_yes(&asking.chats, asking.id, asking.answer);
    assert_eq!(asking.ends(), State::Complete);

    assert_eq!(read(&asking.file()), OLD);
    // Only the other chat's change is there.
    assert_eq!(asking.changes(), ["written"]);
    assert_eq!(asking.room.stage.log().refused, ["refused on the card"]);
    assert_eq!(asking.told(), (0, vec![false]));
}

#[test]
fn a_yes_on_a_card_that_would_change_nothing_writes_nothing() {
    // The engine asks to write what the file holds.
    let room = room_with("replace-same", MADE);
    let asking = Asking::in_room(room, FILE, []);
    let before = fs::metadata(asking.file()).unwrap().ino();
    let CardChange::Lines(lines) = card(&asking) else {
        panic!("the card shows no lines");
    };
    assert_eq!((lines.added, lines.removed), (0, 0));

    force_yes(&asking.chats, asking.id, asking.answer);
    assert_eq!(asking.ends(), State::Complete);

    assert_eq!(fs::metadata(asking.file()).unwrap().ino(), before);
    assert!(asking.changes().is_empty());
    assert_eq!(asking.room.stage.log().refused, ["refused on the card"]);
    assert_eq!(asking.told(), (0, vec![false]));
}

#[test]
fn room_that_is_taken_between_the_card_and_the_yes_stops_the_write() {
    let asking = replacing("replace-filled");
    assert!(matches!(card(&asking), CardChange::Lines(_)));
    fill(&asking.room, OLD.len() as u64 - 1);

    assert_eq!(asking.yes_to_the_end(), State::Complete);

    assert_eq!(read(&asking.file()), OLD);
    assert!(temps(&folder(&asking)).is_empty());
    // Only the other chat's change is there.
    assert_eq!(asking.changes(), ["written"]);
    asking.refused_saying(&[&not_written(NO_ROOM)]);
    assert_eq!(asking.room.stage.log().refused, [not_written(NO_ROOM)]);
}

#[test]
fn deleting_a_chat_makes_room() {
    let room = room_with("replace-freed", OLD);
    let other = fill(&room, 0);
    let asking = Asking::in_room(room, FILE, [Does::Make(FILE)]);
    assert!(matches!(card(&asking), CardChange::Unshown(_)));
    asking.chats.delete_seen(other).unwrap();

    // That card said there was no room, so it takes no yes. The next one does.
    let (id, answer) = (asking.id, asking.answer);
    let number = open_number(&asking.chats, id, answer);
    assert!(!asking.chats.decide(id, answer, number, Decision::Approve));
    assert!(asking.chats.decide(id, answer, number, Decision::Deny));
    let second = cards(&asking.room.events(|events| cards(events).len() == 2)).remove(1);
    assert!(matches!(second.change.unwrap().0, CardChange::Lines(_)));
    assert_eq!(asking.yes_to_the_end(), State::Complete);

    assert_eq!(read(&asking.file()), MADE);
    assert_eq!(asking.changes(), ["written"]);
}

#[test]
fn a_new_file_takes_no_room() {
    let room = Room::new("replace-new-full");
    fill(&room, 0);
    let asking = Asking::in_room(room, "new.txt", []);
    assert!(matches!(card(&asking), CardChange::Lines(_)));

    assert_eq!(asking.yes_to_the_end(), State::Complete);

    assert_eq!(read(&asking.file()), MADE);
}

/// Has the write crash at `point`.
fn crashed(name: &str, point: Point) -> Asking {
    let asking = replacing(name);
    writer::testing::at(&asking.project(), point, || {
        panic!("the test crashes the write")
    });
    assert_eq!(asking.yes_to_the_end(), State::Failed);
    asking
}

fn reopen(asking: &mut Asking) {
    asking.chats = asking.room.chats();
    asking.chats.open(Some(asking.id)).unwrap();
}

/// A crash before the swap (`Temporary`) or just after it (`Moved`), and what
/// then happens to the file and to the temporary one.
#[test]
fn a_crash_around_the_swap_is_settled_from_what_is_there() {
    type Meddle = fn(&Path, &Path);
    let nothing: Meddle = |_, _| {};
    let temp_theirs: Meddle = |_, temp| fs::write(temp, "theirs\n").unwrap();
    let temp_old: Meddle = |_, temp| fs::write(temp, OLD).unwrap();
    let temp_new: Meddle = |_, temp| fs::write(temp, MADE).unwrap();
    let file_theirs: Meddle = |file, _| fs::write(file, "theirs\n").unwrap();
    let file_gone: Meddle = |file, _| fs::remove_file(file).unwrap();
    let temp_gone: Meddle = |_, temp| fs::remove_file(temp).unwrap();
    let (before, after) = (Point::Temporary, Point::Moved);
    // How it is recorded then, and whether the temporary file stays.
    let cases = [
        ("before", before, nothing, "not_written", false),
        ("before-theirs", before, temp_theirs, "not_written", true),
        ("before-old", before, temp_old, "not_written", false),
        ("before-saved", before, file_theirs, "unknown", false),
        ("before-gone", before, file_gone, "unknown", false),
        ("before-temp-gone", before, temp_gone, "not_written", false),
        ("after", after, nothing, "written", false),
        ("after-temp-gone", after, temp_gone, "written", false),
        ("after-theirs", after, temp_theirs, "written", true),
        ("after-new", after, temp_new, "written", false),
        ("after-saved", after, file_theirs, "unknown", true),
        ("after-gone", after, file_gone, "unknown", true),
    ];
    for (name, point, meddle, state, stays) in cases {
        let mut asking = crashed(&format!("replace-crash-{name}"), point);
        let (file, temp) = (asking.file(), temp(&asking));
        meddle(&file, &temp);
        let found = (fs::read(&file).ok(), fs::read(&temp).ok());

        reopen(&mut asking);

        assert_eq!(asking.changes(), [state], "{name}");
        assert_eq!(fs::read(&file).ok(), found.0, "{name}");
        assert_eq!(temp.exists(), stays, "{name}");
        let stayed = found.1.filter(|_| stays);
        assert_eq!(fs::read(&temp).ok(), stayed, "{name}");
        let kept = (state != "not_written").then(|| OLD.as_bytes().to_vec());
        assert_eq!(copy(&asking), kept, "{name}");
        let problem = asking.problem();
        let left = format!("Rook left these for you to look at: {temp:?}.");
        assert_eq!(problem.contains(&left), stays, "{name}: {problem}");
        assert_eq!(problem.contains("can't tell"), state == "unknown", "{name}");
        let named = asking.chats.kept_files(asking.id).unwrap();
        assert_eq!(named.len(), usize::from(stays), "{name}: {named:?}");
    }
}

/// The folder is renamed, and a new one at its path holds a file of the same
/// name and bytes as Rook's temporary one: that one is not Rook's to remove.
#[test]
fn a_temporary_file_is_removed_only_from_the_folder_it_was_written_in() {
    let mut asking = crashed("replace-crash-folder", Point::Temporary);
    let (here, moved) = (folder(&asking), asking.project().join("moved"));
    let temp = temp(&asking);
    let name = temp.file_name().unwrap();
    for made in [moved.clone(), moved.join("note.txt"), moved.join(name)] {
        asking.room.scratch.adopt(&made);
    }
    fs::rename(&here, &moved).unwrap();
    asking.room.scratch.file(&asking.file(), OLD);
    asking.room.scratch.file(&temp, MADE);

    reopen(&mut asking);

    assert_eq!(read(&temp), MADE);
    assert_eq!(read(&moved.join(name)), MADE);
    assert_eq!(asking.changes(), ["unknown"]);
    let problem = asking.problem();
    let may = format!(
        "A file Rook was writing may be left: {temp:?}, or under that name wherever its folder \
         is now."
    );
    assert!(problem.contains(&may), "{problem}");
    let named = asking.chats.kept_files(asking.id).unwrap();
    assert_eq!(named, [temp.to_str().unwrap()]);
}
