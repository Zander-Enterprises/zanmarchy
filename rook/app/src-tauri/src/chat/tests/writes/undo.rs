//! Undoing a change (#59): each refusal, each crash point, and that what comes
//! back is byte for byte what was there.

use std::os::unix::fs::MetadataExt;
use std::panic::{AssertUnwindSafe, catch_unwind};

use serde_json::Value;

use super::recovery::{reopen, stuck};
use super::*;
use crate::git::changes::tests::Room as GitPage;
use crate::replacer::tests::{get, set};

const FILE: &str = "a/note.txt";
/// With a start mark and Windows line breaks, which Rook keeps in what it writes.
const OLD: &str = "\u{feff}one\r\ntree\r\n";
/// What the yes to `MADE` over `OLD` writes.
const NEW: &str = "\u{feff}one\r\ntwo\r\n";

/// What is told of a created file that Rook can't find after a crash.
const GONE: &str = "Rook put a copy of it in the Trash.";

fn chmod(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

/// A chat whose engine's replacing of `FILE` was allowed and is done.
fn replaced(name: &str) -> Asking {
    let room = Room::new(name);
    let file = room.scratch.project().join(FILE);
    room.scratch.file(&file, OLD);
    chmod(&file, 0o640);
    let asking = Asking::in_room(room, FILE, []);
    assert_eq!(asking.yes_to_the_end(), State::Complete);
    assert_eq!(fs::read_to_string(&file).unwrap(), NEW);
    asking
}

/// The same for a file that the yes created.
fn created(name: &str) -> Asking {
    let room = Room::new(name);
    room.scratch.dir(&room.scratch.project().join("a"));
    let asking = Asking::in_room(room, FILE, []);
    assert_eq!(asking.yes_to_the_end(), State::Complete);
    assert_eq!(fs::read_to_string(asking.file()).unwrap(), MADE);
    asking
}

/// Has the chat's engine write `text` to `FILE`, at another yes.
fn write_again(asking: &mut Asking, text: &'static str) {
    asking
        .room
        .stage
        .plays([Does::MakeWith(FILE, text), Does::Done(None)]);
    let seen = cards(&asking.room.events(|_| true)).len();
    asking.answer = asking.chats.send(asking.id, "again".into()).unwrap();
    asking.room.events(|events| cards(events).len() > seen);
    assert_eq!(asking.yes_to_the_end(), State::Complete);
}

/// The numbers of the recorded changes, the oldest first.
fn numbers(asking: &Asking) -> Vec<i64> {
    let db = Connection::open(asking.room.db()).unwrap();
    let mut rows = db.prepare("SELECT id FROM changes ORDER BY id").unwrap();
    let numbers = rows.query_map([], |row| row.get(0)).unwrap();
    numbers.map(Result::unwrap).collect()
}

fn newest(asking: &Asking) -> i64 {
    *numbers(asking).last().unwrap()
}

/// Asks to undo `change`, and says yes.
fn undo(asking: &Asking, change: i64) -> Result<(), String> {
    let question = asking.chats.undo_ask(asking.id, change);
    let question = question.map_err(|error| error.message)?;
    let done = asking.chats.undo(asking.id, change, &question.token);
    done.map_err(|error| error.message)
}

/// The text at the file's name, or None if nothing is there.
fn text(asking: &Asking) -> Option<String> {
    fs::read_to_string(asking.file()).ok()
}

/// How many of Rook's temporary files are beside the file.
fn left(asking: &Asking) -> usize {
    temps(&asking.project().join("a")).len()
}

/// What the Trash holds, by name.
fn trashed(asking: &Asking) -> Vec<String> {
    let files = asking.room.home().join(".local/share/Trash/files");
    let entries = fs::read_dir(files).into_iter().flatten();
    let read = |path: PathBuf| fs::read_to_string(path).unwrap();
    entries.map(|entry| read(entry.unwrap().path())).collect()
}

/// Has the next undo call `then` at `point`, while it is held there.
fn at(asking: &Asking, point: Point, then: impl FnOnce() + Send + 'static) {
    writer::testing::at(&asking.project(), point, then);
}

/// Undoes the newest change, and crashes at `point`.
fn crash_undo(asking: &Asking, point: Point) {
    at(asking, point, || panic!("the test crashes the undo"));
    let change = newest(asking);
    let crashed = catch_unwind(AssertUnwindSafe(|| undo(asking, change)));
    assert!(crashed.is_err(), "the undo never got to {point:?}");
}

/// How the files are: the text at the name, temporary files, and the record.
fn found(asking: &Asking) -> (Option<String>, usize, String) {
    let state = asking.changes().pop().unwrap();
    (text(asking), left(asking), state)
}

fn is(text: Option<&str>, temps: usize, state: &str) -> (Option<String>, usize, String) {
    (text.map(str::to_string), temps, state.to_string())
}

/// The state the window is told last of a change.
fn told_state(asking: &Asking) -> Option<&'static str> {
    asking.room.hears_all(&asking.chats, asking.id);
    let events = asking.room.events(|_| true);
    events.iter().rev().find_map(|event| match &event.what {
        What::Changed { file, .. } => Some(file.0.state),
        _ => None,
    })
}

#[test]
fn an_undo_puts_the_old_version_back_byte_for_byte_once() {
    let asking = replaced("undo");
    let file = asking.file();
    set(&file, "user.note", b"mine");
    // The permissions the file has now are the ones it keeps.
    chmod(&file, 0o600);
    let change = newest(&asking);
    let question = asking.chats.undo_ask(asking.id, change).unwrap();
    assert_eq!(question.file, file.display().to_string());
    assert!(!question.to_trash);
    assert_eq!(found(&asking), is(Some(NEW), 0, "written"), "asking did it");

    asking
        .chats
        .undo(asking.id, change, &question.token)
        .unwrap();

    assert_eq!(fs::read(&file).unwrap(), OLD.as_bytes());
    assert_eq!(fs::metadata(&file).unwrap().mode() & 0o7777, 0o600);
    assert_eq!(get(&file, "user.note"), Some(b"mine".to_vec()));
    assert_eq!(found(&asking), is(Some(OLD), 0, "undone"));
    assert_eq!(told_state(&asking), Some("undone"));
    let view = asking.chats.open(Some(asking.id)).unwrap();
    assert_eq!(view.changed.0.values().next().unwrap()[0].state, "undone");
    // The same yes again, and a new question.
    let again = asking.chats.undo(asking.id, change, &question.token);
    assert!(again.unwrap_err().message.contains("undone already"));
    assert!(
        undo(&asking, change)
            .unwrap_err()
            .contains("undone already")
    );
    assert_eq!(found(&asking), is(Some(OLD), 0, "undone"));
}

#[test]
fn an_undo_of_a_created_file_moves_it_to_the_trash() {
    let asking = created("undo-new");
    let change = newest(&asking);
    assert!(asking.chats.undo_ask(asking.id, change).unwrap().to_trash);

    undo(&asking, change).unwrap();

    assert_eq!(found(&asking), is(None, 0, "undone"));
    assert_eq!(trashed(&asking), [MADE]);
    let info = asking.room.home().join(".local/share/Trash/info");
    let info = fs::read_to_string(info.join("note.txt.trashinfo")).unwrap();
    assert!(info.contains("a/note.txt"), "{info}");
    assert!(
        undo(&asking, change)
            .unwrap_err()
            .contains("undone already")
    );
}

/// A card's yes and a chat's undo are no confirmation on the Git page, and a
/// Git confirmation is no yes in a chat (#116). The Git side is called as the
/// page calls it.
#[test]
fn a_yes_in_a_chat_and_a_git_confirmation_never_count_for_each_other() {
    let git = GitPage::new("chat-yes");
    git.r.write("f", "1\n");
    git.r.commit_all();
    git.r.write("f", "2\n");
    git.open();
    let edited = || fs::read_to_string(git.r.repo.join("f")).unwrap();
    // "66" is the file's name, `f`, as the page names it.
    let about = json!({ "target": { "shown": null, "file": "66", "area": "unstaged", "pick": { "kind": "file" } } });
    let ask = || git.call("git_changes_discard_ask", about.clone()).unwrap()["token"].clone();
    let discard = |token: Value| {
        let mut arguments = about.clone();
        arguments["token"] = token;
        git.call("git_changes_discard", arguments)
    };
    let refused = |token: Value| discard(token).unwrap_err()["message"].to_string();

    let room = Room::new("git-yes");
    room.scratch.dir(&room.scratch.project().join("a"));
    let asking = Asking::in_room(room, FILE, []);
    let git_token = ask();
    let open_card = || asking.chats.open(Some(asking.id)).unwrap().card;
    let number = open_card().unwrap().number;

    // The card is allowed. That answered no question on the Git page.
    assert_eq!(asking.yes_to_the_end(), State::Complete);
    assert!(refused(json!(number.to_string())).contains("already used"));
    assert_eq!(edited(), "2\n");

    // The chat's one token is for its undo, and Git doesn't know it.
    let change = newest(&asking);
    let question = asking.chats.undo_ask(asking.id, change).unwrap();
    assert!(refused(json!(question.token)).contains("already used"));
    assert_eq!(edited(), "2\n");

    // Nor does the chat know Git's.
    let token = git_token.as_str().unwrap();
    let why = asking.chats.undo(asking.id, change, token).unwrap_err();
    assert!(why.message.contains("already used"), "{}", why.message);
    assert_eq!(text(&asking).as_deref(), Some(MADE));

    // Each still counts where it was asked.
    discard(git_token).unwrap();
    assert_eq!(edited(), "1\n");
    let undone = asking.chats.undo(asking.id, change, &question.token);
    undone.unwrap();
    assert_eq!(text(&asking), None);
}

#[test]
fn only_a_yes_to_this_question_undoes() {
    let asking = replaced("undo-yes");
    let change = newest(&asking);
    let file = asking.file();
    let refused = |token: &str| {
        let why = asking.chats.undo(asking.id, change, token).unwrap_err();
        assert_eq!(why.kind, ErrorKind::Refused);
        assert_eq!(found(&asking), is(Some(NEW), 0, "written"));
        why.message
    };
    assert!(refused("guessed").contains("confirm again"));
    let question = asking.chats.undo_ask(asking.id, change).unwrap();
    // What the owner was asked about has other permissions by now.
    chmod(&file, 0o600);
    assert!(refused(&question.token).contains("changed after you were asked"));
    // And that yes is used up.
    chmod(&file, 0o640);
    assert!(refused(&question.token).contains("already used"));
}

#[test]
fn a_file_that_is_not_what_rook_wrote_is_left_alone() {
    type Disturb = fn(&Asking);
    let cases: [(&str, Disturb, &str); 9] = [
        (
            "changed",
            |a| fs::write(a.file(), "mine").unwrap(),
            "It was changed since Rook wrote it.",
        ),
        (
            "gone",
            |a| fs::remove_file(a.file()).unwrap(),
            "The file is gone.",
        ),
        (
            "nofolder",
            |a| {
                fs::remove_file(a.file()).unwrap();
                fs::remove_dir(a.project().join("a")).unwrap();
            },
            "The file is gone.",
        ),
        (
            "another",
            |a| {
                let other = a.project().join("a/other");
                a.room.scratch.file(&other, NEW);
                chmod(&other, 0o640);
                fs::rename(other, a.file()).unwrap();
            },
            "Another file is there now.",
        ),
        (
            "link",
            |a| {
                let real = a.project().join("a/real");
                fs::rename(a.file(), &real).unwrap();
                a.room.scratch.adopt(&real);
                symlink("real", a.file()).unwrap();
            },
            "link",
        ),
        (
            "folderthere",
            |a| {
                fs::remove_file(a.file()).unwrap();
                fs::create_dir(a.file()).unwrap();
            },
            "is a folder, not a file",
        ),
        (
            "twonames",
            |a| {
                let second = a.project().join("a/second");
                fs::hard_link(a.file(), &second).unwrap();
                a.room.scratch.adopt(&second);
            },
            "more than one name",
        ),
        (
            "otherfolder",
            |a| {
                let moved = a.project().join("b");
                fs::rename(a.project().join("a"), &moved).unwrap();
                a.room.scratch.adopt(&moved);
                a.room.scratch.adopt(&moved.join("note.txt"));
                a.room.scratch.file(&a.file(), NEW);
            },
            "Its folder was replaced",
        ),
        ("readonly", |a| chmod(&a.file(), 0o440), "read-only"),
    ];
    for (name, disturb, words) in cases {
        let asking = replaced(&format!("undo-{name}"));
        disturb(&asking);
        let before = fs::read(asking.file()).ok();

        let why = undo(&asking, newest(&asking)).unwrap_err();

        assert!(why.contains(words), "{name}: {why}");
        assert!(why.contains("Nothing was changed."), "{name}: {why}");
        assert_eq!(fs::read(asking.file()).ok(), before, "{name}");
        assert_eq!(asking.changes(), ["written"], "{name}");
        assert_eq!(left(&asking), 0, "{name}");
    }
}

#[test]
fn a_created_file_that_changed_is_not_taken_to_the_trash() {
    let asking = created("undo-new-changed");
    fs::write(asking.file(), "mine").unwrap();

    let why = undo(&asking, newest(&asking)).unwrap_err();

    assert!(why.contains("It was changed"), "{why}");
    assert_eq!(found(&asking), is(Some("mine"), 0, "written"));
    assert!(trashed(&asking).is_empty());
}

/// The record is tampered with, so that only the rules for a write stand between
/// an undo and each file. The file there is what the record says Rook wrote.
#[test]
fn an_undo_gets_every_check_a_write_gets() {
    let asking = replaced("undo-rules");
    let change = newest(&asking);
    let point_at = |below: &str| {
        let file = asking.project().join(below);
        asking.room.scratch.file(&file, NEW);
        let folder = fs::metadata(file.parent().unwrap()).unwrap().ino();
        let inode = fs::metadata(&file).unwrap().ino();
        let db = Connection::open(asking.room.db()).unwrap();
        db.execute(
            "UPDATE changes SET path = CAST(?1 AS BLOB), folder_inode = ?2, file_inode = ?3",
            rusqlite::params![below, folder.cast_signed(), inode.cast_signed()],
        )
        .unwrap();
        file
    };
    for below in [
        ".git/config",
        "AGENTS.md",
        ".env",
        ".rook-own",
        "../outside",
    ] {
        let file = point_at(below);
        let why = undo(&asking, change).unwrap_err();
        assert!(why.contains("did not undo"), "{below}: {why}");
        assert_eq!(fs::read_to_string(&file).unwrap(), NEW, "{below}");
        assert_eq!(asking.changes(), ["written"], "{below}");
    }
    // The same with a harmless name goes through, so the rules refused those.
    let file = point_at("a/plain.txt");
    undo(&asking, change).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), OLD);
}

#[test]
fn a_record_that_cant_be_undone_says_why() {
    let asking = replaced("undo-record");
    let change = newest(&asking);
    let other = asking.room.session();
    let why = asking.chats.undo_ask(other, change).unwrap_err();
    assert!(why.message.contains("no such change"), "{}", why.message);
    let db = Connection::open(asking.room.db()).unwrap();
    let refused = |update: &str, words: &str| {
        db.execute_batch(&format!("SAVEPOINT s; {update}; RELEASE s"))
            .unwrap();
        let why = undo(&asking, change).unwrap_err();
        assert!(why.contains(words), "{update}: {why}");
        assert_eq!(text(&asking).as_deref(), Some(NEW), "{update}");
    };
    refused(
        "UPDATE changes SET state = 'not_written'",
        "was not written",
    );
    refused(
        "UPDATE changes SET state = 'unknown'",
        "whether it was written",
    );
    refused(
        "UPDATE changes SET state = 'undo_unknown'",
        "whether it was undone",
    );
    refused(
        "UPDATE changes SET state = 'written', old_bytes = x'00'",
        "isn't whole",
    );
    refused("UPDATE changes SET file_inode = NULL", "isn't whole");
    refused(
        "UPDATE changes SET old_bytes = CAST(char(65279) || 'one' || char(13, 10) || 'tree' \
         || char(13, 10) AS BLOB)",
        "didn't note which file",
    );
    let view = asking.chats.open(Some(asking.id)).unwrap();
    let listed = view.changed.0.values().next().unwrap()[0].clone();
    assert!(listed.no_undo.unwrap().contains("didn't note"));
    refused(
        "UPDATE changes SET folder = CAST('/elsewhere' AS BLOB)",
        "another folder now",
    );
}

#[test]
fn no_change_is_undone_while_the_engine_answers_in_its_chat() {
    let asking = replaced("undo-answering");
    let change = newest(&asking);
    let question = asking.chats.undo_ask(asking.id, change).unwrap();
    asking.room.stage.plays([Does::Say("still"), Does::Wait]);
    let answer = asking.chats.send(asking.id, "more".into()).unwrap();
    asking.room.hears(answer, "still");

    let asked = asking.chats.undo_ask(asking.id, change);
    assert_eq!(kind(asked), ErrorKind::Busy);
    let done = asking.chats.undo(asking.id, change, &question.token);
    assert_eq!(kind(done), ErrorKind::Busy);

    assert_eq!(found(&asking), is(Some(NEW), 0, "written"));
    asking.chats.stop(asking.id, answer);
}

#[test]
fn while_a_change_is_undone_no_answer_begins_and_the_chat_stays() {
    let asking = replaced("undo-busy");
    let change = newest(&asking);
    let question = asking.chats.undo_ask(asking.id, change).unwrap();
    let (reached, waits) = mpsc::channel();
    let (goes, go) = mpsc::channel::<()>();
    at(&asking, Point::Temporary, move || {
        reached.send(()).unwrap();
        let _ = go.recv_timeout(PATIENCE);
    });
    let (chats, id) = (&asking.chats, asking.id);
    std::thread::scope(|scope| {
        let undo = scope.spawn(|| chats.undo(id, change, &question.token));
        waits.recv_timeout(PATIENCE).unwrap();
        assert_eq!(kind(chats.send(id, "hi".into())), ErrorKind::Busy);
        assert_eq!(kind(chats.delete_seen(id)), ErrorKind::Busy);
        assert_eq!(kind(chats.undo(id, change, "x")), ErrorKind::Busy);
        // Its temporary file is one a delete would have to name.
        assert_eq!(chats.kept_files(id).unwrap().len(), 1);
        goes.send(()).unwrap();
        undo.join().unwrap().unwrap();
    });
    assert_eq!(found(&asking), is(Some(OLD), 0, "undone"));
    asking.room.stage.plays([Does::Done(None)]);
    asking.chats.send(asking.id, "hi".into()).unwrap();
}

#[test]
fn a_save_just_before_the_swap_stays_and_nothing_is_undone() {
    for (name, was_created) in [("undo-late", false), ("undo-new-late", true)] {
        let asking = match was_created {
            true => created(name),
            false => replaced(name),
        };
        let file = asking.file();
        at(&asking, Point::LastLook, move || {
            fs::write(file, "mine").unwrap()
        });

        let why = undo(&asking, newest(&asking)).unwrap_err();

        assert!(why.contains("Nothing was changed."), "{why}");
        assert_eq!(found(&asking), is(Some("mine"), 0, "written"), "{name}");
        assert!(trashed(&asking).is_empty(), "{name}");
    }
}

#[test]
fn closing_rook_before_the_swap_undoes_nothing() {
    for (name, was_created) in [("undo-close", false), ("undo-new-close", true)] {
        let asking = match was_created {
            true => created(name),
            false => replaced(name),
        };
        let written = text(&asking);
        let inner = Arc::clone(&asking.chats.inner);
        at(&asking, Point::Temporary, move || {
            inner.lock().closing = true
        });

        let why = undo(&asking, newest(&asking)).unwrap_err();

        assert!(why.contains("Rook is closing."), "{why}");
        let expected = is(written.as_deref(), 0, "written");
        assert_eq!(found(&asking), expected, "{name}");
        assert!(trashed(&asking).is_empty(), "{name}");
    }
}

#[test]
fn a_save_over_the_old_version_at_once_leaves_the_undo_unknown() {
    let asking = replaced("undo-saved-over");
    let file = asking.file();
    at(&asking, Point::Moved, move || {
        fs::write(file, "mine").unwrap()
    });

    let why = undo(&asking, newest(&asking)).unwrap_err();

    assert!(why.contains("can't tell whether it undid"), "{why}");
    let temp = temps(&asking.project().join("a")).remove(0);
    asking.room.scratch.adopt(&temp);
    assert_eq!(found(&asking), is(Some("mine"), 1, "undo_unknown"));
    assert_eq!(fs::read_to_string(&temp).unwrap(), NEW);
    assert_eq!(told_state(&asking), Some("undo_unknown"));
    assert!(asking.problem().contains("can't tell whether it undid"));
    assert_eq!(
        asking.chats.kept_files(asking.id).unwrap(),
        [temp.display().to_string()]
    );
}

#[test]
fn a_write_to_a_file_as_it_goes_to_the_trash_is_kept() {
    let asking = created("undo-new-open");
    let folder = asking.project().join("a");
    let beside = folder.clone();
    at(&asking, Point::Looked, move || {
        fs::write(temps(&beside).remove(0), "late words").unwrap()
    });

    let why = undo(&asking, newest(&asking)).unwrap_err();

    assert!(why.contains("the file was taken away"), "{why}");
    let temp = temps(&folder).remove(0);
    asking.room.scratch.adopt(&temp);
    assert_eq!(fs::read_to_string(&temp).unwrap(), "late words");
    assert_eq!(asking.changes(), ["undo_unknown"]);
    assert_eq!(trashed(&asking), [MADE]);
}

#[test]
fn what_cant_be_recorded_or_put_in_the_trash_is_not_undone() {
    let trigger = |on: &str| {
        format!(
            "CREATE TRIGGER no BEFORE UPDATE OF {on} ON changes WHEN new.{on} IS NOT NULL
             BEGIN SELECT RAISE(ABORT, 'no'); END"
        )
    };
    let cases = [
        ("undo-nobegin", false, "state", "couldn't record it first"),
        (
            "undo-nofile",
            false,
            "undo_inode",
            "couldn't record the change",
        ),
        (
            "undo-noname",
            true,
            "undo_temp",
            "couldn't record the change",
        ),
    ];
    for (name, was_created, column, words) in cases {
        let asking = match was_created {
            true => created(name),
            false => replaced(name),
        };
        let written = text(&asking);
        let db = Connection::open(asking.room.db()).unwrap();
        db.execute_batch(&trigger(column)).unwrap();

        let why = undo(&asking, newest(&asking)).unwrap_err();

        assert!(why.contains(words), "{name}: {why}");
        let expected = is(written.as_deref(), 0, "written");
        assert_eq!(found(&asking), expected, "{name}");
        assert!(trashed(&asking).is_empty(), "{name}");
    }

    let asking = created("undo-notrash");
    let trash = asking.room.home().join(".local/share/Trash");
    asking.room.scratch.file(&trash, "not a folder");
    let why = undo(&asking, newest(&asking)).unwrap_err();
    assert!(why.contains("couldn't put it in the Trash"), "{why}");
    assert_eq!(found(&asking), is(Some(MADE), 0, "written"));
}

#[test]
fn an_undo_whose_end_cant_be_saved_is_settled_at_the_next_start() {
    let mut asking = replaced("undo-unsaved");
    let db = asking.room.db();
    let (kept, keeps) = mpsc::channel();
    at(&asking, Point::Added, move || {
        kept.send(stuck(&db)).unwrap();
    });

    let why = undo(&asking, newest(&asking)).unwrap_err();

    assert!(why.contains("couldn't save how the undo"), "{why}");
    assert_eq!(found(&asking), is(Some(OLD), 0, "undoing"));
    assert_eq!(told_state(&asking), Some("undo_unknown"));
    let db = keeps.recv().unwrap();
    // A start that can't save either says so, and leaves it for the next one.
    reopen(&mut asking);
    assert_eq!(asking.changes(), ["undoing"]);
    assert!(
        asking
            .problem()
            .contains("couldn't finish checking its undo")
    );
    db.execute_batch("DROP TRIGGER stuck").unwrap();
    reopen(&mut asking);
    assert_eq!(asking.changes(), ["undone"]);
}

/// How the files are after a crash, and after Rook is opened again.
type Crash = (Point, (usize, bool), (bool, &'static str));

#[test]
fn a_crash_at_any_point_of_putting_back_is_settled_at_the_next_start() {
    // The point, the temporary files and whether the old version is in place
    // then, and at the next start whether it is and what is recorded.
    let cases: [Crash; 8] = [
        (Point::Recorded, (0, false), (false, "written")),
        (Point::Folders, (0, false), (false, "written")),
        (Point::Temporary, (1, false), (false, "written")),
        (Point::LastLook, (1, false), (false, "written")),
        (Point::Moved, (1, true), (true, "undone")),
        (Point::Looked, (1, true), (true, "undone")),
        (Point::Added, (0, true), (true, "undone")),
        (Point::Settled, (0, true), (true, "undone")),
    ];
    let version = |is_old: bool| if is_old { OLD } else { NEW };
    for (point, (temps, is_old), (stays_old, state)) in cases {
        let mut asking = replaced(&format!("undo-crash-{point:?}"));
        crash_undo(&asking, point);
        let recorded = match point {
            Point::Settled => "undone",
            _ => "undoing",
        };
        let then = is(Some(version(is_old)), temps, recorded);
        assert_eq!(found(&asking), then, "{point:?}");

        reopen(&mut asking);

        let now = is(Some(version(stays_old)), 0, state);
        assert_eq!(found(&asking), now, "{point:?}");
        assert!(!asking.problem().contains("can't tell"), "{point:?}");
        // What was not undone still can be.
        if state == "written" {
            undo(&asking, newest(&asking)).unwrap();
            assert_eq!(found(&asking), is(Some(OLD), 0, "undone"), "{point:?}");
        }
    }
}

#[test]
fn a_crash_at_any_point_of_moving_to_the_trash_is_settled_at_the_next_start() {
    // The point, the temporary files and whether the file is gone then, and
    // what is recorded at the next start.
    let cases: [(Point, usize, bool, &str); 8] = [
        (Point::Recorded, 0, false, "written"),
        (Point::Trashed, 0, false, "written"),
        (Point::Temporary, 0, false, "written"),
        (Point::LastLook, 0, false, "written"),
        (Point::Moved, 1, true, "undone"),
        (Point::Looked, 1, true, "undone"),
        // Nothing under either name: the owner may have moved the file since.
        (Point::Added, 0, true, "undo_unknown"),
        (Point::Settled, 0, true, "undone"),
    ];
    for (point, temps, is_gone, state) in cases {
        let mut asking = created(&format!("undo-new-crash-{point:?}"));
        crash_undo(&asking, point);
        let recorded = match point {
            Point::Settled => "undone",
            _ => "undoing",
        };
        let there = (!is_gone).then_some(MADE);
        assert_eq!(found(&asking), is(there, temps, recorded), "{point:?}");

        reopen(&mut asking);

        assert_eq!(found(&asking), is(there, 0, state), "{point:?}");
        // Gone only with a copy in the Trash.
        assert!(!is_gone || trashed(&asking) == [MADE], "{point:?}");
        if state == "undo_unknown" {
            let problem = asking.problem();
            assert!(problem.contains(GONE), "{problem}");
        }
    }
}

#[test]
fn what_cant_be_told_after_a_crash_is_said_and_kept() {
    // A save after the swap: the file holds neither version.
    let mut asking = replaced("undo-crash-saved");
    crash_undo(&asking, Point::Added);
    fs::write(asking.file(), "mine").unwrap();
    reopen(&mut asking);
    assert_eq!(found(&asking), is(Some("mine"), 0, "undo_unknown"));
    assert!(asking.problem().contains("whether it was undone"));

    // The folder is another one by now: nothing in it is touched.
    let mut asking = replaced("undo-crash-moved");
    crash_undo(&asking, Point::Temporary);
    let moved = asking.project().join("b");
    fs::rename(asking.project().join("a"), &moved).unwrap();
    asking.room.scratch.adopt(&moved);
    asking.room.scratch.adopt(&moved.join("note.txt"));
    asking.room.scratch.adopt(&temps(&moved)[0]);
    reopen(&mut asking);
    assert_eq!(asking.changes(), ["undo_unknown"]);
    assert_eq!(temps(&moved).len(), 1);
    assert!(asking.problem().contains("may be left"));
    assert_eq!(asking.chats.kept_files(asking.id).unwrap().len(), 1);

    // Another file at the name of one Rook was taking away.
    let mut asking = created("undo-new-crash-saved");
    crash_undo(&asking, Point::Moved);
    fs::write(asking.file(), "mine").unwrap();
    reopen(&mut asking);
    assert_eq!(found(&asking), is(Some("mine"), 1, "undo_unknown"));
    let temp = temps(&asking.project().join("a")).remove(0);
    asking.room.scratch.adopt(&temp);
    assert!(asking.problem().contains("Rook left these"));

    // Another program's file was moved aside, and the name is empty.
    let mut asking = created("undo-new-crash-other");
    crash_undo(&asking, Point::Moved);
    let temp = temps(&asking.project().join("a")).remove(0);
    asking.room.scratch.adopt(&temp);
    fs::write(&temp, "mine").unwrap();
    reopen(&mut asking);
    assert_eq!(found(&asking), is(None, 1, "undo_unknown"));
    let problem = asking.problem();
    assert!(problem.contains(GONE), "{problem}");
}

/// Has another file with what Rook wrote take the file's place.
fn replace_by_a_twin(asking: &Asking) {
    let other = asking.project().join("a/other");
    asking.room.scratch.file(&other, NEW);
    chmod(&other, 0o640);
    fs::rename(other, asking.file()).unwrap();
}

/// The older change wrote a file that is gone: the newer one replaced another
/// with the same text, and undoing it puts no file of the older one's back.
#[test]
fn an_older_change_does_not_take_over_a_file_it_did_not_write() {
    let mut asking = replaced("undo-twin");
    replace_by_a_twin(&asking);
    write_again(&mut asking, "one\nthree\n");
    let [first, second] = numbers(&asking)[..] else {
        panic!("two changes");
    };
    undo(&asking, second).unwrap();

    let why = undo(&asking, first).unwrap_err();

    assert!(why.contains("Another file is there now."), "{why}");
    assert_eq!(text(&asking).as_deref(), Some(NEW));
}

#[test]
fn what_a_try_left_is_named_and_kept_listed_until_it_is_gone() {
    let asking = replaced("undo-left");
    let folder = asking.project().join("a");
    let beside = folder.clone();
    at(&asking, Point::Temporary, move || {
        fs::write(temps(&beside).remove(0), "theirs").unwrap()
    });
    let change = newest(&asking);

    let why = undo(&asking, change).unwrap_err();

    let temp = temps(&folder).remove(0);
    asking.room.scratch.adopt(&temp);
    assert!(why.contains(&format!("{temp:?}")), "{why}");
    assert!(!why.contains("Nothing was changed."), "{why}");
    let again = undo(&asking, change).unwrap_err();
    assert!(again.contains("An earlier try left"), "{again}");
    assert!(again.contains(&format!("{temp:?}")), "{again}");
    let listed = asking.chats.kept_files(asking.id).unwrap();
    assert_eq!(listed, [temp.display().to_string()]);

    fs::remove_file(&temp).unwrap();
    undo(&asking, change).unwrap();
    assert_eq!(found(&asking), is(Some(OLD), 0, "undone"));
}

#[test]
fn a_project_replaced_by_a_link_during_an_undo_is_left_alone() {
    for (name, was_created) in [("undo-swapped", false), ("undo-new-swapped", true)] {
        let asking = match was_created {
            true => created(name),
            false => replaced(name),
        };
        let written = text(&asking);
        let project = asking.project();
        let moved = project.with_file_name("moved");
        let (from, to) = (project.clone(), moved.clone());
        at(&asking, Point::LastLook, move || {
            fs::rename(&from, &to).unwrap();
            symlink(&to, &from).unwrap();
        });

        let done = undo(&asking, newest(&asking));
        // Put back first, so that the room can be removed.
        fs::remove_file(&project).unwrap();
        fs::rename(&moved, &project).unwrap();

        let why = done.unwrap_err();
        assert!(why.contains("did not undo"), "{name}: {why}");
        let expected = is(written.as_deref(), 0, "written");
        assert_eq!(found(&asking), expected, "{name}");
        assert!(trashed(&asking).is_empty(), "{name}");
    }
}

#[test]
fn a_folder_that_is_a_link_by_now_is_not_gone_into() {
    let asking = replaced("undo-linked-folder");
    let moved = asking.project().join("b");
    fs::rename(asking.project().join("a"), &moved).unwrap();
    asking.room.scratch.adopt(&moved);
    asking.room.scratch.adopt(&moved.join("note.txt"));
    symlink("b", asking.project().join("a")).unwrap();

    let why = undo(&asking, newest(&asking)).unwrap_err();

    assert!(why.contains("Nothing was changed."), "{why}");
    assert_eq!(fs::read_to_string(moved.join("note.txt")).unwrap(), NEW);
}

#[test]
fn a_created_file_rook_may_not_move_stays() {
    type Disturb = fn(&Asking);
    let cases: [(&str, Disturb, &str); 3] = [
        (
            "link",
            |a| {
                let real = a.project().join("a/real");
                fs::rename(a.file(), &real).unwrap();
                a.room.scratch.adopt(&real);
                symlink("real", a.file()).unwrap();
            },
            "link",
        ),
        (
            "twonames",
            |a| {
                let second = a.project().join("a/second");
                fs::hard_link(a.file(), &second).unwrap();
                a.room.scratch.adopt(&second);
            },
            "more than one name",
        ),
        ("readonly", |a| chmod(&a.file(), 0o440), "read-only"),
    ];
    for (name, disturb, words) in cases {
        let asking = created(&format!("undo-new-{name}"));
        disturb(&asking);

        let why = undo(&asking, newest(&asking)).unwrap_err();

        assert!(why.contains(words), "{name}: {why}");
        assert_eq!(found(&asking), is(Some(MADE), 0, "written"), "{name}");
        assert!(trashed(&asking).is_empty(), "{name}");
    }
}

#[test]
fn a_chat_with_an_undone_change_is_deleted_and_the_file_stays() {
    let asking = replaced("undo-delete");
    undo(&asking, newest(&asking)).unwrap();

    asking.chats.delete_seen(asking.id).unwrap();

    assert!(numbers(&asking).is_empty());
    assert_eq!(text(&asking).as_deref(), Some(OLD));
}

#[test]
fn two_changes_to_one_file_are_undone_newest_first() {
    let mut asking = replaced("undo-two");
    write_again(&mut asking, "one\nthree\n");
    let third = "\u{feff}one\r\nthree\r\n";
    assert_eq!(text(&asking).as_deref(), Some(third));
    let [first, second] = numbers(&asking)[..] else {
        panic!("two changes");
    };

    // The older one first: the file holds the newer change.
    let why = undo(&asking, first).unwrap_err();
    assert!(why.contains("It was changed since Rook wrote it."), "{why}");
    assert_eq!(text(&asking).as_deref(), Some(third));

    undo(&asking, second).unwrap();
    assert_eq!(text(&asking).as_deref(), Some(NEW));
    undo(&asking, first).unwrap();
    assert_eq!(text(&asking).as_deref(), Some(OLD));
    assert_eq!(asking.changes(), ["undone", "undone"]);
}

#[test]
fn an_undo_settled_after_a_crash_also_lets_the_older_change_be_undone() {
    let mut asking = created("undo-two-crash");
    write_again(&mut asking, "one\nthree\n");
    let [first, second] = numbers(&asking)[..] else {
        panic!("two changes");
    };
    crash_undo(&asking, Point::Added);
    reopen(&mut asking);
    assert_eq!(asking.changes(), ["written", "undone"], "{second}");

    undo(&asking, first).unwrap();

    assert_eq!(found(&asking), is(None, 0, "undone"));
    assert_eq!(trashed(&asking), [MADE]);
}
