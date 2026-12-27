//! A yes to a change (#59), here to a new file: through the chat, the real
//! decision path and the stand-in engine, as the window's command gives it.
//! Nothing here starts a process.

mod gate;
mod listed;
mod recovery;
mod replace;
mod undo;

use std::os::unix::fs::symlink;
use std::sync::mpsc;

use rusqlite::Connection;

use super::cards::{cards, refusals};
use super::engine::MADE;
use super::*;
use crate::replacer::PREFIX;
use crate::writer::{self, Point};

/// How long a test waits for the writer, or the writer for the test.
const PATIENCE: Duration = Duration::from_secs(10);

/// How the words for a file Rook can't tell about begin.
const CANT_TELL: &str = "Rook can't tell whether \"a/new.txt\" was written.";

/// Makes the store refuse to record a change as over while the owner hasn't
/// been told that Rook can't tell how it ended.
const TOLD_FIRST: &str = "CREATE TRIGGER told_first BEFORE UPDATE OF state ON changes
    WHEN NOT EXISTS (SELECT 1 FROM messages
                     WHERE id = old.answer_id AND instr(problem, 'tell whether') > 0)
    BEGIN SELECT RAISE(ABORT, 'not told'); END";

fn row(state: &str) -> Vec<String> {
    vec![state.to_string()]
}

/// The states of the recorded changes, the oldest first.
fn changes(db: &Path) -> Vec<String> {
    let db = Connection::open(db).unwrap();
    let mut rows = db.prepare("SELECT state FROM changes ORDER BY id").unwrap();
    let states = rows.query_map([], |row| row.get(0)).unwrap();
    states.map(Result::unwrap).collect()
}

/// Rook's temporary files in `folder`.
fn temps(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten();
    let paths = entries.map(|entry| entry.unwrap().path());
    let is_temp = |path: &PathBuf| {
        let name = path.file_name().unwrap_or_default();
        name.to_string_lossy().starts_with(PREFIX)
    };
    paths.filter(is_temp).collect()
}

/// The number of the open card.
fn open_number(chats: &Chats, id: i64, answer: i64) -> u64 {
    let mut now = chats.inner.lock();
    let writing = now.writing(SessionId(id), MessageId(answer)).unwrap();
    writing.card.as_ref().unwrap().number
}

/// The owner's yes to the open card, by the window's command.
fn say_yes(chats: &Chats, id: i64, answer: i64) {
    let number = open_number(chats, id, answer);
    assert!(chats.decide(id, answer, number, Decision::Approve));
}

/// A yes that got past the card, to see what the guards behind it do.
fn force_yes(chats: &Chats, id: i64, answer: i64) {
    let mut now = chats.inner.lock();
    let writing = now.writing(SessionId(id), MessageId(answer)).unwrap();
    writing.card = None;
    writing.decision = Some(Decision::Approve);
    drop(now);
    chats.inner.changed.notify_all();
}

/// A chat at the card for a file. `chats` comes first, so that it is closed
/// before the room is removed.
struct Asking {
    chats: Chats,
    room: Room,
    id: i64,
    answer: i64,
    path: &'static str,
}

impl Asking {
    fn for_file(name: &str, path: &'static str) -> Asking {
        Asking::in_room(Room::new(name), path, [])
    }

    /// The engine asks to make `path`, then does `more`.
    fn in_room(room: Room, path: &'static str, more: impl IntoIterator<Item = Does>) -> Asking {
        Asking::with(room, path, Does::Make(path), more)
    }

    /// The engine does `first`, which asks to write `path`, then `more`.
    fn with(
        room: Room,
        path: &'static str,
        first: Does,
        more: impl IntoIterator<Item = Does>,
    ) -> Asking {
        // What Rook may make is removed with the room, folders before files.
        let below = Path::new(path).ancestors();
        let below: Vec<_> = below.filter(|one| !one.as_os_str().is_empty()).collect();
        for one in below.into_iter().rev() {
            room.scratch.adopt(&room.scratch.project().join(one));
        }
        let chats = room.chats();
        let id = room.session();
        let steps = [first].into_iter().chain(more);
        room.stage.plays(steps.chain([Does::Done(None)]));
        let answer = chats.send(id, "go".into()).unwrap();
        room.events(|events| !cards(events).is_empty());
        Asking {
            chats,
            room,
            id,
            answer,
            path,
        }
    }

    fn project(&self) -> PathBuf {
        self.room.scratch.project()
    }

    fn file(&self) -> PathBuf {
        self.project().join(self.path)
    }

    fn yes(&self) {
        say_yes(&self.chats, self.id, self.answer);
    }

    /// How the answer ends, once its thread is over too.
    fn ends(&self) -> State {
        let state = self.room.end_of(self.answer).0;
        self.room.rests(&self.chats, self.id);
        state
    }

    fn yes_to_the_end(&self) -> State {
        self.yes();
        self.ends()
    }

    /// Says yes, and runs `meanwhile` while the write is held at `point`.
    fn yes_and_at(&self, point: Point, meanwhile: impl FnOnce(&Asking)) {
        let (reached, waits) = mpsc::channel();
        let (goes, go) = mpsc::channel::<()>();
        writer::testing::at(&self.project(), point, move || {
            reached.send(()).unwrap();
            let _ = go.recv_timeout(PATIENCE);
        });
        self.yes();
        waits.recv_timeout(PATIENCE).unwrap();
        meanwhile(self);
        goes.send(()).unwrap();
        self.room.rests(&self.chats, self.id);
        // What the write queued may still be on its way to the window.
        self.room.hears_all(&self.chats, self.id);
    }

    fn changes(&self) -> Vec<String> {
        changes(&self.room.db())
    }

    /// Why calls were refused, as the owner reads it.
    fn refused(&self) -> Vec<String> {
        refusals(&self.room.events(|_| true))
    }

    /// That the one call was refused, and each of `said` is in why.
    fn refused_saying(&self, said: &[&str]) {
        let why = self.refused();
        assert_eq!(why.len(), 1, "{why:?}");
        for words in said {
            assert!(why[0].contains(words), "{words:?} not in {why:?}");
        }
    }

    /// What the engine was told: how often of a write, and each yes or no.
    fn told(&self) -> (usize, Vec<bool>) {
        let log = self.room.stage.log();
        (log.writes, log.answers)
    }

    /// What stands under the answer.
    fn problem(&self) -> String {
        let answer = self.room.saved(self.id).pop().unwrap();
        answer.problem.unwrap_or_default()
    }
}

#[test]
fn a_yes_writes_the_new_file_and_records_it_before_anything_changes() {
    let asking = Asking::for_file("write", "a/b/new.txt");
    let (seen, saw) = mpsc::channel();
    let (db, folder) = (asking.room.db(), asking.project().join("a"));
    writer::testing::at(&asking.project(), Point::Recorded, move || {
        seen.send((folder.exists(), changes(&db))).unwrap();
    });
    // The engine hears of the write only once its end is saved.
    let (heard, hears) = mpsc::channel();
    let (db, stage) = (asking.room.db(), asking.room.stage.clone());
    writer::testing::at(&asking.project(), Point::Settled, move || {
        heard.send((stage.log().writes, changes(&db))).unwrap();
    });

    assert_eq!(asking.yes_to_the_end(), State::Complete);

    assert_eq!(saw.try_recv().unwrap(), (false, row("planned")));
    assert_eq!(hears.try_recv().unwrap(), (0, row("written")));
    assert_eq!(fs::read_to_string(asking.file()).unwrap(), MADE);
    assert!(temps(&asking.project().join("a/b")).is_empty());
    assert_eq!(asking.changes(), ["written"]);
    assert_eq!(asking.told(), (1, vec![]));
    assert!(asking.refused().is_empty());
    let db = Connection::open(asking.room.db()).unwrap();
    let row = "SELECT session_id, answer_id, path, lines_added, lines_removed, made_folders
               FROM changes";
    let row: (i64, i64, Vec<u8>, i64, i64, Vec<u8>) = db
        .query_row(row, [], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })
        .unwrap();
    let made = b"a\0a/b".to_vec();
    let path = b"a/b/new.txt".to_vec();
    assert_eq!(row, (asking.id, asking.answer, path, 2, 0, made));
}

/// The card said Rook can't make it, so a yes is a no, also once the reason is
/// gone. The window's yes doesn't get this far: see `gate`.
#[test]
fn a_yes_on_a_card_without_lines_writes_nothing() {
    let room = Room::new("write-unshown");
    let folder = room.scratch.project().join("a");
    room.scratch.dir(&folder);
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).unwrap();
    let asking = Asking::in_room(room, "a/new.txt", []);
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();

    force_yes(&asking.chats, asking.id, asking.answer);
    assert_eq!(asking.ends(), State::Complete);

    assert!(!asking.file().exists());
    assert!(asking.changes().is_empty());
    assert_eq!(asking.room.stage.log().refused, ["refused on the card"]);
    assert_eq!(asking.told(), (0, vec![false]));
}

#[test]
fn a_file_that_appeared_after_the_card_stays() {
    let asking = Asking::for_file("write-appeared", "new.txt");
    fs::write(asking.file(), "theirs").unwrap();

    assert_eq!(asking.yes_to_the_end(), State::Complete);

    assert_eq!(fs::read_to_string(asking.file()).unwrap(), "theirs");
    assert!(asking.changes().is_empty());
    asking.refused_saying(&["a file changed place"]);
    assert_eq!(asking.told(), (0, vec![false]));
}

#[test]
fn a_file_that_appears_while_rook_writes_stays() {
    let asking = Asking::for_file("write-appears", "a/new.txt");
    let theirs = asking.file();
    writer::testing::at(&asking.project(), Point::LastLook, move || {
        fs::write(theirs, "theirs").unwrap();
    });

    assert_eq!(asking.yes_to_the_end(), State::Complete);

    assert_eq!(fs::read_to_string(asking.file()).unwrap(), "theirs");
    assert!(temps(&asking.project().join("a")).is_empty());
    assert_eq!(asking.changes(), ["not_written"]);
    let why = "Rook did not write \"a/new.txt\": Another program made something there first. The \
               file was not changed.";
    asking.refused_saying(&[why]);
    // The folder Rook made holds their file now: it stays without a word.
    assert!(!asking.refused()[0].contains("Rook left"));
    assert_eq!(asking.room.stage.log().refused, [why]);
    assert_eq!(asking.told(), (0, vec![false]));
}

#[test]
fn a_temporary_file_rook_cant_remove_is_named_to_the_owner_alone() {
    let room = Room::new("write-stuck-temp");
    let folder = room.scratch.project().join("a");
    room.scratch.dir(&folder);
    let asking = Asking::in_room(room, "a/new.txt", []);
    let closed = folder.clone();
    writer::testing::at(&asking.project(), Point::LastLook, move || {
        fs::set_permissions(closed, fs::Permissions::from_mode(0o500)).unwrap();
    });

    let state = asking.yes_to_the_end();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();

    assert_eq!(state, State::Complete);
    let temp = temps(&folder).remove(0);
    asking.room.scratch.adopt(&temp);
    let why = "Rook did not write \"a/new.txt\": Rook couldn't put it in its place. The file was \
               not changed.";
    let left = format!("Rook left these for you to look at: {temp:?}.");
    asking.refused_saying(&[why, &left]);
    assert_eq!(asking.room.stage.log().refused, [why]);
    assert_eq!(asking.changes(), ["not_written"]);
}

#[test]
fn an_empty_folder_rook_cant_remove_is_named() {
    let asking = Asking::for_file("write-stuck-folder", "a/new.txt");
    let project = asking.project();

    asking.yes_and_at(Point::Temporary, |asking| {
        fs::set_permissions(asking.project(), fs::Permissions::from_mode(0o500)).unwrap();
        stop(asking);
    });
    fs::set_permissions(&project, fs::Permissions::from_mode(0o700)).unwrap();

    assert!(temps(&project.join("a")).is_empty());
    let problem = asking.problem();
    let left = format!(
        "Rook left these for you to look at: {:?}.",
        project.join("a")
    );
    assert!(problem.contains(&left), "{problem}");
}

#[test]
fn a_file_rook_cant_vouch_for_after_the_move_is_unknown_to_both() {
    let asking = Asking::for_file("write-unsure", "a/new.txt");
    let file = asking.file();
    writer::testing::at(&asking.project(), Point::Moved, move || {
        fs::write(file, "theirs").unwrap();
    });

    assert_eq!(asking.yes_to_the_end(), State::Complete);

    assert_eq!(fs::read_to_string(asking.file()).unwrap(), "theirs");
    assert_eq!(asking.changes(), ["unknown"]);
    let why = format!("{CANT_TELL} Read it before changing it again.");
    asking.refused_saying(&[&why, "the file was changed at the same moment"]);
    assert!(!asking.refused()[0].contains("Rook left"));
    // Under the answer too: the window shows a refused call only of the chat
    // on the screen.
    assert_eq!(times(&asking, CANT_TELL), 1, "{}", asking.problem());
    assert_eq!(asking.room.stage.log().refused, [why]);
    assert_eq!(asking.told(), (0, vec![false]));
}

#[test]
fn a_folder_that_moves_while_rook_writes_gets_nothing() {
    let room = Room::new("write-moved");
    let project = room.scratch.project();
    let (folder, moved) = (project.join("a"), project.join("moved"));
    room.scratch.dir(&folder);
    room.scratch.adopt(&moved);
    let asking = Asking::in_room(room, "a/new.txt", []);
    let to = moved.clone();
    writer::testing::at(&asking.project(), Point::LastLook, move || {
        fs::rename(folder, to).unwrap();
    });

    assert_eq!(asking.yes_to_the_end(), State::Complete);

    assert_eq!(fs::read_dir(&moved).unwrap().count(), 0);
    assert_eq!(asking.changes(), ["not_written"]);
    asking.refused_saying(&["Rook couldn't put it in its place."]);
}

#[test]
fn a_link_put_where_a_folder_was_to_be_made_is_not_followed() {
    let room = Room::new("write-link");
    let other = room.scratch.project().join("other");
    room.scratch.dir(&other);
    let asking = Asking::in_room(room, "a/new.txt", []);
    let link = asking.project().join("a");
    writer::testing::at(&asking.project(), Point::Recorded, move || {
        symlink("other", link).unwrap();
    });

    assert_eq!(asking.yes_to_the_end(), State::Complete);

    assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
    assert!(asking.project().join("a").is_symlink(), "their link stays");
    assert_eq!(asking.changes(), ["not_written"]);
    asking.refused_saying(&["Rook couldn't make its folder."]);
}

#[test]
fn a_link_put_in_the_way_after_the_card_stops_the_yes() {
    let room = Room::new("write-linked");
    let other = room.scratch.project().join("other");
    room.scratch.dir(&other);
    let asking = Asking::in_room(room, "a/new.txt", []);
    symlink("other", asking.project().join("a")).unwrap();

    assert_eq!(asking.yes_to_the_end(), State::Complete);

    assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
    assert!(asking.changes().is_empty());
    asking.refused_saying(&["is or goes through a link"]);
}

#[test]
fn a_folder_that_is_read_only_by_the_yes_gets_nothing() {
    let room = Room::new("write-readonly");
    let folder = room.scratch.project().join("a");
    room.scratch.dir(&folder);
    let asking = Asking::in_room(room, "a/new.txt", []);
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).unwrap();

    let state = asking.yes_to_the_end();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();

    assert_eq!(state, State::Complete);
    assert!(!asking.file().exists());
    assert!(asking.changes().is_empty());
    asking.refused_saying(&[
        "Rook did not write \"a/new.txt\": The folder it would go in is read-only. The file was \
         not changed.",
    ]);
}

#[test]
fn without_a_record_nothing_is_written() {
    let asking = Asking::for_file("write-unrecorded", "a/new.txt");
    let db = Connection::open(asking.room.db()).unwrap();
    db.execute_batch(
        "CREATE TRIGGER no_room BEFORE INSERT ON changes
         BEGIN SELECT RAISE(ABORT, 'no room'); END;",
    )
    .unwrap();

    assert_eq!(asking.yes_to_the_end(), State::Complete);

    assert!(!asking.project().join("a").exists());
    asking.refused_saying(&["Rook couldn't record the change first.", "no room"]);
    assert_eq!(asking.told(), (0, vec![false]));
}

#[test]
fn of_two_yeses_for_one_new_file_one_writes() {
    let first = Asking::for_file("write-twice", "new.txt");
    let other = first.room.session();
    first
        .room
        .stage
        .plays([Does::Make("new.txt"), Does::Done(None)]);
    // One Rook lets only one chat wait at a card, so the other is a second one.
    let rival = first.room.chats();
    let second = rival.send(other, "go".into()).unwrap();
    first.room.events(|events| cards(events).len() == 2);

    assert_eq!(first.yes_to_the_end(), State::Complete);
    say_yes(&rival, other, second);
    assert_eq!(first.room.end_of(second).0, State::Complete);

    assert_eq!(fs::read_to_string(first.file()).unwrap(), MADE);
    assert_eq!(first.changes(), ["written"]);
    assert_eq!(first.told(), (1, vec![false]));
}

#[test]
fn deleting_the_chat_forgets_its_changes_and_keeps_the_file() {
    let asking = Asking::for_file("write-delete", "new.txt");
    assert_eq!(asking.yes_to_the_end(), State::Complete);

    asking.chats.delete_seen(asking.id).unwrap();

    assert!(asking.changes().is_empty());
    assert!(asking.file().exists());
}

/// The owner's stop.
fn stop(asking: &Asking) {
    assert!(asking.chats.stop(asking.id, asking.answer));
}

/// A way an answer ends from outside, and the state it then has.
type Way = (&'static str, fn(&Asking), State);

const WAYS: [Way; 4] = [
    ("stop", stop, State::Stopped),
    ("close", |asking| asking.chats.close(), State::Stopped),
    ("reload", |asking| asking.chats.page_lost(), State::Stopped),
    (
        "lost",
        |asking| asking.room.stage.loses_its_sessions(),
        State::Failed,
    ),
];

#[test]
fn an_answer_that_ends_before_the_last_look_writes_nothing() {
    for (name, end, state) in WAYS {
        let asking = Asking::for_file(&format!("write-early-{name}"), "a/new.txt");

        asking.yes_and_at(Point::Temporary, end);

        assert_eq!(asking.room.end_of(asking.answer).0, state, "{name}");
        assert!(!asking.project().join("a").exists(), "{name}");
        assert_eq!(asking.changes(), ["not_written"], "{name}");
        assert_eq!(asking.told(), (0, vec![]), "{name}");
    }
}

#[test]
fn an_answer_that_ends_after_the_last_look_leaves_the_file_written_and_recorded() {
    for (name, end, state) in WAYS {
        let asking = Asking::for_file(&format!("write-late-{name}"), "a/new.txt");

        asking.yes_and_at(Point::LastLook, end);

        assert_eq!(asking.room.end_of(asking.answer).0, state, "{name}");
        assert_eq!(fs::read_to_string(asking.file()).unwrap(), MADE, "{name}");
        assert_eq!(asking.changes(), ["written"], "{name}");
        assert_eq!(asking.told(), (0, vec![]), "{name}");
    }
}

#[test]
fn an_answer_stopped_before_the_record_leaves_none() {
    let asking = Asking::for_file("write-unstarted", "a/new.txt");
    asking.room.stage.gets_ready_slowly();
    asking.yes();
    asking.room.engine_did(|log| log.waits == 1);

    assert!(asking.chats.stop(asking.id, asking.answer));
    asking.room.stage.go();

    assert_eq!(asking.ends(), State::Stopped);
    assert!(!asking.project().join("a").exists());
    assert!(asking.changes().is_empty());
}

#[test]
fn a_reload_after_a_write_ends_no_answer() {
    let asking = Asking::in_room(Room::new("write-reload"), "new.txt", [Does::Wait]);
    asking.yes();
    asking.room.engine_did(|log| log.waits == 1);

    asking.chats.page_lost();
    asking.room.stage.go();

    assert_eq!(asking.ends(), State::Complete);
}

/// A "no" changes nothing, so a reload that comes before the engine has it
/// stops no answer.
#[test]
fn a_reload_after_a_no_to_a_write_ends_no_answer() {
    let asking = Asking::for_file("write-reload-no", "new.txt");
    // The thread is kept from taking the "no" until the page has loaded.
    asking.room.stage.looks_slowly();
    asking.room.engine_did(|log| log.waits == 1);
    let number = cards(&asking.room.events(|events| !cards(events).is_empty()))[0].number;
    let (id, answer) = (asking.id, asking.answer);
    assert!(asking.chats.decide(id, answer, number, Decision::Deny));

    asking.chats.page_lost();
    asking.room.stage.go();

    assert_eq!(asking.ends(), State::Complete);
    assert_eq!(asking.told(), (0, vec![false]));
}

/// The owner is told before the write is recorded as over, so that a crash in
/// between says it twice and not never.
#[test]
fn the_owner_is_told_before_the_write_is_recorded_as_over() {
    let asking = Asking::for_file("write-told-first", "a/new.txt");
    spoil_after_the_move(&asking);
    let db = Connection::open(asking.room.db()).unwrap();
    db.execute_batch(TOLD_FIRST).unwrap();

    asking.yes();

    assert_eq!(asking.ends(), State::Complete);
    assert_eq!(asking.changes(), ["unknown"]);
}

/// Nothing of a file is written before the store holds which folder takes it.
#[test]
fn a_folder_that_cant_be_noted_takes_no_file() {
    let asking = Asking::for_file("write-unnoted", "a/new.txt");
    let db = Connection::open(asking.room.db()).unwrap();
    db.execute_batch(
        "CREATE TRIGGER unnoted BEFORE UPDATE OF folder_inode ON changes
         BEGIN SELECT RAISE(ABORT, 'full'); END",
    )
    .unwrap();

    asking.yes();

    assert_eq!(asking.ends(), State::Complete);
    asking.refused_saying(&["Rook couldn't record the change first."]);
    assert!(!asking.project().join("a").exists());
    assert_eq!(asking.changes(), ["not_written"]);
}

/// With no name for its temporary file, Rook records nothing and writes nothing.
#[test]
fn a_write_with_no_temporary_name_writes_nothing() {
    let asking = Asking::for_file("write-nameless", "a/new.txt");
    writer::testing::without_a_name(&asking.project());

    asking.yes();

    assert_eq!(asking.ends(), State::Complete);
    asking.refused_saying(&["Rook couldn't name its temporary file."]);
    assert!(!asking.project().join("a").exists());
    assert!(asking.changes().is_empty());
}

#[test]
fn a_folder_another_program_made_is_not_removed() {
    let asking = Asking::for_file("write-their-folder", "a/new.txt");
    let theirs = asking.project().join("a");
    writer::testing::at(&asking.project(), Point::Recorded, move || {
        fs::create_dir(theirs).unwrap();
    });

    asking.yes_and_at(Point::Temporary, stop);

    assert!(asking.project().join("a").is_dir());
    assert!(temps(&asking.project().join("a")).is_empty());
    assert_eq!(asking.changes(), ["not_written"]);
}

#[test]
fn a_temporary_file_that_someone_wrote_into_is_kept_and_named() {
    // In a folder Rook makes, so that the name has to lead into it.
    let asking = Asking::for_file("write-their-temp", "a/new.txt");

    asking.yes_and_at(Point::Temporary, |asking| {
        let temp = temps(&asking.project().join("a")).remove(0);
        asking.room.scratch.adopt(&temp);
        fs::write(temp, "theirs").unwrap();
        stop(asking);
    });

    let temp = temps(&asking.project().join("a")).remove(0);
    assert_eq!(fs::read_to_string(&temp).unwrap(), "theirs");
    assert_eq!(asking.changes(), ["not_written"]);
    let problem = asking.problem();
    assert!(problem.contains(&format!("{temp:?}")), "{problem}");
}

/// How often `words` stand under the answer.
fn times(asking: &Asking, words: &str) -> usize {
    asking.problem().matches(words).count()
}

/// Has someone's bytes stand in the file right after Rook moved it in, so that
/// Rook can't tell.
fn spoil_after_the_move(asking: &Asking) {
    let file = asking.file();
    writer::testing::at(&asking.project(), Point::Moved, move || {
        fs::write(file, "theirs").unwrap();
    });
}

#[test]
fn a_slow_models_warning_and_what_became_of_a_file_each_stand_once() {
    let asking = Asking::for_file("write-told-slow", "a/new.txt");
    spoil_after_the_move(&asking);
    asking.room.stage.has_a_slow_model();

    asking.yes_to_the_end();

    let warning = crate::chat::view::SLOW_WARNING;
    assert_eq!(times(&asking, warning), 1, "{}", asking.problem());
    assert_eq!(times(&asking, CANT_TELL), 1, "{}", asking.problem());
}

#[test]
fn an_engine_lost_before_the_last_look_leaves_the_owner_told() {
    let asking = Asking::for_file("write-told-early", "new.txt");

    asking.yes_and_at(Point::Temporary, |asking| {
        let temp = temps(&asking.project()).remove(0);
        asking.room.scratch.adopt(&temp);
        fs::write(temp, "theirs").unwrap();
        asking.room.stage.loses_its_sessions();
    });

    let (state, _, told) = asking.room.end_of(asking.answer);
    assert_eq!(state, State::Failed);
    assert!(asking.refused().is_empty());
    let temp = temps(&asking.project()).remove(0);
    let left = format!("Rook left these for you to look at: {temp:?}.");
    assert_eq!(times(&asking, &left), 1, "{}", asking.problem());
    // The window hears it too, after why the answer failed.
    assert_eq!(told, asking.problem());
    assert!(told.contains("this session has ended"), "{told}");
}

#[test]
fn an_engine_lost_while_it_hears_the_refusal_leaves_the_owner_told() {
    let asking = Asking::for_file("write-told-lost", "a/new.txt");
    spoil_after_the_move(&asking);

    asking.yes_and_at(Point::Settled, |asking| {
        asking.room.stage.loses_its_sessions()
    });

    assert_eq!(asking.room.end_of(asking.answer).0, State::Failed);
    assert!(asking.refused().is_empty());
    assert_eq!(times(&asking, CANT_TELL), 1, "{}", asking.problem());
}

#[test]
fn a_stop_after_the_result_is_saved_leaves_the_owner_told() {
    let asking = Asking::for_file("write-told-stop", "a/new.txt");
    spoil_after_the_move(&asking);

    asking.yes_and_at(Point::Settled, |asking| {
        // Under the answer already, so that a crash can't lose it.
        assert_eq!(times(asking, CANT_TELL), 1, "{}", asking.problem());
        stop(asking);
    });

    assert_eq!(asking.room.end_of(asking.answer).0, State::Stopped);
    assert!(asking.refused().is_empty());
    assert_eq!(times(&asking, CANT_TELL), 1, "{}", asking.problem());
}

#[test]
fn an_ending_that_cant_be_saved_still_tells_the_owner() {
    let asking = Asking::for_file("write-told-full", "a/new.txt");
    spoil_after_the_move(&asking);
    // From here on nothing under a message can be saved.
    let db = Connection::open(asking.room.db()).unwrap();
    db.execute_batch(
        "CREATE TRIGGER full BEFORE UPDATE ON messages
         BEGIN SELECT RAISE(ABORT, 'full'); END;",
    )
    .unwrap();

    asking.yes_and_at(Point::Settled, stop);

    let (state, _, told) = asking.room.end_of(asking.answer);
    assert_eq!(state, State::Failed);
    assert!(told.contains("could not be saved"), "{told}");
    assert_eq!(told.matches(CANT_TELL).count(), 1, "{told}");
}

#[test]
fn an_answer_that_has_ended_still_tells_the_owner() {
    let unsure = Asking::for_file("write-told-unsure", "a/new.txt");
    spoil_after_the_move(&unsure);
    unsure.yes_and_at(Point::LastLook, stop);
    assert_eq!(times(&unsure, CANT_TELL), 1, "{}", unsure.problem());

    let refused = Asking::for_file("write-told-refused", "a/new.txt");
    refused.yes_and_at(Point::LastLook, |asking| {
        fs::write(asking.file(), "theirs").unwrap();
        stop(asking);
    });
    let why = "Rook did not write \"a/new.txt\": Another program made something there first.";
    assert_eq!(times(&refused, why), 1, "{}", refused.problem());
}

/// Each write has words of its own, and the second takes none of the first's.
#[test]
fn two_writes_of_one_answer_both_keep_their_words() {
    let room = Room::new("write-two");
    let asking = Asking::in_room(room, "a/new.txt", [Does::Make("b/new.txt")]);
    let project = asking.project();
    for made in ["b", "b/new.txt"] {
        asking.room.scratch.adopt(&project.join(made));
    }
    spoil_after_the_move(&asking);
    let second = project.join("b/new.txt");
    writer::testing::at(&project, Point::Moved, move || {
        fs::write(second, "theirs").unwrap();
    });

    asking.yes();
    asking.room.events(|events| cards(events).len() == 2);
    asking.yes();

    assert_eq!(asking.ends(), State::Complete);
    assert_eq!(times(&asking, CANT_TELL), 1, "{}", asking.problem());
    let second = "Rook can't tell whether \"b/new.txt\" was written.";
    assert_eq!(times(&asking, second), 1, "{}", asking.problem());
}

/// The answer's text is saved as it grows, and that save must keep the words,
/// or a crash before the answer ends would lose them.
#[test]
fn a_save_of_the_text_so_far_keeps_the_words() {
    let more = [Does::Say("more"), Does::Wait];
    let asking = Asking::in_room(Room::new("write-part"), "a/new.txt", more);
    spoil_after_the_move(&asking);

    asking.yes();
    asking.room.hears(asking.answer, "more");

    assert_eq!(times(&asking, CANT_TELL), 1, "{}", asking.problem());
    asking.room.stage.go();
    assert_eq!(asking.ends(), State::Complete);
    assert_eq!(times(&asking, CANT_TELL), 1, "{}", asking.problem());
}

/// A refused call shows only so much, and a later one must not take the words
/// from under the answer, where they stand whole.
#[test]
fn words_too_long_for_a_refused_call_stand_whole_under_the_answer() {
    // Names as long as a name may be, so that two paths pass what a call shows.
    let deep = format!("{}/", "d".repeat(200)).repeat(12);
    let path: &'static str = Box::leak(format!("{deep}new.txt").into_boxed_str());
    let room = Room::new("write-long");
    let folder = room.scratch.project().join(&deep);
    room.scratch.dir(&folder);
    // Then a second call is refused, with words that fit.
    let asking = Asking::in_room(room, path, [Does::Make(".env")]);
    let closed = folder.clone();
    writer::testing::at(&asking.project(), Point::LastLook, move || {
        fs::set_permissions(closed, fs::Permissions::from_mode(0o500)).unwrap();
    });

    asking.yes_to_the_end();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();

    let temp = temps(&folder).remove(0);
    asking.room.scratch.adopt(&temp);
    let name = format!("{temp:?}");
    assert_eq!(asking.refused().len(), 2);
    assert!(!asking.refused()[0].contains(&name), "it fitted");
    assert!(asking.problem().contains(&name), "{}", asking.problem());
}

#[test]
fn a_temporary_file_that_cant_be_made_says_rook_couldnt_write_it() {
    let asking = Asking::for_file("write-unwritable", "a/new.txt");
    let folder = asking.project().join("a");
    let closed = folder.clone();
    writer::testing::at(&asking.project(), Point::Folders, move || {
        fs::set_permissions(closed, fs::Permissions::from_mode(0o500)).unwrap();
    });

    assert_eq!(asking.yes_to_the_end(), State::Complete);

    // The folder Rook made is empty, so it goes.
    assert!(!folder.exists());
    assert_eq!(asking.changes(), ["not_written"]);
    let why = "Rook did not write \"a/new.txt\": Rook couldn't write it. The file was not \
               changed.";
    asking.refused_saying(&[why, "Permission denied"]);
    assert_eq!(asking.room.stage.log().refused, [why]);
}

/// Only a change keeps a reload from leaving an answer alone.
#[test]
fn a_reload_after_an_allowed_read_ends_no_answer() {
    let room = Room::new("write-reload-read");
    let note = room.scratch.project().join("note.txt");
    room.scratch.file(&note, "x");
    let chats = room.chats();
    let id = room.session();
    let read = Does::Read("note.txt".into());
    room.stage.plays([read, Does::Done(None)]);
    // The yes waits for the engine's turn: the reload comes while it is on its way.
    room.stage.gets_ready_slowly();
    let answer = chats.send(id, "go".into()).unwrap();
    let number = cards(&room.events(|events| !cards(events).is_empty()))[0].number;
    assert!(chats.decide(id, answer, number, Decision::Approve));
    room.engine_did(|log| log.waits == 1);

    chats.page_lost();
    room.stage.go();

    assert_eq!(room.end_of(answer).0, State::Complete);
    assert_eq!(room.stage.log().answers, [true]);
}

#[test]
fn a_project_replaced_by_a_link_while_rook_writes_gets_nothing() {
    let asking = Asking::for_file("write-moved-project", "a/new.txt");
    let project = asking.project();
    let moved = project.with_file_name("moved");
    let (from, to) = (project.clone(), moved.clone());
    writer::testing::at(&project, Point::LastLook, move || {
        fs::rename(&from, &to).unwrap();
        symlink(&to, &from).unwrap();
    });

    let state = asking.yes_to_the_end();
    let folder = moved.join("a");
    let found = fs::read_dir(&folder).map(Iterator::count);
    // Put back first, so that the room can be removed.
    fs::remove_file(&project).unwrap();
    fs::rename(&moved, &project).unwrap();

    assert_eq!(state, State::Complete);
    // Rook takes its bytes back, and removes nothing through the link: the
    // folder it made stays, and is named.
    assert_eq!(found.unwrap(), 0);
    assert_eq!(asking.changes(), ["not_written"]);
    let left = format!(
        "Rook left these for you to look at: {:?}.",
        project.join("a")
    );
    asking.refused_saying(&["Rook couldn't put it in its place.", &left]);
}

/// As after a new server with less room: a yes does not carry over to it.
#[test]
fn a_new_conversation_asks_again_before_it_writes_again() {
    let asking = Asking::for_file("write-resent", "new.txt");
    assert_eq!(asking.yes_to_the_end(), State::Complete);
    fs::remove_file(asking.file()).unwrap();
    asking.room.stage.loses_its_sessions();
    let again = [Does::Make("new.txt"), Does::Done(None)];
    asking.room.stage.plays(again);

    let answer = asking.chats.send(asking.id, "again".into()).unwrap();

    // A card of its own, and nothing is written while it waits.
    asking.room.events(|events| cards(events).len() == 2);
    let (start, _, _) = asking.room.stage.log().prompts.pop().unwrap();
    assert_eq!(start, 2);
    assert!(!asking.file().exists());
    assert!(asking.chats.stop(asking.id, answer));
    asking.room.end_of(answer);
    assert!(!asking.file().exists());
}
