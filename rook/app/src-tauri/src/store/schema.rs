//! The store's numbered schema migrations, run in order when Rook opens it,
//! so a later Rook can change the shape without losing chats.

use rusqlite::{Connection, TransactionBehavior};

use super::StoreError;

/// Migration N (counting from 1) takes the store from version N-1 to N. Only
/// ever add to the end: a released migration is never edited, because stores
/// already at that version would never run the new text.
pub const MIGRATIONS: &[&str] = &[
    // 1: sessions, each bound to one folder, and their messages. The folder
    // is kept as raw bytes, so a path that is not UTF-8 comes back exactly.
    "CREATE TABLE sessions (
        id          INTEGER PRIMARY KEY AUTOINCREMENT,
        title       TEXT    NOT NULL,
        folder_kind TEXT    NOT NULL CHECK (folder_kind IN ('home', 'project')),
        folder_path BLOB    NOT NULL,
        created_ms  INTEGER NOT NULL,
        updated_ms  INTEGER NOT NULL
    ) STRICT;
    CREATE TABLE messages (
        id         INTEGER PRIMARY KEY AUTOINCREMENT,
        session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
        role       TEXT    NOT NULL,
        content    TEXT    NOT NULL,
        created_ms INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX messages_by_session ON messages (session_id, id);",
    // 2: which model answered each message (#50) and a model pinned to a
    // session (#60).
    "ALTER TABLE messages ADD COLUMN model TEXT;
    ALTER TABLE sessions ADD COLUMN pinned_model TEXT;",
    // 3: how far an answer got, the engine that gave it and why it ended early
    // (#50). Every message from before was saved whole.
    "ALTER TABLE messages ADD COLUMN state TEXT NOT NULL DEFAULT 'complete';
    ALTER TABLE messages ADD COLUMN engine TEXT;
    ALTER TABLE messages ADD COLUMN problem TEXT;",
    // 4: the files Rook writes after a yes (#59), each recorded before the disk
    // changes. `old_hash` and `old_bytes` are for the version of a file that
    // Rook replaced, and stay empty until Rook replaces files.
    "CREATE TABLE changes (
        id            INTEGER PRIMARY KEY AUTOINCREMENT,
        session_id    INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
        answer_id     INTEGER NOT NULL,
        folder        BLOB    NOT NULL,
        path          BLOB    NOT NULL,
        temp_name     BLOB    NOT NULL,
        old_hash      BLOB,
        new_hash      BLOB    NOT NULL,
        old_bytes     BLOB,
        made_folders  BLOB    NOT NULL,
        folder_inode  INTEGER,
        lines_added   INTEGER NOT NULL,
        lines_removed INTEGER NOT NULL,
        state         TEXT    NOT NULL,
        note          TEXT,
        created_ms    INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX changes_by_session ON changes (session_id, id);",
    // 5: the model the owner chose for all chats (#60). A chat's own pin
    // stays in `sessions.pinned_model`.
    "CREATE TABLE settings (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    ) STRICT;",
    // 6: what an undo needs (#59): which file Rook replaced and which it wrote,
    // by their numbers on the drive, and of an undo the temporary name and the
    // file that goes back, each saved before it is used.
    "ALTER TABLE changes ADD COLUMN old_inode INTEGER;
    ALTER TABLE changes ADD COLUMN file_inode INTEGER;
    ALTER TABLE changes ADD COLUMN undo_temp BLOB;
    ALTER TABLE changes ADD COLUMN undo_inode INTEGER;",
    // 7: memory's notes (#211). No project means everywhere. `session_id`
    // references nothing on purpose: a note outlives its chat.
    "CREATE TABLE notes (
        id         INTEGER PRIMARY KEY AUTOINCREMENT,
        text       TEXT    NOT NULL,
        project    BLOB,
        session_id INTEGER,
        cloud      INTEGER NOT NULL DEFAULT 0 CHECK (cloud IN (0, 1)),
        created_ms INTEGER NOT NULL,
        updated_ms INTEGER NOT NULL
    ) STRICT;",
    // 8: which notes an answer got (#211): their numbers as JSON, never their
    // text, and how many didn't fit.
    "ALTER TABLE messages ADD COLUMN notes TEXT;
    ALTER TABLE messages ADD COLUMN notes_left_out INTEGER NOT NULL DEFAULT 0;",
    // 9: what became of a message that asked Rook to remember (#211): the
    // note's number, never its text, or why none was made.
    "ALTER TABLE messages ADD COLUMN memory_note INTEGER;
    ALTER TABLE messages ADD COLUMN memory_refused TEXT;",
    // 10: the folders the owner chose as projects with the system's folder
    // chooser. A project session's `folder_path` is such a `path`, or a folder
    // directly in `~/Documents/Projects`, which needs no row here.
    "CREATE TABLE projects (
        id       INTEGER PRIMARY KEY AUTOINCREMENT,
        path     BLOB    NOT NULL UNIQUE,
        added_ms INTEGER NOT NULL
    ) STRICT;",
    // 11: the memory switch of one chat (#211). Chats from before keep memory.
    "ALTER TABLE sessions ADD COLUMN memory_off INTEGER NOT NULL DEFAULT 0
        CHECK (memory_off IN (0, 1));",
    // 12: the cloud model (#253): the folders the owner allowed, each as the
    // one that was there then, and which chats and messages are cloud. All
    // from before are local. No device number: btrfs can change it at a mount.
    "CREATE TABLE cloud_allowed (
        path       BLOB    PRIMARY KEY,
        inode      INTEGER NOT NULL,
        born_ns    INTEGER NOT NULL,
        allowed_ms INTEGER NOT NULL
    ) STRICT;
    ALTER TABLE sessions ADD COLUMN cloud INTEGER NOT NULL DEFAULT 0 CHECK (cloud IN (0, 1));
    ALTER TABLE messages ADD COLUMN cloud INTEGER NOT NULL DEFAULT 0 CHECK (cloud IN (0, 1));",
    // 13: messages said before their chat was relinked (#253). A yes for the
    // new project is no yes for them, so the cloud never gets them.
    "ALTER TABLE messages ADD COLUMN other_folder INTEGER NOT NULL DEFAULT 0
        CHECK (other_folder IN (0, 1));",
];

/// Runs each migration the store has not had, one transaction per
/// migration, so a failure leaves the store at the last version that
/// finished. Refuses a store from a newer Rook and changes nothing in it.
/// Returns the version the store is now at.
pub fn migrate(conn: &mut Connection, migrations: &[&str]) -> Result<u32, StoreError> {
    let known = migrations.len() as u32;
    loop {
        // The version is read inside the write lock, so two openers never
        // run the same migration twice.
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let found = version(&tx)?;
        if found > known {
            return Err(StoreError::TooNew { found, known });
        }
        if found == known {
            return Ok(found);
        }
        let next = found + 1;
        tx.execute_batch(migrations[found as usize])
            .map_err(|source| StoreError::Migration {
                version: next,
                source,
            })?;
        tx.pragma_update(None, "user_version", next)?;
        tx.commit()?;
    }
}

/// The schema version SQLite keeps in the file's header.
pub fn version(conn: &Connection) -> Result<u32, StoreError> {
    let raw: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    u32::try_from(raw).map_err(|_| StoreError::Damaged(format!("schema version {raw}")))
}
