//! The conversation store must be private whatever the owner's umask is. The
//! umask belongs to the whole process, so this runs in its own test binary,
//! as the only test, instead of beside tests that make files.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use rook_lib::store::{Folder, Role, Store, private_files, side_files};

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

/// The rollback journal's path: the first of `side_files`, which lists them
/// in `SIDE_SUFFIXES` order, journal first.
fn journal_path(db: &Path) -> PathBuf {
    side_files(db).swap_remove(0)
}

/// The rollback journal's mode while a write is open. The store never leaves
/// a write open, so a second connection holds one; that is the only SQL here.
fn journal_mode_during_a_write(db: &Path) -> u32 {
    let journal = journal_path(db);
    let conn = rusqlite::Connection::open(db).unwrap();
    conn.execute_batch("BEGIN IMMEDIATE; DELETE FROM messages;")
        .unwrap();
    let journal_mode = mode(&journal);
    conn.execute_batch("ROLLBACK").unwrap();
    journal_mode
}

/// Opens a store under `umask`, adds a message and looks at the journal,
/// then puts the old umask back whatever happened.
fn open_under(umask: libc::mode_t, db: &Path) -> Result<(Store, u32), String> {
    // SAFETY: umask only swaps the process's file mode mask.
    let old = unsafe { libc::umask(umask) };
    let result = Store::open(db).map_err(|e| e.to_string()).map(|mut store| {
        let id = store
            .create_session(&Folder::Home(PathBuf::from("/home/user")), "t")
            .unwrap();
        store.add_message(id, Role::User, "hello", None).unwrap();
        let journal = journal_mode_during_a_write(store.path());
        (store, journal)
    });
    // SAFETY: as above, putting the mask back.
    unsafe { libc::umask(old) };
    result
}

#[test]
fn the_store_and_its_journal_are_private_under_any_umask() {
    let root = std::env::temp_dir().join(format!("rook-store-umask-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    for umask in [0o000, 0o002, 0o022, 0o077, 0o277] {
        let data = root.join(format!("data-{umask:o}"));
        fs::create_dir(&data).unwrap();
        let db = data.join("rook").join("rook.db");

        let (store, journal) =
            open_under(umask, &db).unwrap_or_else(|e| panic!("umask {umask:o}: {e}"));
        assert_eq!(mode(store.path()), 0o600, "database, umask {umask:o}");
        assert_eq!(mode(&data.join("rook")), 0o700, "folder, umask {umask:o}");
        assert_eq!(journal, 0o600, "journal, umask {umask:o}");
        drop(store);

        for path in private_files(&db) {
            let _ = fs::remove_file(path);
        }
        fs::remove_dir(data.join("rook")).unwrap();
        fs::remove_dir(&data).unwrap();
    }
    fs::remove_dir(&root).unwrap();
}
