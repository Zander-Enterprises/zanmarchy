//! What Rook makes of a write it didn't finish (#59). A write panics at one of
//! its points, which cleans up nothing, and Rook is then opened again.

use super::*;

/// How the words for a change Rook couldn't settle after a crash begin.
const UNCHECKED: &str = "Rook couldn't finish checking";

/// Has the write of `a/b/new.txt` crash at `point`.
pub(super) fn crashed(name: &str, point: Point) -> Asking {
    let asking = Asking::for_file(name, "a/b/new.txt");
    writer::testing::at(&asking.project(), point, || {
        panic!("the test crashes the write")
    });
    assert_eq!(asking.yes_to_the_end(), State::Failed);
    asking
}

/// Opens Rook again, which settles what the crash left.
pub(super) fn reopen(asking: &mut Asking) {
    asking.chats = asking.room.chats();
    asking.chats.open(Some(asking.id)).unwrap();
}

/// What there is of the write: the folder, the temporary files, the file, and
/// how it is recorded.
fn found(asking: &Asking) -> (bool, usize, bool, Vec<String>) {
    let project = asking.project();
    (
        project.join("a").exists(),
        temps(&project.join("a/b")).len(),
        asking.file().exists(),
        asking.changes(),
    )
}

/// What there is of a write: whether the folder is there, how many temporary
/// files, whether the file is, and its recorded state.
type Found = (bool, usize, bool, &'static str);

/// Crashes a write at `point`, and looks before and after Rook is opened again.
fn crash_at(name: &str, point: Point, before: Found, after: Found) {
    let mut asking = crashed(name, point);
    let (folder, temps, file, state) = before;
    assert_eq!(found(&asking), (folder, temps, file, row(state)));

    reopen(&mut asking);

    let (folder, temps, file, state) = after;
    assert_eq!(found(&asking), (folder, temps, file, row(state)));
    // Nothing was in doubt, so nothing more is told.
    assert!(!asking.problem().contains("Rook left"));
    assert!(!asking.problem().contains("can't tell"));
}

const NOTHING: Found = (false, 0, false, "not_written");

#[test]
fn a_crash_after_the_record() {
    let before = (false, 0, false, "planned");
    crash_at("write-crash-recorded", Point::Recorded, before, NOTHING);
}

#[test]
fn a_crash_after_the_folders() {
    let before = (true, 0, false, "planned");
    crash_at("write-crash-folders", Point::Folders, before, NOTHING);
}

#[test]
fn a_crash_after_the_temporary_file() {
    let before = (true, 1, false, "planned");
    crash_at("write-crash-temporary", Point::Temporary, before, NOTHING);
}

#[test]
fn a_crash_after_the_last_look() {
    let before = (true, 1, false, "planned");
    crash_at("write-crash-looked", Point::LastLook, before, NOTHING);
}

#[test]
fn a_crash_after_the_move() {
    let before = (true, 0, true, "planned");
    let after = (true, 0, true, "written");
    crash_at("write-crash-moved", Point::Added, before, after);
}

#[test]
fn a_crash_after_the_result_is_saved() {
    let written = (true, 0, true, "written");
    crash_at("write-crash-saved", Point::Settled, written, written);
}

/// A crash mustn't have Rook remove a folder it did not make.
#[test]
fn a_crash_leaves_the_folders_that_were_there() {
    let room = Room::new("write-crash-there");
    let there = room.scratch.project().join("a");
    room.scratch.dir(&there);
    let mut asking = Asking::in_room(room, "a/b/new.txt", []);
    writer::testing::at(&asking.project(), Point::Folders, || {
        panic!("the test crashes the write")
    });
    assert_eq!(asking.yes_to_the_end(), State::Failed);

    reopen(&mut asking);

    assert!(there.is_dir());
    assert!(!there.join("b").exists());
}

#[test]
fn a_file_that_holds_something_else_after_a_crash_is_unknown_and_the_owner_is_told() {
    let mut asking = crashed("write-crash-changed", Point::Added);
    fs::write(asking.file(), "theirs").unwrap();

    reopen(&mut asking);

    assert_eq!(asking.changes(), ["unknown"]);
    assert_eq!(fs::read_to_string(asking.file()).unwrap(), "theirs");
    let problem = asking.problem();
    let file = format!(
        "Rook didn't record how its write of {:?} ended, and can't tell whether it was written.",
        asking.file()
    );
    assert!(problem.contains(&file), "{problem}");
    // The folders hold the file: they are not named as left behind.
    assert!(!problem.contains("Rook left"), "{problem}");
}

/// As at the write: told first, then recorded as over.
#[test]
fn recovery_tells_the_owner_before_it_records_how_a_change_ended() {
    let mut asking = crashed("write-crash-told-first", Point::Added);
    fs::write(asking.file(), "theirs").unwrap();
    let db = Connection::open(asking.room.db()).unwrap();
    db.execute_batch(TOLD_FIRST).unwrap();

    reopen(&mut asking);

    assert_eq!(asking.changes(), ["unknown"]);
}

/// Only what is still planned is looked at: a later change to a written file is
/// the owner's own.
#[test]
fn a_change_that_is_settled_is_not_looked_at_again() {
    let mut asking = crashed("write-crash-settled", Point::Settled);
    fs::write(asking.file(), "theirs").unwrap();

    reopen(&mut asking);

    assert_eq!(asking.changes(), ["written"]);
    assert!(!asking.problem().contains("can't tell"));
}

/// Nothing of the file is written before its folder is noted, so whatever
/// stands at its name then is not Rook's doing.
#[test]
fn a_write_that_never_noted_its_folder_is_not_written_whatever_is_there() {
    let mut asking = crashed("write-crash-unnoted", Point::Folders);
    asking.room.scratch.file(&asking.file(), MADE);

    reopen(&mut asking);

    assert_eq!(asking.changes(), ["not_written"]);
    assert_eq!(fs::read_to_string(asking.file()).unwrap(), MADE);
    assert!(!asking.problem().contains("can't tell"));
}

/// Moves the project about, and says where Rook's file is then.
type Meddle = fn(&Path) -> PathBuf;

/// The recorded path no longer leads to the folder Rook wrote into. Rook says
/// that it can't tell, never that the file wasn't written.
#[test]
fn a_folder_that_is_not_where_it_was_leaves_the_write_unknown() {
    let renamed: Meddle = |project| {
        fs::rename(project.join("a/b"), project.join("a/z")).unwrap();
        project.join("a/z/new.txt")
    };
    let replaced: Meddle = |project| {
        fs::rename(project.join("a"), project.join("old")).unwrap();
        fs::create_dir_all(project.join("a/b")).unwrap();
        project.join("old/b/new.txt")
    };
    // The folder itself, one level above where it was recorded.
    let moved_up: Meddle = |project| {
        fs::rename(project.join("a/b"), project.join("z")).unwrap();
        fs::remove_dir(project.join("a")).unwrap();
        fs::rename(project.join("z"), project.join("a")).unwrap();
        project.join("a/new.txt")
    };
    let project_gone: Meddle = |project| {
        let moved = project.with_file_name("moved");
        fs::rename(project, &moved).unwrap();
        moved.join("a/b/new.txt")
    };
    let project_replaced: Meddle = |project| {
        let moved = project.with_file_name("moved");
        fs::rename(project, &moved).unwrap();
        fs::create_dir_all(project.join("a/b")).unwrap();
        moved.join("a/b/new.txt")
    };
    let cases = [
        ("renamed", renamed),
        ("replaced", replaced),
        ("moved-up", moved_up),
        ("project-gone", project_gone),
        ("project-replaced", project_replaced),
    ];
    for (name, meddle) in cases {
        let mut asking = crashed(&format!("write-crash-{name}"), Point::Added);
        let file = asking.file();
        let now_at = meddle(&asking.project());

        reopen(&mut asking);

        assert_eq!(asking.changes(), ["unknown"], "{name}");
        let said = format!(
            "Rook didn't record how its write of {file:?} ended, and can't tell whether it was \
             written."
        );
        assert_eq!(times(&asking, &said), 1, "{name}: {}", asking.problem());
        assert_eq!(fs::read_to_string(now_at).unwrap(), MADE, "{name}");
    }
}

#[test]
fn a_link_or_a_folder_at_the_name_after_a_crash_is_unknown() {
    // The link leads to the very bytes, which following it would find.
    let link: fn(&Asking) = |asking| {
        let copy = asking.project().join("copy");
        asking.room.scratch.file(&copy, MADE);
        symlink(copy, asking.file()).unwrap();
    };
    let folder: fn(&Asking) = |asking| fs::create_dir(asking.file()).unwrap();
    for (name, put, is_link) in [("link", link, true), ("folder", folder, false)] {
        let mut asking = crashed(&format!("write-crash-at-{name}"), Point::Added);
        fs::remove_file(asking.file()).unwrap();
        put(&asking);

        reopen(&mut asking);

        assert_eq!(asking.changes(), ["unknown"], "{name}");
        assert_eq!(asking.file().is_symlink(), is_link, "{name}");
        assert_eq!(asking.file().is_dir(), !is_link, "{name}");
    }
}

#[test]
fn a_temporary_file_that_holds_something_else_after_a_crash_is_kept_and_named() {
    let mut asking = crashed("write-crash-temp", Point::Temporary);
    let temp = temps(&asking.project().join("a/b")).remove(0);
    asking.room.scratch.adopt(&temp);
    fs::write(&temp, "theirs").unwrap();

    reopen(&mut asking);

    assert_eq!(fs::read_to_string(&temp).unwrap(), "theirs");
    assert_eq!(asking.changes(), ["not_written"]);
    let problem = asking.problem();
    let left = format!("Rook left these for you to look at: {temp:?}.");
    assert!(problem.contains(&left), "{problem}");
}

/// The temporary file holds Rook's bytes, but it can't be taken away, or can't
/// be read to prove that.
#[test]
fn a_temporary_file_rook_cant_remove_or_read_after_a_crash_is_named() {
    for (name, of_folder, mode) in [("remove", true, 0o500), ("read", false, 0o000)] {
        let mut asking = crashed(&format!("write-crash-cant-{name}"), Point::Temporary);
        let folder = asking.project().join("a/b");
        let temp = temps(&folder).remove(0);
        asking.room.scratch.adopt(&temp);
        let closed = if of_folder { &folder } else { &temp };
        let open = fs::metadata(closed).unwrap().permissions();
        fs::set_permissions(closed, fs::Permissions::from_mode(mode)).unwrap();

        reopen(&mut asking);
        fs::set_permissions(closed, open).unwrap();

        assert!(temp.exists(), "{name}");
        let problem = asking.problem();
        let left = format!("Rook left these for you to look at: {temp:?}.");
        assert!(problem.contains(&left), "{name}: {problem}");
    }
}

/// A link left where the project was leads nowhere: Rook touches nothing there.
#[test]
fn a_project_replaced_by_a_link_after_a_crash_is_left_alone() {
    let mut asking = crashed("write-crash-project", Point::Temporary);
    let project = asking.project();
    let moved = project.with_file_name("moved");
    let temp = temps(&project.join("a/b")).remove(0);
    asking.room.scratch.adopt(&temp);
    fs::rename(&project, &moved).unwrap();
    symlink(&moved, &project).unwrap();

    reopen(&mut asking);

    let there = moved.join("a/b").join(temp.file_name().unwrap());
    let found = fs::read_to_string(there);
    let problem = asking.problem();
    // Put back first, so that the room can be removed.
    fs::remove_file(&project).unwrap();
    fs::rename(&moved, &project).unwrap();

    assert_eq!(found.unwrap(), MADE);
    assert_eq!(asking.changes(), ["unknown"]);
    assert!(problem.contains("can't tell"), "{problem}");
    assert!(!problem.contains("Rook left"), "{problem}");
    // The temporary file may be there still, so it is named.
    let may = format!("A file Rook was writing may be left: {temp:?}");
    assert!(problem.contains(&may), "{problem}");
}

/// Without a noted folder nothing of the file was written, so none is named.
#[test]
fn no_file_is_said_to_be_left_where_none_was_written() {
    let mut asking = crashed("write-crash-none", Point::Folders);
    let project = asking.project();
    let moved = project.with_file_name("moved");
    fs::rename(&project, &moved).unwrap();
    symlink(&moved, &project).unwrap();

    reopen(&mut asking);

    let problem = asking.problem();
    fs::remove_file(&project).unwrap();
    fs::rename(&moved, &project).unwrap();
    assert!(problem.contains("can't tell"), "{problem}");
    assert!(!problem.contains("may be left"), "{problem}");
}

#[test]
fn a_link_in_the_way_after_a_crash_is_not_followed_and_the_owner_is_told() {
    let mut asking = crashed("write-crash-link", Point::Added);
    let (folder, moved) = (asking.project().join("a"), asking.project().join("moved"));
    for made in [moved.clone(), moved.join("b"), moved.join("b/new.txt")] {
        asking.room.scratch.adopt(&made);
    }
    fs::rename(&folder, &moved).unwrap();
    symlink("moved", &folder).unwrap();

    reopen(&mut asking);

    assert_eq!(asking.changes(), ["unknown"]);
    assert_eq!(fs::read_to_string(moved.join("b/new.txt")).unwrap(), MADE);
    assert!(asking.problem().contains("can't tell"));
}

/// The record refuses to say how a change ended, as a full disk would.
pub(super) fn stuck(db: &Path) -> Connection {
    let db = Connection::open(db).unwrap();
    db.execute_batch(
        "CREATE TRIGGER stuck BEFORE UPDATE OF state ON changes
         BEGIN SELECT RAISE(ABORT, 'stuck'); END;",
    )
    .unwrap();
    db
}

#[test]
fn a_recovery_that_fails_leaves_the_chats_open_and_the_change_for_later() {
    let mut asking = crashed("write-crash-stuck", Point::Added);
    let db = stuck(&asking.room.db());

    reopen(&mut asking);
    assert_eq!(asking.changes(), ["planned"]);
    let problem = asking.problem();
    assert!(problem.contains(UNCHECKED), "{problem}");
    // The next start finds the same, and says it no second time.
    reopen(&mut asking);
    assert_eq!(asking.problem(), problem);

    db.execute_batch("DROP TRIGGER stuck").unwrap();
    reopen(&mut asking);
    assert_eq!(asking.changes(), ["written"]);
}

/// One record Rook can't read, or can't save, holds up no other, and the owner
/// hears of it under the answer that asked.
#[test]
fn a_change_that_cant_be_settled_holds_up_no_other() {
    let twice = "INSERT INTO changes (session_id, answer_id, folder, path, temp_name, new_hash,
                     made_folders, folder_inode, lines_added, lines_removed, state, created_ms)
                 SELECT session_id, answer_id, folder, path, temp_name, new_hash,
                     made_folders, folder_inode, lines_added, lines_removed, state, created_ms
                 FROM changes";
    let unreadable = "UPDATE changes SET new_hash = x'00' WHERE id = 1";
    let unsaved = "CREATE TRIGGER one BEFORE UPDATE ON changes WHEN old.id = 1
                   BEGIN SELECT RAISE(ABORT, 'stuck'); END";
    for (name, spoil, names_it) in [("unread", unreadable, false), ("unsaved", unsaved, true)] {
        let mut asking = crashed(&format!("write-crash-one-{name}"), Point::Added);
        let db = Connection::open(asking.room.db()).unwrap();
        db.execute_batch(twice).unwrap();
        db.execute_batch(spoil).unwrap();

        reopen(&mut asking);

        assert_eq!(asking.changes(), ["planned", "written"], "{name}");
        let write = match names_it {
            true => format!("its write of {:?}", asking.file()),
            false => "one of its unfinished writes".to_string(),
        };
        let said = format!("{UNCHECKED} {write}. It tries again when it next starts.");
        assert_eq!(times(&asking, &said), 1, "{name}: {}", asking.problem());
    }
}

#[test]
fn a_result_that_cant_be_saved_is_never_called_written() {
    let mut asking = Asking::for_file("write-unsaved", "a/new.txt");
    let db = stuck(&asking.room.db());

    assert_eq!(asking.yes_to_the_end(), State::Complete);

    assert_eq!(fs::read_to_string(asking.file()).unwrap(), MADE);
    assert_eq!(asking.told(), (0, vec![false]));
    asking.refused_saying(&[CANT_TELL, "it couldn't save how the write ended"]);
    assert_eq!(times(&asking, CANT_TELL), 1, "{}", asking.problem());
    assert_eq!(asking.changes(), ["planned"]);

    db.execute_batch("DROP TRIGGER stuck").unwrap();
    reopen(&mut asking);
    assert_eq!(asking.changes(), ["written"]);
}
