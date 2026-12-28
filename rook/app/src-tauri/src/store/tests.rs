//! Tests for the conversation store. Each one uses its own temporary data
//! folder and never reads the real HOME or XDG variables.

use super::changes::{COPIES_LIMIT, ChangeId, ChangeState, OldVersion, Planned};
use super::notes::{NoteId, NotesUsed, Remembered};
use super::*;
use crate::memory::NoteText;
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::sync::atomic::{AtomicUsize, Ordering};

/// A temporary data folder holding `rook/rook.db`. When the test ends it
/// removes only the files the store can make in the folders the tests use,
/// the links they make, then the folders, so it can never delete more than
/// it made.
struct Scratch {
    root: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Scratch {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let n = COUNT.fetch_add(1, Ordering::SeqCst);
        let root =
            std::env::temp_dir().join(format!("rook-store-{name}-{}-{n}", std::process::id()));
        fs::create_dir(&root).unwrap();
        Scratch { root }
    }

    fn db(&self) -> PathBuf {
        self.root.join(file::DIR_NAME).join(file::FILE_NAME)
    }

    fn open(&self) -> Store {
        Store::open(&self.db()).unwrap()
    }
}

/// Folders inside a scratch folder that tests may fill, innermost first.
const SCRATCH_DIRS: [&str; 4] = ["rook", "real-rook", "real-data/rook", "real-data"];

/// Files and links inside a scratch folder that tests may make.
const SCRATCH_FILES: [&str; 2] = ["elsewhere", "linked-data"];

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.root.join("rook"));
        for name in SCRATCH_FILES {
            let _ = fs::remove_file(self.root.join(name));
        }
        for dir in SCRATCH_DIRS {
            for path in private_files(&self.root.join(dir).join(file::FILE_NAME)) {
                let _ = fs::remove_file(path);
            }
            let _ = fs::remove_dir(self.root.join(dir));
        }
        let _ = fs::remove_dir(&self.root);
    }
}

fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o7777
}

fn project(name: &str) -> Folder {
    Folder::Project(PathBuf::from(format!(
        "/home/user/Documents/Projects/{name}"
    )))
}

/// Environment variables, as name and value.
type Env = &'static [(&'static str, &'static str)];

#[test]
fn the_store_lives_in_xdg_data_home_or_local_share() {
    let env = |pairs: &'static [(&'static str, &'static str)]| {
        move |name: &str| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| OsString::from(value))
        }
    };
    let cases: &[(Env, Option<&str>)] = &[
        (
            &[("XDG_DATA_HOME", "/data"), ("HOME", "/home/user")],
            Some("/data"),
        ),
        (&[("HOME", "/home/user")], Some("/home/user/.local/share")),
        (
            &[("XDG_DATA_HOME", ""), ("HOME", "/home/user")],
            Some("/home/user/.local/share"),
        ),
        (
            &[("XDG_DATA_HOME", "data"), ("HOME", "/home/user")],
            Some("/home/user/.local/share"),
        ),
        (&[("HOME", "home")], None),
        (&[], None),
    ];
    for (pairs, want) in cases {
        let got = file::data_home(env(pairs)).ok();
        assert_eq!(got, want.map(PathBuf::from), "for {pairs:?}");
    }
}

#[test]
fn a_new_store_and_its_folder_are_private() {
    let scratch = Scratch::new("mode");
    let store = scratch.open();
    assert_eq!(mode(store.path()), 0o600);
    assert_eq!(mode(&scratch.root.join(file::DIR_NAME)), 0o700);
    assert_eq!(
        store.schema_version().unwrap(),
        schema::MIGRATIONS.len() as u32
    );
}

#[test]
fn an_existing_store_and_side_files_are_made_private_again() {
    let scratch = Scratch::new("remode");
    drop(scratch.open());
    let files = private_files(&scratch.db());
    for path in side_files(&scratch.db()) {
        fs::write(path, b"").unwrap();
    }
    for path in &files {
        fs::set_permissions(path, fs::Permissions::from_mode(0o644)).unwrap();
    }
    file::prepare(&scratch.db()).unwrap();
    for path in &files {
        assert_eq!(mode(path), 0o600, "{path:?}");
    }
}

#[test]
fn the_store_file_is_closed_to_child_processes() {
    let scratch = Scratch::new("cloexec");
    let store = scratch.open();
    let mut seen = 0;
    for entry in fs::read_dir("/proc/self/fd").unwrap().flatten() {
        if fs::read_link(entry.path()).ok().as_deref() != Some(store.path()) {
            continue;
        }
        let fd: i32 = entry.file_name().to_str().unwrap().parse().unwrap();
        // SAFETY: F_GETFD only reads the flags of a descriptor this process holds.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
        assert!(
            flags >= 0 && flags & libc::FD_CLOEXEC != 0,
            "fd {fd} would be inherited"
        );
        seen += 1;
    }
    assert!(seen > 0, "the store's file was not open");
}

#[test]
fn a_session_round_trips_with_its_folder_binding() {
    let scratch = Scratch::new("roundtrip");
    let mut store = scratch.open();
    let home = Folder::Home(PathBuf::from("/home/user"));
    let odd = Folder::Project(PathBuf::from(OsString::from_vec(
        b"/p/caf\xe9 \xff".to_vec(),
    )));
    let first = store.create_session(&home, "Home chat").unwrap();
    let second = store.create_session(&odd, "").unwrap();
    store.add_message(first, Role::User, "hello", None).unwrap();
    store
        .add_message(first, Role::Assistant, "hi", Some("qwen3:8b"))
        .unwrap();
    assert!(store.pin_model(second, Some("claude")).unwrap());
    drop(store);

    let store = scratch.open();
    let one = store.session(first).unwrap().unwrap();
    assert_eq!(one.title, "Home chat");
    assert_eq!(one.folder, home);
    assert_eq!(one.pinned_model, None);
    let two = store.session(second).unwrap().unwrap();
    assert_eq!(two.folder, odd);
    assert_eq!(two.pinned_model.as_deref(), Some("claude"));

    let messages = store.messages(first).unwrap();
    let text: Vec<_> = messages
        .iter()
        .map(|m| (m.role, m.content.as_str(), m.model.as_deref()))
        .collect();
    assert_eq!(
        text,
        [
            (Role::User, "hello", None),
            (Role::Assistant, "hi", Some("qwen3:8b"))
        ]
    );
    assert!(messages.iter().all(|m| m.session == first));
}

#[test]
fn sessions_are_listed_most_recently_used_first() {
    let scratch = Scratch::new("list");
    let mut store = scratch.open();
    let older = store.create_session(&project("a"), "a").unwrap();
    let newer = store.create_session(&project("b"), "b").unwrap();
    let ids =
        |store: &Store| -> Vec<_> { store.sessions().unwrap().iter().map(|s| s.id).collect() };
    assert_eq!(ids(&store), [newer, older]);
    std::thread::sleep(std::time::Duration::from_millis(5));
    store
        .add_message(older, Role::User, "back to a", None)
        .unwrap();
    assert_eq!(ids(&store), [older, newer]);
}

#[test]
fn a_missing_folder_keeps_its_binding() {
    let scratch = Scratch::new("missing");
    let mut store = scratch.open();
    let gone = Folder::Project(scratch.root.join("deleted-project"));
    let id = store.create_session(&gone, "t").unwrap();
    assert!(!gone.path().exists());
    drop(store);
    assert_eq!(scratch.open().session(id).unwrap().unwrap().folder, gone);
}

#[test]
fn each_listed_session_has_the_start_of_its_first_question() {
    let scratch = Scratch::new("questions");
    let mut store = scratch.open();
    let asked = store.create_session(&project("a"), "").unwrap();
    let new = store.create_session(&project("b"), "").unwrap();
    store.begin_answer(asked, Some("grüße an alle")).unwrap();
    store.begin_answer(asked, Some("the second")).unwrap();
    let listed: HashMap<_, _> = store
        .sessions_with_questions(5)
        .unwrap()
        .into_iter()
        .map(|(session, question)| (session.id, question))
        .collect();
    // Characters are counted, not bytes.
    assert_eq!(listed[&asked].as_deref(), Some("grüße"));
    assert_eq!(listed[&new], None);
}

#[test]
fn only_a_session_nothing_was_done_with_is_taken_again() {
    let scratch = Scratch::new("unused");
    let mut store = scratch.open();
    let folder = project("app");
    let first = store.create_session(&folder, "").unwrap();
    let second = store.create_session(&folder, "").unwrap();
    // None of these: a title, a message, a model, another folder or kind.
    store.create_session(&folder, "named").unwrap();
    let asked = store.create_session(&folder, "").unwrap();
    store.add_message(asked, Role::User, "q", None).unwrap();
    let pinned = store.create_session(&folder, "").unwrap();
    store.pin_model(pinned, Some("m")).unwrap();
    store.create_session(&project("other"), "").unwrap();
    let home = Folder::Home(folder.path().to_path_buf());
    store.create_session(&home, "").unwrap();

    let aged = store.conn.execute("UPDATE sessions SET updated_ms = 1", []);
    aged.unwrap();
    assert_eq!(store.take_unused(&folder, &[]).unwrap(), Some(second));
    // It counts as just used.
    assert_eq!(store.sessions().unwrap()[0].id, second);
    assert_eq!(store.take_unused(&folder, &[second]).unwrap(), Some(first));
    assert_eq!(store.take_unused(&folder, &[first, second]).unwrap(), None);
    assert_eq!(store.take_unused(&project("none"), &[]).unwrap(), None);
}

#[test]
fn a_relink_changes_only_the_path_of_a_project_session() {
    let scratch = Scratch::new("relink");
    let mut store = scratch.open();
    let home = Folder::Home(PathBuf::from("/home/user"));
    let (old, new) = (project("old"), project("new"));
    let moved = store.create_session(&old, "t").unwrap();
    let neighbour = store.create_session(&old, "").unwrap();
    let at_home = store.create_session(&home, "").unwrap();
    store.add_message(moved, Role::User, "kept", None).unwrap();
    let before = store.session(moved).unwrap().unwrap();

    // Not what it is bound to, a Home session, and none at all.
    assert!(!store.relink(moved, new.path(), new.path()).unwrap());
    assert!(!store.relink(at_home, home.path(), new.path()).unwrap());
    assert!(!store.relink(SessionId(99), old.path(), new.path()).unwrap());
    assert!(matches!(
        store.relink(moved, old.path(), Path::new("/a/../b")),
        Err(StoreError::BadFolder(_))
    ));
    assert_eq!(store.session(moved).unwrap().unwrap(), before);

    assert!(store.relink(moved, old.path(), new.path()).unwrap());
    drop(store);
    let store = scratch.open();
    let after = Session {
        folder: new,
        ..before
    };
    assert_eq!(store.session(moved).unwrap().unwrap(), after);
    assert_eq!(store.messages(moved).unwrap()[0].content, "kept");
    assert_eq!(store.session(neighbour).unwrap().unwrap().folder, old);
    assert_eq!(store.session(at_home).unwrap().unwrap().folder, home);
}

#[test]
fn a_folder_that_is_not_a_plain_absolute_path_is_refused() {
    let scratch = Scratch::new("badfolder");
    let mut store = scratch.open();
    for path in ["relative", "/a/../b", "/a/./b", "/a//b", "/a/", ""] {
        let result = store.create_session(&Folder::Project(PathBuf::from(path)), "t");
        assert!(matches!(result, Err(StoreError::BadFolder(_))), "{path:?}");
    }
    assert!(store.sessions().unwrap().is_empty());
}

#[test]
fn a_deleted_conversation_is_gone_from_the_store() {
    let scratch = Scratch::new("delete");
    let mut store = scratch.open();
    let marker = "private-words-that-must-not-stay-7f3a";
    let kept = store.create_session(&project("kept"), "kept").unwrap();
    let id = store.create_session(&project("x"), marker).unwrap();
    store.add_message(id, Role::User, marker, None).unwrap();
    store.add_message(kept, Role::User, "stays", None).unwrap();

    assert!(store.delete_session(id).unwrap());
    assert_eq!(store.session(id).unwrap(), None);
    assert!(store.messages(id).unwrap().is_empty());
    assert_eq!(store.sessions().unwrap().len(), 1);
    assert_eq!(store.messages(kept).unwrap().len(), 1);
    assert!(!store.delete_session(id).unwrap());
    assert!(matches!(
        store.add_message(id, Role::User, "late", None),
        Err(StoreError::NoSuchSession(_))
    ));
    let next = store.create_session(&project("y"), "y").unwrap();
    assert!(next > id, "a deleted session's number was given out again");
    drop(store);

    for path in private_files(&scratch.db()) {
        let Ok(bytes) = fs::read(&path) else { continue };
        let found = bytes.windows(marker.len()).any(|w| w == marker.as_bytes());
        assert!(!found, "the deleted text is still in {path:?}");
    }
}

/// Builds a store at schema version 1, as the first Rook wrote it, with one
/// session and one message.
fn store_at_version_1(scratch: &Scratch) -> SessionId {
    let store = Store::open_with(&scratch.db(), &schema::MIGRATIONS[..1]).unwrap();
    assert_eq!(store.schema_version().unwrap(), 1);
    store
        .conn
        .execute_batch(
            "INSERT INTO sessions (title, folder_kind, folder_path, created_ms, updated_ms)
             VALUES ('old chat', 'project', CAST('/p/old' AS BLOB), 1, 2);
             INSERT INTO messages (session_id, role, content, created_ms)
             VALUES (last_insert_rowid(), 'user', 'from version 1', 3);",
        )
        .unwrap();
    SessionId(store.conn.last_insert_rowid())
}

/// Adds a message to a store from before `messages.cloud`, which
/// `add_message` can't write to.
fn old_message(store: &Store, session: SessionId, role: Role, content: &str) -> MessageId {
    store
        .conn
        .execute(
            "INSERT INTO messages (session_id, role, content, created_ms) VALUES (?1, ?2, ?3, 3)",
            params![session.0, role.as_str(), content],
        )
        .unwrap();
    MessageId(store.conn.last_insert_rowid())
}

#[test]
fn an_older_store_migrates_and_keeps_its_rows() {
    let scratch = Scratch::new("migrate");
    store_at_version_1(&scratch);

    let store = scratch.open();
    assert_eq!(
        store.schema_version().unwrap(),
        schema::MIGRATIONS.len() as u32
    );
    let sessions = store.sessions().unwrap();
    assert_eq!(sessions.len(), 1);
    let old = &sessions[0];
    assert_eq!(old.title, "old chat");
    assert_eq!(old.folder, Folder::Project(PathBuf::from("/p/old")));
    assert_eq!(old.pinned_model, None);
    let messages = store.messages(old.id).unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].content, "from version 1");
    assert_eq!(messages[0].model, None);
    assert_eq!(messages[0].state, Progress::Complete);
}

#[test]
fn a_store_from_before_model_choices_keeps_its_rows() {
    let scratch = Scratch::new("migrate-models");
    let mut old = Store::open_with(&scratch.db(), &schema::MIGRATIONS[..4]).unwrap();
    assert_eq!(old.schema_version().unwrap(), 4);
    let id = old.create_session(&project("old"), "old chat").unwrap();
    old.pin_model(id, Some("pinned:latest")).unwrap();
    old_message(&old, id, Role::User, "from before");
    drop(old);

    let store = scratch.open();
    assert_eq!(
        store.schema_version().unwrap(),
        schema::MIGRATIONS.len() as u32
    );
    assert_eq!(store.chosen_model().unwrap(), None);
    let session = store.session(id).unwrap().unwrap();
    assert_eq!(session.title, "old chat");
    assert_eq!(session.pinned_model.as_deref(), Some("pinned:latest"));
    assert_eq!(store.messages(id).unwrap()[0].content, "from before");
}

#[test]
fn the_chosen_model_is_saved_for_every_chat_and_survives_a_restart() {
    let scratch = Scratch::new("chosenmodel");
    let mut store = scratch.open();
    assert_eq!(store.chosen_model().unwrap(), None);
    store.set_chosen_model(Some("qwen3.5:4b")).unwrap();
    drop(store);

    let mut store = scratch.open();
    assert_eq!(store.chosen_model().unwrap().as_deref(), Some("qwen3.5:4b"));
    store.set_chosen_model(None).unwrap();
    drop(store);
    assert_eq!(scratch.open().chosen_model().unwrap(), None);
}

#[test]
fn an_answer_is_unfinished_until_it_ends_and_then_never_changes() {
    let scratch = Scratch::new("answer");
    let mut store = scratch.open();
    let id = store.create_session(&project("a"), "a").unwrap();
    let (question, answer) = store.begin_answer(id, Some("why?")).unwrap();
    let part = |content, state| Answer {
        content,
        state,
        engine: Some("e"),
        model: Some("m"),
        problem: None,
    };
    let half = part("be", Progress::Unfinished);
    assert!(store.save_answer(answer.id, &half).unwrap());
    drop(store);

    // As if Rook had ended here.
    let mut store = scratch.open();
    let messages = store.messages(id).unwrap();
    assert_eq!(messages[0], question.unwrap());
    assert_eq!(messages[1].content, "be");
    assert_eq!(messages[1].state, Progress::Unfinished);

    let whole = part("because", Progress::Complete);
    assert!(store.save_answer(answer.id, &whole).unwrap());
    let late = part("late", Progress::Failed);
    assert!(!store.save_answer(answer.id, &late).unwrap());
    let last = store.messages(id).unwrap().pop().unwrap();
    assert_eq!(
        (last.content.as_str(), last.state),
        ("because", Progress::Complete)
    );
    assert_eq!(
        (last.engine.as_deref(), last.model.as_deref()),
        (Some("e"), Some("m"))
    );
}

#[test]
fn no_answer_begins_in_a_session_that_is_gone() {
    let scratch = Scratch::new("answergone");
    let mut store = scratch.open();
    let id = store.create_session(&project("a"), "a").unwrap();
    store.delete_session(id).unwrap();
    assert!(matches!(
        store.begin_answer(id, Some("why?")),
        Err(StoreError::NoSuchSession(_))
    ));
}

#[test]
fn a_failed_migration_is_undone_and_keeps_the_rows() {
    let scratch = Scratch::new("failedmigration");
    store_at_version_1(&scratch);
    let broken = [
        schema::MIGRATIONS[0],
        "ALTER TABLE messages ADD COLUMN model TEXT; CREATE TABLE half (",
    ];
    let result = Store::open_with(&scratch.db(), &broken);
    assert!(matches!(
        result,
        Err(StoreError::Migration { version: 2, .. })
    ));

    // Still version 1, without the column the failed migration added first.
    let store = Store::open_with(&scratch.db(), &schema::MIGRATIONS[..1]).unwrap();
    assert_eq!(store.schema_version().unwrap(), 1);
    let columns: i64 = store
        .conn
        .query_row(
            "SELECT count(*) FROM pragma_table_info('messages') WHERE name = 'model'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(columns, 0);
    drop(store);
    let store = scratch.open();
    assert_eq!(
        store
            .messages(store.sessions().unwrap()[0].id)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_store_from_a_newer_rook_is_refused_and_left_alone() {
    let scratch = Scratch::new("toonew");
    drop(scratch.open());
    let conn = Connection::open(scratch.db()).unwrap();
    conn.pragma_update(None, "user_version", 99).unwrap();
    drop(conn);
    let before = fs::read(scratch.db()).unwrap();
    let result = Store::open(&scratch.db());
    assert!(matches!(result, Err(StoreError::TooNew { found: 99, .. })));
    assert_eq!(fs::read(scratch.db()).unwrap(), before);
}

/// Version 3 is the store of the Rook from before the record of changes.
#[test]
fn a_version_3_store_keeps_its_chats_and_then_an_older_rook_leaves_it_alone() {
    let scratch = Scratch::new("version3");
    let version_3 = &schema::MIGRATIONS[..3];
    let mut store = Store::open_with(&scratch.db(), version_3).unwrap();
    let id = store.create_session(&project("a"), "a").unwrap();
    old_message(&store, id, Role::User, "why?");
    let answer = old_message(&store, id, Role::Assistant, "");
    let unfinished = "UPDATE messages SET state = 'unfinished' WHERE id = ?1";
    store.conn.execute(unfinished, [answer.0]).unwrap();
    let ended = Answer {
        content: "because",
        state: Progress::Failed,
        engine: Some("e"),
        model: Some("m"),
        problem: Some("it broke"),
    };
    assert!(store.save_answer(answer, &ended).unwrap());
    let chats = (
        sessions_before_memory(&store),
        messages_before_notes(&store, id),
    );
    drop(store);

    let store = scratch.open();
    assert_eq!(
        store.schema_version().unwrap(),
        schema::MIGRATIONS.len() as u32
    );
    let migrated = (store.sessions().unwrap(), store.messages(id).unwrap());
    assert_eq!(migrated, chats);
    assert!(store.unsettled_changes().unwrap().is_empty());
    drop(store);

    let before = fs::read(scratch.db()).unwrap();
    let result = Store::open_with(&scratch.db(), version_3);
    let newest = schema::MIGRATIONS.len() as u32;
    assert!(matches!(
        result,
        Err(StoreError::TooNew { found, known: 3 }) if found == newest
    ));
    assert_eq!(fs::read(scratch.db()).unwrap(), before);
}

/// 3 is EXTRA: the journal's removal is saved too, so that a power cut can't
/// undo the record of a change that reached the disk.
#[test]
fn a_commit_is_saved_through_to_the_folder() {
    let scratch = Scratch::new("sync");
    let store = scratch.open();
    let level: i64 = store
        .conn
        .query_row("PRAGMA synchronous", [], |row| row.get(0))
        .unwrap();
    assert_eq!(level, 3);
}

#[test]
fn a_file_that_is_not_a_database_is_refused_and_left_alone() {
    let scratch = Scratch::new("garbage");
    fs::create_dir(scratch.root.join(file::DIR_NAME)).unwrap();
    let garbage = b"this is not a database, but it is the owner's file".repeat(100);
    fs::write(scratch.db(), &garbage).unwrap();
    assert!(matches!(
        Store::open(&scratch.db()),
        Err(StoreError::Damaged(_))
    ));
    assert_eq!(fs::read(scratch.db()).unwrap(), garbage);
}

#[test]
fn a_damaged_database_is_refused_and_left_alone() {
    let scratch = Scratch::new("corrupt");
    let mut store = scratch.open();
    let id = store.create_session(&project("c"), "c").unwrap();
    for n in 0..200 {
        store
            .add_message(
                id,
                Role::User,
                &format!("message {n} {}", "x".repeat(200)),
                None,
            )
            .unwrap();
    }
    drop(store);
    // Scribble over everything after the first page, keeping the header.
    let mut bytes = fs::read(scratch.db()).unwrap();
    for (i, byte) in bytes.iter_mut().enumerate().skip(4096) {
        *byte = (i % 251) as u8;
    }
    fs::write(scratch.db(), &bytes).unwrap();

    assert!(matches!(
        Store::open(&scratch.db()),
        Err(StoreError::Damaged(_))
    ));
    assert_eq!(fs::read(scratch.db()).unwrap(), bytes);
}

#[test]
fn a_link_in_place_of_the_store_is_refused() {
    let scratch = Scratch::new("link");
    fs::create_dir(scratch.root.join(file::DIR_NAME)).unwrap();
    let elsewhere = scratch.root.join("elsewhere");
    fs::write(&elsewhere, b"not Rook's").unwrap();
    fs::set_permissions(&elsewhere, fs::Permissions::from_mode(0o644)).unwrap();
    symlink(&elsewhere, scratch.db()).unwrap();

    assert!(matches!(
        Store::open(&scratch.db()),
        Err(StoreError::NotPrivate(_))
    ));
    assert_eq!(fs::read(&elsewhere).unwrap(), b"not Rook's");
    assert_eq!(mode(&elsewhere), 0o644);
}

#[test]
fn a_linked_rook_folder_is_followed() {
    let scratch = Scratch::new("linkeddir");
    let real = scratch.root.join("real-rook");
    fs::create_dir(&real).unwrap();
    fs::set_permissions(&real, fs::Permissions::from_mode(0o700)).unwrap();
    symlink(&real, scratch.root.join("rook")).unwrap();

    let mut store = scratch.open();
    let real_db = fs::canonicalize(&real).unwrap().join(file::FILE_NAME);
    assert_eq!(store.path(), real_db);
    assert_eq!(mode(&real_db), 0o600);
    let id = store.create_session(&project("l"), "linked").unwrap();
    drop(store);
    assert_eq!(scratch.open().session(id).unwrap().unwrap().title, "linked");
}

#[test]
fn a_linked_data_folder_is_followed() {
    let scratch = Scratch::new("linkedparent");
    let real = scratch.root.join("real-data");
    fs::create_dir(&real).unwrap();
    let linked = scratch.root.join("linked-data");
    symlink(&real, &linked).unwrap();

    let store = Store::open(&linked.join(file::DIR_NAME).join(file::FILE_NAME)).unwrap();
    let real_db = fs::canonicalize(&real)
        .unwrap()
        .join(file::DIR_NAME)
        .join(file::FILE_NAME);
    assert_eq!(store.path(), real_db);
    assert_eq!(mode(&real_db), 0o600);
    assert_eq!(mode(real_db.parent().unwrap()), 0o700);
}

#[test]
fn a_folder_others_can_write_is_refused_and_left_alone() {
    for loose in [0o720, 0o702, 0o777] {
        let scratch = Scratch::new("loosedir");
        let dir = scratch.root.join(file::DIR_NAME);
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(loose)).unwrap();
        let result = Store::open(&scratch.db());
        assert!(
            matches!(result, Err(StoreError::NotPrivate(_))),
            "{loose:o}"
        );
        assert!(!scratch.db().exists(), "{loose:o}");
        assert_eq!(mode(&dir), loose);
    }
}

#[test]
fn a_leftover_from_a_cut_off_save_does_not_stop_the_next_one() {
    let scratch = Scratch::new("leftover");
    let real = scratch.root.join("elsewhere");
    let next = file::next_to(&real);
    fs::write(&real, "old").unwrap();
    fs::write(&next, "cut off").unwrap();
    file::replace(&real, b"new").unwrap();
    assert_eq!(fs::read_to_string(&real).unwrap(), "new");
    assert_eq!(mode(&real), 0o600);
    assert!(!next.exists());
}

#[test]
fn a_save_that_cannot_start_keeps_the_old_file() {
    let scratch = Scratch::new("blocked");
    let real = scratch.root.join("elsewhere");
    let next = file::next_to(&real);
    fs::write(&real, "old").unwrap();
    fs::create_dir(&next).unwrap();
    let result = file::replace(&real, b"new");
    assert!(matches!(result, Err(StoreError::Io { .. })), "{result:?}");
    assert_eq!(fs::read_to_string(&real).unwrap(), "old");
    fs::remove_dir(&next).unwrap();
}

#[test]
fn a_save_that_fails_leaves_no_copy_of_its_text() {
    let scratch = Scratch::new("replace");
    // A folder with something in it can't be replaced by a file.
    let real = scratch.root.join(file::DIR_NAME);
    fs::create_dir(&real).unwrap();
    fs::write(real.join(file::FILE_NAME), "").unwrap();
    assert!(file::replace(&real, b"made-up text").is_err());
    assert!(!file::next_to(&real).exists());
}

#[test]
fn a_value_this_rook_cannot_read_counts_as_damage() {
    let scratch = Scratch::new("unreadable");
    let mut store = scratch.open();
    let id = store.create_session(&project("u"), "u").unwrap();
    store
        .conn
        .execute_batch(
            "INSERT INTO messages (session_id, role, content, created_ms)
             VALUES (last_insert_rowid(), 'robot', 'beep', 0);",
        )
        .unwrap();
    assert!(matches!(store.messages(id), Err(StoreError::Damaged(_))));
}

/// A change of `session`'s that replaces a file holding `old`.
fn record(store: &mut Store, session: SessionId, answer: MessageId, old: &[u8]) -> ChangeId {
    let old = OldVersion {
        hash: [1; 32],
        bytes: old,
        inode: 1,
    };
    let planned = Planned {
        folder: Path::new("/p"),
        path: Path::new("a/note.txt"),
        temp: OsStr::new(".rook-write-1"),
        old: Some(old),
        new_hash: [2; 32],
        made_folders: &[],
        added: 1,
        removed: 1,
    };
    let recorded = store.record_change(session, answer, &planned);
    recorded.unwrap().unwrap()
}

#[test]
fn a_chat_counts_the_old_versions_kept_for_it_and_no_new_file() {
    let scratch = Scratch::new("holds-versions");
    let mut store = scratch.open();
    let (session, answer) = chat_in(&mut store);
    let new_file = Planned {
        folder: Path::new("/p"),
        path: Path::new("new.txt"),
        temp: OsStr::new(".rook-write-1"),
        old: None,
        new_hash: [2; 32],
        made_folders: &[],
        added: 1,
        removed: 0,
    };
    store.record_change(session, answer, &new_file).unwrap();
    assert_eq!(store.holds(session).unwrap().old_versions, 0);
    record(&mut store, session, answer, b"old");
    assert_eq!(store.holds(session).unwrap().old_versions, 1);
}

/// Two chats whose folders are one inside the other can change the same file.
#[test]
fn an_undo_reaches_the_change_before_it_from_another_folder_of_the_chat() {
    let scratch = Scratch::new("undo-nested");
    let mut store = scratch.open();
    let (session, answer) = chat_in(&mut store);
    // Writes [1] in file 5, then [2] over it, from a folder further down.
    let mut write = |folder: &str, path: &str, old: u8, new: u8, inodes: (u64, u64)| {
        let planned = Planned {
            folder: Path::new(folder),
            path: Path::new(path),
            temp: OsStr::new(".rook-write-1"),
            old: Some(OldVersion {
                hash: [old; 32],
                bytes: b"old",
                inode: inodes.0,
            }),
            new_hash: [new; 32],
            made_folders: &[],
            added: 1,
            removed: 1,
        };
        let id = store.record_change(session, answer, &planned);
        let id = id.unwrap().unwrap();
        store.record_file(id, inodes.1).unwrap();
        store.settle_change(id, ChangeState::Written, None).unwrap();
        id
    };
    let first = write("/p", "a/note.txt", 0, 1, (4, 5));
    let second = write("/p/a", "note.txt", 1, 2, (5, 6));

    store.begin_undo(second, None).unwrap();
    store.name_undo_file(second, 7).unwrap();
    store
        .settle_undo(second, ChangeState::Undone, None)
        .unwrap();

    let first = store.undoable(session, first).unwrap().unwrap();
    assert_eq!(first.file_inode, Some(7));
}

/// The record of a change from before the undo existed stays, and can't be
/// undone, since it doesn't say which file was written.
#[test]
fn a_version_4_store_keeps_its_changes() {
    let scratch = Scratch::new("version4");
    let version_4 = &schema::MIGRATIONS[..4];
    let mut store = Store::open_with(&scratch.db(), version_4).unwrap();
    let session = store.create_session(&project("c"), "c").unwrap();
    old_message(&store, session, Role::Assistant, "");
    store
        .conn
        .execute(
            "INSERT INTO changes (session_id, answer_id, folder, path, temp_name, new_hash,
                made_folders, lines_added, lines_removed, state, created_ms)
             SELECT session_id, id, CAST('/p' AS BLOB), CAST('a.txt' AS BLOB),
                CAST('.rook-write-1' AS BLOB), zeroblob(32), x'', 1, 0, 'written', 0
             FROM messages WHERE role = 'assistant'",
            [],
        )
        .unwrap();
    drop(store);

    let store = scratch.open();

    let listed = store.listed_changes(session).unwrap().pop().unwrap();
    assert!(!listed.has_file);
    assert_eq!(listed.state, ChangeState::Written);
    let record = store.undoable(session, listed.id).unwrap().unwrap();
    assert_eq!((record.file_inode, record.undo_temp), (None, None));
    assert_eq!(record.path, Path::new("a.txt"));
}

/// A store with a chat and an answer in it.
fn chat_in(store: &mut Store) -> (SessionId, MessageId) {
    let session = store.create_session(&project("c"), "c").unwrap();
    let (_, answer) = store.begin_answer(session, Some("why?")).unwrap();
    (session, answer.id)
}

#[test]
fn only_a_change_that_didnt_write_gives_up_its_old_version() {
    let scratch = Scratch::new("copies");
    let mut store = scratch.open();
    let (session, answer) = chat_in(&mut store);
    let states = [
        ChangeState::Written,
        ChangeState::Unknown,
        ChangeState::NotWritten,
        ChangeState::Planned,
    ];
    for (at, state) in states.into_iter().enumerate() {
        let id = record(&mut store, session, answer, b"old");
        store.settle_change(id, state, None).unwrap();
        let kept = [3, 6, 6, 9][at];
        let room = store.room_for_copies().unwrap();
        assert_eq!(room, COPIES_LIMIT - kept, "{state:?}");
    }
}

/// Words and states for a row that isn't there would be lost without a word.
#[test]
fn an_update_of_one_row_fails_where_there_is_none() {
    let scratch = Scratch::new("one-row");
    let mut store = scratch.open();
    let (session, answer) = chat_in(&mut store);
    let id = record(&mut store, session, answer, b"old");
    store.record_folder(id, 7).unwrap();
    store.settle_change(id, ChangeState::Written, None).unwrap();
    store.tell_owner(answer, "words").unwrap();

    let (no_change, no_answer) = (ChangeId(id.0 + 1), MessageId(answer.0 + 1));
    let updates = [
        store.record_folder(no_change, 7),
        store.settle_change(no_change, ChangeState::Written, None),
        store.tell_owner(no_answer, "words").map(drop),
    ];
    for update in updates {
        let error = update.unwrap_err().to_string();
        assert!(error.contains("changed 0 rows"), "{error}");
    }
}

#[test]
fn words_that_stand_under_an_answer_already_are_not_added_again() {
    let scratch = Scratch::new("told");
    let mut store = scratch.open();
    let (session, answer) = chat_in(&mut store);
    for words in ["One.", "One.", "Two.", "One."] {
        store.tell_owner(answer, words).unwrap();
    }
    let problem = store.messages(session).unwrap().pop().unwrap().problem;
    assert_eq!(problem.as_deref(), Some("One. Two."));
}

#[test]
fn the_files_rook_may_have_left_are_those_it_told_of_and_those_it_never_settled() {
    let scratch = Scratch::new("kept");
    let mut store = scratch.open();
    let (session, answer) = chat_in(&mut store);
    let (other, its_answer) = chat_in(&mut store);
    let told = "Rook left /p/a/.rook-write-1 there.";
    // The note, the noted folder, and whether it ended.
    let cases = [
        (session, answer, Some(told), None, true, true),
        (session, answer, Some("Rook did it."), None, true, false),
        (session, answer, None, Some(7), false, true),
        (session, answer, None, None, false, false),
        (session, answer, None, Some(7), true, false),
        (other, its_answer, Some(told), None, true, false),
    ];
    let file = PathBuf::from("/p/a/.rook-write-1");
    for (at, (chat, answer, note, inode, ends, is_named)) in cases.into_iter().enumerate() {
        store.conn.execute("DELETE FROM changes", []).unwrap();
        let id = record(&mut store, chat, answer, b"old");
        if let Some(inode) = inode {
            store.record_folder(id, inode).unwrap();
        }
        if ends {
            store.settle_change(id, ChangeState::Unknown, note).unwrap();
        }
        let named = if is_named { vec![file.clone()] } else { vec![] };
        assert_eq!(store.kept_files(session).unwrap(), named, "case {at}");
    }
}

/// What `search` finds, with the folder's path as the only heading besides the
/// session's own title.
fn search(store: &Store, text: &str, limit: usize) -> (Vec<search::Match>, bool) {
    let Some(needle) = search::Needle::new(text) else {
        return (Vec::new(), false);
    };
    let heading = |session: &Session, _: Option<&str>| {
        let folder = session.folder.path().file_name().unwrap();
        [session.title.clone(), folder.to_string_lossy().into_owned()]
    };
    store.search(&needle, limit, 100, heading).unwrap()
}

fn ids(store: &Store, text: &str) -> Vec<SessionId> {
    let found = search(store, text, 100).0;
    found.iter().map(|one| one.session.id).collect()
}

fn piece_of(store: &Store, text: &str) -> [String; 3] {
    let piece = search(store, text, 1).0.remove(0).piece;
    [piece.before, piece.found, piece.after]
}

#[test]
fn a_search_reads_questions_answers_titles_and_folders() {
    let scratch = Scratch::new("search");
    let mut store = scratch.open();
    let first = store.create_session(&project("moonseed"), "").unwrap();
    let second = store.create_session(&project("orchard"), "Tides").unwrap();
    store
        .add_message(first, Role::User, "Why is the\nforest dark?", None)
        .unwrap();
    store
        .add_message(second, Role::User, "hello", None)
        .unwrap();
    store
        .add_message(
            second,
            Role::Assistant,
            "The FOREST sleeps. Äpfel, ΟΔΟΣ.",
            None,
        )
        .unwrap();

    // Questions and answers, the one used last first.
    assert_eq!(ids(&store, "forest"), [second, first]);
    // Upper and lower case are alike, also outside English.
    for text in ["fOrEsT sleeps", "äPFEL", "οδος", "οδοσ"] {
        assert_eq!(ids(&store, text), [second], "{text}");
    }
    // A line break is a blank like any other, and outer blanks don't count.
    assert_eq!(ids(&store, "  is the forest dark "), [first]);
    assert_eq!(ids(&store, "tides"), [second]);
    assert_eq!(ids(&store, "MOONSEED"), [first]);
    assert_eq!(ids(&store, "nowhere"), []);
    assert_eq!(ids(&store, "   "), []);
}

#[test]
fn every_character_searched_for_is_an_ordinary_one() {
    let scratch = Scratch::new("search-plain");
    let mut store = scratch.open();
    let home = Folder::Home(PathBuf::from("/home/user"));
    let mut chat = |text: &str| {
        let id = store.create_session(&home, "").unwrap();
        store.add_message(id, Role::User, text, None).unwrap();
        id
    };
    let percent = chat("100% sure");
    let under = chat("snake_case");
    let quotes = chat(r#"say "it's" \ done"#);
    chat("100 sure snakeXcase");

    assert_eq!(ids(&store, "0% s"), [percent]);
    assert_eq!(ids(&store, "e_c"), [under]);
    assert_eq!(ids(&store, r#""it's" \"#), [quotes]);
    assert_eq!(ids(&store, "'; DROP TABLE messages; --"), []);
    assert_eq!(store.sessions().unwrap().len(), 4);
}

#[test]
fn the_piece_is_the_first_match_with_a_little_around_it() {
    let scratch = Scratch::new("search-piece");
    let mut store = scratch.open();
    let id = store.create_session(&project("app"), "Named Moon").unwrap();
    let long = format!(
        "{}İ\n\n the  Moon\trises {}",
        "a".repeat(100),
        "z".repeat(100)
    );
    store.add_message(id, Role::User, &long, None).unwrap();
    store
        .add_message(id, Role::Assistant, "another moon", None)
        .unwrap();

    let [before, found, after] = piece_of(&store, "moon");
    assert_eq!(before, format!("…{}İ the ", "a".repeat(24)));
    assert_eq!(found, "Moon");
    assert_eq!(after, format!(" rises {}…", "z".repeat(53)));
    // Only the title matches.
    assert_eq!(piece_of(&store, "named"), ["", "Named", " Moon"]);
    // Short text has no "…".
    assert_eq!(piece_of(&store, "other"), ["an", "other", " moon"]);
}

#[test]
fn a_search_lists_so_many_and_says_when_there_are_more() {
    let scratch = Scratch::new("search-limit");
    let mut store = scratch.open();
    let made: Vec<_> = (0..3)
        .map(|_| store.create_session(&project("app"), "same").unwrap())
        .collect();

    let (found, more) = search(&store, "same", 2);
    let shown: Vec<_> = found.iter().map(|one| one.session.id).collect();
    assert_eq!(shown, [made[2], made[1]]);
    assert!(more);
    assert!(!search(&store, "same", 3).1);
}

/// A thousand chats of eight messages of some 800 characters each, about 6 MB.
/// A needle that is nowhere reads all of it, which is the slowest search.
#[test]
fn a_search_through_a_thousand_chats_is_quick() {
    let scratch = Scratch::new("search-speed");
    let mut store = scratch.open();
    let text = "The quick brown fox jumps over the lazy dog, über alles. ".repeat(14);
    // In one transaction, as a sync for each message would take minutes.
    let tx = store.conn.transaction().unwrap();
    for _ in 0..1000 {
        tx.execute(
            "INSERT INTO sessions (title, folder_kind, folder_path, created_ms, updated_ms)
             VALUES ('', 'home', x'2f68', 0, 0)",
            [],
        )
        .unwrap();
        let session = tx.last_insert_rowid();
        for _ in 0..8 {
            tx.execute(
                "INSERT INTO messages (session_id, role, content, created_ms)
                 VALUES (?1, 'user', ?2, 0)",
                params![session, text],
            )
            .unwrap();
        }
    }
    tx.commit().unwrap();

    // The search runs on this thread alone. Its processor time leaves out the
    // wait for a processor on a busy PC, which a clock on the wall counts.
    let before = thread_time();
    assert_eq!(ids(&store, "nowhere at all"), []);
    let took = thread_time() - before;
    println!("a search through a thousand chats took {took:?} of processor time");
    assert!(took.as_secs() < 5, "{took:?}");
}

/// The processor time this thread has used so far.
fn thread_time() -> std::time::Duration {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: the call only writes the time it is given room for.
    let failed = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) };
    assert_eq!(failed, 0);
    std::time::Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
}

#[test]
fn a_name_is_kept_and_naming_is_not_use() {
    let scratch = Scratch::new("rename");
    // A chat from a store as the first Rook made it takes a name too.
    let id = store_at_version_1(&scratch);
    let mut store = scratch.open();
    let before = store.session(id).unwrap().unwrap().updated_ms;

    assert!(store.rename(id, "Forest").unwrap());
    assert!(!store.rename(SessionId(99), "Forest").unwrap());
    drop(store);

    let store = scratch.open();
    let session = store.session(id).unwrap().unwrap();
    assert_eq!(session.title, "Forest");
    assert_eq!(session.updated_ms, before);
}

#[test]
fn an_old_hash_of_the_wrong_length_makes_its_change_unreadable() {
    let scratch = Scratch::new("old-hash");
    let mut store = scratch.open();
    let (session, answer) = chat_in(&mut store);
    record(&mut store, session, answer, b"old");
    let read = |store: &Store| store.unsettled_changes().unwrap().pop().unwrap().1;
    assert_eq!(read(&store).unwrap().old_hash, Some([1; 32]));

    store
        .conn
        .execute("UPDATE changes SET old_hash = x'00'", [])
        .unwrap();

    assert!(read(&store).is_err());
}

fn note(words: &str) -> NoteText {
    NoteText::new(words).unwrap()
}

fn file_holds(scratch: &Scratch, marker: &str) -> bool {
    private_files(&scratch.db()).iter().any(|path| {
        let bytes = fs::read(path).unwrap_or_default();
        bytes.windows(marker.len()).any(|w| w == marker.as_bytes())
    })
}

#[test]
fn a_note_keeps_all_it_has_over_a_restart() {
    let scratch = Scratch::new("note");
    let mut store = scratch.open();
    let chat = store.create_session(&project("a"), "a chat").unwrap();
    let everywhere = store.add_note(&note("typed"), None, None).unwrap();
    let folder = project("a");
    let saved = store
        .add_note(&note("from a chat"), Some(folder.path()), Some(chat))
        .unwrap();
    drop(store);

    let notes = scratch.open().notes().unwrap();
    let find = |id| notes.iter().find(|note| note.id == id).unwrap();
    let typed = find(everywhere);
    assert_eq!(typed.text.0, "typed");
    assert_eq!((&typed.project, typed.chat), (&None, None));
    assert!(!typed.cloud && !typed.chat_gone);
    assert!(typed.created_ms > 0 && typed.created_ms == typed.updated_ms);
    let saved = find(saved);
    assert_eq!(saved.project.as_deref(), Some(folder.path()));
    assert_eq!(saved.chat, Some(chat));
    assert!(!saved.chat_gone);
    assert!(!format!("{notes:?}").contains("typed"));
}

#[test]
fn a_note_outlives_its_chat_and_says_that_the_chat_is_gone() {
    let scratch = Scratch::new("note-chat");
    let mut store = scratch.open();
    let chat = store.create_session(&project("a"), "a").unwrap();
    store.add_note(&note("kept"), None, Some(chat)).unwrap();
    assert!(!store.notes().unwrap()[0].chat_gone);

    assert!(store.delete_session(chat).unwrap());
    let notes = store.notes().unwrap();
    assert_eq!(notes[0].text.0, "kept");
    assert_eq!((notes[0].chat, notes[0].chat_gone), (Some(chat), true));
}

#[test]
fn a_note_for_a_folder_that_is_not_plain_is_refused() {
    let scratch = Scratch::new("note-folder");
    let mut store = scratch.open();
    let result = store.add_note(&note("x"), Some(Path::new("relative")), None);
    assert!(matches!(result, Err(StoreError::BadFolder(_))));
    assert!(store.notes().unwrap().is_empty());
}

#[test]
fn a_deleted_or_replaced_note_is_gone_from_the_file() {
    let scratch = Scratch::new("note-delete");
    let mut store = scratch.open();
    let first = "private-first-words-91c2";
    let second = "private-second-words-44be";
    let id = store.add_note(&note(first), None, None).unwrap();
    let kept = store
        .add_note(&note("stays-here-5d1a"), None, None)
        .unwrap();
    assert!(file_holds(&scratch, first));

    assert!(store.edit_note(id, &note(second)).unwrap());
    assert!(!file_holds(&scratch, first), "the old text is still there");
    assert!(store.delete_note(id).unwrap());
    assert!(!file_holds(&scratch, second), "the deleted text is there");
    assert!(file_holds(&scratch, "stays-here-5d1a"));
    assert!(!store.delete_note(id).unwrap());
    let ids: Vec<_> = store.notes().unwrap().iter().map(|note| note.id).collect();
    assert_eq!(ids, [kept]);
    let next = store.add_note(&note("new"), None, None).unwrap();
    assert!(next > kept, "a deleted note's number was given out again");
}

#[test]
fn only_a_new_text_is_for_local_models_again() {
    let scratch = Scratch::new("note-edit");
    let mut store = scratch.open();
    let id = store.add_note(&note("one"), None, None).unwrap();
    let other = store.add_note(&note("other"), None, None).unwrap();
    assert!(store.set_note_cloud(id, true, "one").unwrap());
    assert!(store.set_note_cloud(other, true, "other").unwrap());
    let read = |store: &Store, id| {
        let notes = store.notes().unwrap();
        notes.into_iter().find(|note| note.id == id).unwrap()
    };
    // Long ago, to see whether an edit moves it.
    let age = "UPDATE notes SET updated_ms = 1";
    store.conn.execute(age, []).unwrap();

    assert!(store.edit_note(id, &note("  one ")).unwrap());
    let same = read(&store, id);
    assert!(same.cloud);
    assert_eq!(same.updated_ms, 1);

    assert!(store.edit_note(id, &note("two")).unwrap());
    let new = read(&store, id);
    assert!(!new.cloud);
    assert!(new.updated_ms > 1);
    assert_eq!(new.text.0, "two");
    assert!(read(&store, other).cloud, "another note was touched");
    assert!(!store.edit_note(NoteId(999), &note("x")).unwrap());
}

#[test]
fn a_yes_to_the_cloud_is_only_for_the_text_the_owner_saw() {
    let scratch = Scratch::new("note-cloud");
    let mut store = scratch.open();
    let id = store.add_note(&note("now"), None, None).unwrap();
    let cloud = |store: &Store| store.notes().unwrap()[0].cloud;

    assert!(!store.set_note_cloud(id, true, "before").unwrap());
    assert!(!cloud(&store));
    assert!(!store.set_note_cloud(NoteId(999), true, "now").unwrap());
    assert!(store.set_note_cloud(id, true, "now").unwrap());
    assert!(cloud(&store));
    // Taking it back needs no matching text.
    assert!(store.set_note_cloud(id, false, "before").unwrap());
    assert!(!cloud(&store));
}

/// The messages of a store from before step 8, which lacks memory's columns.
fn messages_before_notes(store: &Store, id: SessionId) -> Vec<Message> {
    let sql = "SELECT id, session_id, role, content, model, engine, state, problem,
                   NULL AS notes, 0 AS notes_left_out, NULL AS memory_note,
                   NULL AS memory_refused, 0 AS cloud, 0 AS other_folder, created_ms
               FROM messages WHERE session_id = ?1 ORDER BY id";
    let mut statement = store.conn.prepare(sql).unwrap();
    let rows = statement.query_map([id.0], Message::from_row).unwrap();
    rows.map(Result::unwrap).collect()
}

/// Version 7 is the store of the Rook whose chats got no notes.
#[test]
fn a_version_7_store_keeps_its_rows_and_gets_the_notes_of_answers() {
    let scratch = Scratch::new("version7");
    let mut old = Store::open_with(&scratch.db(), &schema::MIGRATIONS[..7]).unwrap();
    assert_eq!(old.schema_version().unwrap(), 7);
    let chat = old.create_session(&project("a"), "old chat").unwrap();
    old_message(&old, chat, Role::User, "old words");
    let answer = old_message(&old, chat, Role::Assistant, "");
    old.add_note(&note("kept"), None, None).unwrap();
    let before = (messages_before_notes(&old, chat), old.notes().unwrap());
    drop(old);

    let mut store = scratch.open();
    assert_eq!(
        store.schema_version().unwrap(),
        schema::MIGRATIONS.len() as u32
    );
    let after = (store.messages(chat).unwrap(), store.notes().unwrap());
    assert_eq!(after, before);

    let used = NotesUsed {
        used: vec![3, 1],
        left_out: 2,
    };
    store.set_answer_notes(answer, &used).unwrap();
    drop(store);
    let store = scratch.open();
    let messages = store.messages(chat).unwrap();
    assert_eq!(messages[0].notes, NotesUsed::default());
    assert_eq!(messages[1].notes, used);
    let damage = "UPDATE messages SET notes = 'three'";
    store.conn.execute(damage, []).unwrap();
    assert!(store.messages(chat).is_err());
}

/// Version 8 is the store of the Rook that saved no note from a chat.
#[test]
fn a_version_8_store_keeps_its_rows_and_gets_what_was_remembered() {
    let scratch = Scratch::new("version8");
    let mut old = Store::open_with(&scratch.db(), &schema::MIGRATIONS[..8]).unwrap();
    assert_eq!(old.schema_version().unwrap(), 8);
    let chat = old.create_session(&project("a"), "old chat").unwrap();
    old_message(&old, chat, Role::User, "old words");
    drop(old);

    let mut store = scratch.open();
    assert_eq!(store.messages(chat).unwrap()[0].content, "old words");
    assert_eq!(store.messages(chat).unwrap()[0].remembered, None);
    let (question, _) = store.begin_answer(chat, Some("remember: it")).unwrap();
    let mut question = question.unwrap();

    let folder = Path::new("/home/user/Documents/Projects/a");
    let made = store
        .remember(&mut question, Ok(note("it")), Some(folder))
        .unwrap()
        .unwrap();
    assert_eq!(question.remembered, Some(Remembered::Saved(made.0)));
    let kept = store.notes().unwrap().remove(0);
    assert_eq!(kept.project.as_deref(), Some(folder));
    assert_eq!((kept.chat, kept.cloud), (Some(chat), false));
    assert_eq!(kept.created_ms, question.created_ms);
    assert_eq!(kept.updated_ms, question.created_ms);

    // The same words in the same place are one note; elsewhere they are another.
    let again = store.remember(&mut question, Ok(note("it")), Some(folder));
    assert_eq!(again.unwrap(), None);
    assert_eq!(question.remembered, Some(Remembered::Saved(made.0)));
    let everywhere = store.remember(&mut question, Ok(note("it")), None);
    assert!(everywhere.unwrap().is_some());
    assert_eq!(store.notes().unwrap().len(), 2);
    let other = store.remember(&mut question, Ok(note("that")), Some(folder));
    assert!(other.unwrap().is_some());

    let refused = store.remember(&mut question, Err("no".into()), None);
    assert_eq!(refused.unwrap(), None);
    assert_eq!(store.notes().unwrap().len(), 3);
    drop(store);
    let store = scratch.open();
    let kept = store.messages(chat).unwrap().remove(1).remembered;
    assert_eq!(kept, Some(Remembered::Refused("no".into())));
}

/// Version 6 is the store of the Rook from before memory.
#[test]
fn a_version_6_store_keeps_its_rows_and_gets_notes() {
    let scratch = Scratch::new("version6");
    let mut old = Store::open_with(&scratch.db(), &schema::MIGRATIONS[..6]).unwrap();
    assert_eq!(old.schema_version().unwrap(), 6);
    let chat = old.create_session(&project("a"), "old chat").unwrap();
    old_message(&old, chat, Role::User, "old words");
    old.set_chosen_model(Some("m")).unwrap();
    let before = (
        sessions_before_memory(&old),
        messages_before_notes(&old, chat),
    );
    drop(old);

    let mut store = scratch.open();
    assert_eq!(
        store.schema_version().unwrap(),
        schema::MIGRATIONS.len() as u32
    );
    let after = (store.sessions().unwrap(), store.messages(chat).unwrap());
    assert_eq!(after, before);
    assert_eq!(store.chosen_model().unwrap().as_deref(), Some("m"));
    assert!(store.notes().unwrap().is_empty());
    store.add_note(&note("new"), None, Some(chat)).unwrap();
    assert_eq!(store.notes().unwrap().len(), 1);
}

/// Sessions as a store from before the chat's memory switch has them.
fn sessions_before_memory(store: &Store) -> Vec<Session> {
    let sql = "SELECT id, title, folder_kind, folder_path, pinned_model, 0 AS memory_off,
                   0 AS cloud, created_ms, updated_ms
               FROM sessions ORDER BY updated_ms DESC, id DESC";
    let mut statement = store.conn.prepare(sql).unwrap();
    let rows = statement.query_map([], Session::from_row).unwrap();
    rows.map(Result::unwrap).collect()
}

/// Version 10 is the store of the Rook whose memory had one switch for all chats.
#[test]
fn a_version_10_store_keeps_its_chats_and_they_keep_memory() {
    let scratch = Scratch::new("version10");
    let mut old = Store::open_with(&scratch.db(), &schema::MIGRATIONS[..10]).unwrap();
    assert_eq!(old.schema_version().unwrap(), 10);
    let chat = old.create_session(&project("a"), "old chat").unwrap();
    old.pin_model(chat, Some("m")).unwrap();
    old_message(&old, chat, Role::User, "old words");
    old.add_note(&note("kept"), None, Some(chat)).unwrap();
    let before = (
        sessions_before_memory(&old),
        messages_before_notes(&old, chat),
        old.notes().unwrap(),
    );
    drop(old);

    let store = scratch.open();
    assert_eq!(
        store.schema_version().unwrap(),
        schema::MIGRATIONS.len() as u32
    );
    let after = (
        store.sessions().unwrap(),
        store.messages(chat).unwrap(),
        store.notes().unwrap(),
    );
    assert_eq!(after, before);
    assert!(!store.session(chat).unwrap().unwrap().memory_off);
}

/// Version 11 is the store of the Rook from before the cloud model.
#[test]
fn a_version_11_store_stays_all_local_and_an_older_rook_then_leaves_it_alone() {
    let scratch = Scratch::new("version11");
    let version_11 = &schema::MIGRATIONS[..11];
    let mut old = Store::open_with(&scratch.db(), version_11).unwrap();
    assert_eq!(old.schema_version().unwrap(), 11);
    let chat = old.create_session(&project("a"), "project chat").unwrap();
    let home = Folder::Home(PathBuf::from("/home/user"));
    let other = old.create_session(&home, "home chat").unwrap();
    for id in [chat, other] {
        old_message(&old, id, Role::User, "asked");
        old_message(&old, id, Role::Assistant, "answered");
    }
    old.set_memory_off(chat, true).unwrap();
    old.add_project(project("a").path()).unwrap();
    drop(old);

    let store = scratch.open();
    assert_eq!(
        store.schema_version().unwrap(),
        schema::MIGRATIONS.len() as u32
    );
    let sessions = store.sessions().unwrap();
    assert_eq!(sessions.len(), 2);
    assert!(sessions.iter().all(|session| !session.cloud));
    assert!(store.session(chat).unwrap().unwrap().memory_off);
    for id in [chat, other] {
        let messages = store.messages(id).unwrap();
        let kept: Vec<_> = messages
            .iter()
            .map(|m| (m.content.as_str(), m.cloud))
            .collect();
        assert_eq!(kept, [("asked", false), ("answered", false)]);
    }
    assert!(!store.cloud_allowed(project("a").path()).unwrap());
    let odd = store.conn.execute("UPDATE messages SET cloud = 2", []);
    assert!(odd.is_err());
    let odd = store.conn.execute("UPDATE sessions SET cloud = 2", []);
    assert!(odd.is_err());
    drop(store);

    let before = fs::read(scratch.db()).unwrap();
    let result = Store::open_with(&scratch.db(), version_11);
    let newest = schema::MIGRATIONS.len() as u32;
    assert!(matches!(
        result,
        Err(StoreError::TooNew { found, known: 11 }) if found == newest
    ));
    assert_eq!(fs::read(scratch.db()).unwrap(), before);
}

#[test]
fn a_version_12_store_keeps_its_marks_and_a_relink_then_marks_only_its_chat() {
    let scratch = Scratch::new("version12");
    let version_12 = &schema::MIGRATIONS[..12];
    let mut old = Store::open_with(&scratch.db(), version_12).unwrap();
    let chat = old.create_session(&project("a"), "moved").unwrap();
    let other = old.create_session(&project("a"), "stays").unwrap();
    assert!(old.set_session_cloud(chat, true).unwrap());
    for id in [chat, other] {
        old_message(&old, id, Role::User, "asked");
    }
    drop(old);

    let mut store = scratch.open();
    let marks = |store: &Store, id| -> Vec<bool> {
        let messages = store.messages(id).unwrap();
        messages.iter().map(|m| m.other_folder).collect()
    };
    assert_eq!(marks(&store, chat), [false]);
    // One that doesn't relink marks nothing.
    let (old_path, new) = (project("a"), project("new"));
    assert!(!store.relink(chat, new.path(), old_path.path()).unwrap());
    assert_eq!(marks(&store, chat), [false]);
    assert!(store.relink(chat, old_path.path(), new.path()).unwrap());
    store.add_message(chat, Role::User, "since", None).unwrap();
    assert_eq!(marks(&store, chat), [true, false]);
    assert_eq!(marks(&store, other), [false]);
    let odd = store
        .conn
        .execute("UPDATE messages SET other_folder = 2", []);
    assert!(odd.is_err());
}

#[test]
fn a_chats_memory_switch_outlives_a_restart_a_rename_and_a_relink() {
    let scratch = Scratch::new("memory-switch");
    let mut store = scratch.open();
    let (old, new) = (project("old"), project("new"));
    let chat = store.create_session(&old, "").unwrap();
    let other = store.create_session(&old, "").unwrap();
    let made = store.add_note(&note("kept"), None, Some(chat)).unwrap();
    let is_off = |store: &Store, id| store.session(id).unwrap().unwrap().memory_off;
    assert!(store.set_memory_off(chat, true).unwrap());
    assert!(!store.set_memory_off(SessionId(99), true).unwrap());
    assert!(is_off(&store, chat) && !is_off(&store, other));

    assert!(store.rename(chat, "named").unwrap());
    assert!(store.relink(chat, old.path(), new.path()).unwrap());
    drop(store);
    let mut store = scratch.open();
    assert!(is_off(&store, chat));
    let odd = store.conn.execute("UPDATE sessions SET memory_off = 2", []);
    assert!(odd.is_err());

    assert!(store.set_memory_off(chat, false).unwrap());
    assert!(!is_off(&store, chat));
    // The switch goes with its chat, and the note stays.
    store.set_memory_off(chat, true).unwrap();
    assert!(store.delete_session(chat).unwrap());
    assert_eq!(store.session(chat).unwrap(), None);
    assert_eq!(store.notes().unwrap()[0].id, made);
}

/// One with memory off was set up by the owner, so it isn't handed out as new.
#[test]
fn a_chat_with_memory_off_is_not_taken_again() {
    let scratch = Scratch::new("memory-unused");
    let mut store = scratch.open();
    let folder = project("app");
    let chat = store.create_session(&folder, "").unwrap();
    store.set_memory_off(chat, true).unwrap();
    assert_eq!(store.take_unused(&folder, &[]).unwrap(), None);
    store.set_memory_off(chat, false).unwrap();
    assert_eq!(store.take_unused(&folder, &[]).unwrap(), Some(chat));
}
