//! The record of each file Rook writes after a yes (#59), with the old version
//! of one it replaces. A row is there before the disk changes, so that a crash
//! in between leaves a change Rook can still tell about. It goes with its chat.

mod undo;

pub use undo::{Undoable, Undoing, UndoingRow};

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};

use super::{MessageId, SessionId, Store, StoreError, now_ms, unreadable};

/// The most the old versions of all chats' changes take together.
pub const COPIES_LIMIT: u64 = 100_000_000;

/// Why a file whose old version doesn't fit isn't changed.
pub const NO_ROOM: &str = "Rook has no room left to keep the old version of this file. Deleting \
    a chat makes room.";

/// A change's number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChangeId(pub i64);

/// How far a change got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeState {
    /// Recorded. The disk may or may not have changed.
    Planned,
    Written,
    NotWritten,
    /// Rook can't tell whether the file was written.
    Unknown,
    /// Written, and an undo is recorded. The disk may or may not have changed.
    Undoing,
    Undone,
    /// Written, and Rook can't tell whether it was undone.
    UndoUnknown,
}

impl ChangeState {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            ChangeState::Planned => "planned",
            ChangeState::Written => "written",
            ChangeState::NotWritten => "not_written",
            ChangeState::Unknown => "unknown",
            ChangeState::Undoing => "undoing",
            ChangeState::Undone => "undone",
            ChangeState::UndoUnknown => "undo_unknown",
        }
    }

    /// A state Rook doesn't know reads as one it can't tell.
    fn named(name: &str) -> ChangeState {
        let known = [
            ChangeState::Planned,
            ChangeState::Written,
            ChangeState::NotWritten,
            ChangeState::Undoing,
            ChangeState::Undone,
            ChangeState::UndoUnknown,
        ];
        let found = known.into_iter().find(|state| state.as_str() == name);
        found.unwrap_or(ChangeState::Unknown)
    }
}

/// One change of a chat, as far as the owner is shown it.
pub struct Listed {
    pub id: ChangeId,
    pub answer: MessageId,
    /// The chat's folder and the path below it.
    pub file: PathBuf,
    pub added: usize,
    pub removed: usize,
    pub state: ChangeState,
    /// What the owner was told of it.
    pub note: Option<String>,
    /// Which file was written is noted, so it can be told from another one.
    pub has_file: bool,
}

const LISTED: &str = "SELECT id, answer_id, folder, path, lines_added, lines_removed, state, note,
    file_inode IS NOT NULL AS has_file FROM changes";

impl Listed {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Listed> {
        let state: String = row.get("state")?;
        Ok(Listed {
            id: ChangeId(row.get("id")?),
            answer: MessageId(row.get("answer_id")?),
            file: path_in(row, "folder")?.join(path_in(row, "path")?),
            added: row.get::<_, i64>("lines_added")? as usize,
            removed: row.get::<_, i64>("lines_removed")? as usize,
            state: ChangeState::named(&state),
            note: row.get("note")?,
            has_file: row.get("has_file")?,
        })
    }
}

/// A path the store keeps as its bytes.
fn path_in(row: &Row<'_>, column: &str) -> rusqlite::Result<PathBuf> {
    Ok(OsString::from_vec(row.get(column)?).into())
}

/// A SHA-256 as the store keeps it, or None where there is none.
fn hash_in(row: &Row<'_>, name: &'static str) -> rusqlite::Result<Option<[u8; 32]>> {
    let Some(found) = row.get::<_, Option<Vec<u8>>>(name)? else {
        return Ok(None);
    };
    let column = row.as_ref().column_index(name)?;
    let wrong = || unreadable(column, name, "a hash of the wrong length".to_string());
    found.try_into().map(Some).map_err(|_| wrong())
}

/// A file's or folder's number on the drive, or None where none was noted.
fn inode_in(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<u64>> {
    let inode: Option<i64> = row.get(column)?;
    Ok(inode.map(i64::cast_unsigned))
}

/// What a file held before Rook replaces it.
pub struct OldVersion<'a> {
    pub hash: [u8; 32],
    pub bytes: &'a [u8],
    /// The file that held it, by its number on the drive.
    pub inode: u64,
}

/// A file Rook is about to write. The store keeps paths as their bytes.
pub struct Planned<'a> {
    /// The chat's folder, and the file's path below it.
    pub folder: &'a Path,
    pub path: &'a Path,
    /// The name the file has, beside its place, until it goes in.
    pub temp: &'a OsStr,
    /// None for a new file.
    pub old: Option<OldVersion<'a>>,
    /// The SHA-256 of what is to be written.
    pub new_hash: [u8; 32],
    /// The folders still to make, below the chat's, the outermost first.
    pub made_folders: &'a [PathBuf],
    pub added: usize,
    pub removed: usize,
}

/// The answer of an unsettled row, and the row as far as it can be read.
pub type UnsettledRow = (MessageId, rusqlite::Result<Unsettled>);

/// A change that no one has said the end of. See `Planned` for its parts.
pub struct Unsettled {
    pub id: ChangeId,
    pub folder: PathBuf,
    pub path: PathBuf,
    pub temp: OsString,
    /// None for a new file.
    pub old_hash: Option<[u8; 32]>,
    pub new_hash: [u8; 32],
    pub made_folders: Vec<PathBuf>,
    /// The folder that takes the file, by its number on the drive. None if the
    /// write never got as far as noting it, so that nothing of the file was
    /// written.
    pub folder_inode: Option<u64>,
}

impl Unsettled {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Unsettled> {
        let new_hash = hash_in(row, "new_hash")?;
        // The column is NOT NULL.
        let new_hash = new_hash.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
        let folders: Vec<u8> = row.get("made_folders")?;
        let folders = folders.split(|&byte| byte == 0);
        Ok(Unsettled {
            folder_inode: inode_in(row, "folder_inode")?,
            id: ChangeId(row.get("id")?),
            folder: path_in(row, "folder")?,
            path: path_in(row, "path")?,
            temp: OsString::from_vec(row.get("temp_name")?),
            old_hash: hash_in(row, "old_hash")?,
            new_hash,
            made_folders: folders
                .filter(|folder| !folder.is_empty())
                .map(|folder| PathBuf::from(OsStr::from_bytes(folder)))
                .collect(),
        })
    }
}

/// How many more bytes of old versions fit.
fn room(conn: &Connection) -> Result<u64, StoreError> {
    let kept = "SELECT coalesce(sum(length(old_bytes)), 0) FROM changes";
    let kept: i64 = conn.query_row(kept, [], |row| row.get(0))?;
    Ok(COPIES_LIMIT.saturating_sub(kept.cast_unsigned()))
}

/// Refuses an update that was to change one row, and didn't.
fn one_row(changed: usize) -> Result<(), StoreError> {
    if changed == 1 {
        return Ok(());
    }
    Err(rusqlite::Error::StatementChangedRows(changed).into())
}

impl Store {
    /// How large an old version may be and still be kept.
    pub fn room_for_copies(&self) -> Result<u64, StoreError> {
        room(&self.conn)
    }

    /// Saves a change before it is made, its old version in the same step. None
    /// if that one doesn't fit, and then nothing is saved.
    pub fn record_change(
        &mut self,
        session: SessionId,
        answer: MessageId,
        planned: &Planned<'_>,
    ) -> Result<Option<ChangeId>, StoreError> {
        // Immediate, so that no one adds to the sum before the row is in.
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let old = planned.old.as_ref();
        if old.map_or(0, |old| old.bytes.len() as u64) > room(&tx)? {
            return Ok(None);
        }
        let folders = planned.made_folders.iter();
        let folders: Vec<_> = folders.map(|one| one.as_os_str().as_bytes()).collect();
        // No path holds a NUL byte, so one stands between two.
        let folders = folders.join(&0);
        tx.execute(
            "INSERT INTO changes (session_id, answer_id, folder, path, temp_name, new_hash,
                made_folders, lines_added, lines_removed, state, created_ms, old_hash, old_bytes,
                old_inode)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                session.0,
                answer.0,
                planned.folder.as_os_str().as_bytes(),
                planned.path.as_os_str().as_bytes(),
                planned.temp.as_bytes(),
                planned.new_hash.as_slice(),
                folders,
                planned.added as i64,
                planned.removed as i64,
                ChangeState::Planned.as_str(),
                now_ms(),
                old.map(|old| old.hash.as_slice()),
                old.map(|old| old.bytes),
                old.map(|old| old.inode.cast_signed()),
            ],
        )?;
        let id = ChangeId(tx.last_insert_rowid());
        tx.commit()?;
        Ok(Some(id))
    }

    /// Notes which folder takes the file. Nothing of the file is written before.
    pub fn record_folder(&mut self, id: ChangeId, inode: u64) -> Result<(), StoreError> {
        one_row(self.conn.execute(
            "UPDATE changes SET folder_inode = ?2 WHERE id = ?1",
            params![id.0, inode.cast_signed()],
        )?)
    }

    /// Notes which file takes the change. It is not in its place before.
    pub fn record_file(&mut self, id: ChangeId, inode: u64) -> Result<(), StoreError> {
        one_row(self.conn.execute(
            "UPDATE changes SET file_inode = ?2 WHERE id = ?1",
            params![id.0, inode.cast_signed()],
        )?)
    }

    /// Saves how a change ended. `note` is what the owner was told of it. One
    /// that didn't write the file keeps no old version.
    pub fn settle_change(
        &mut self,
        id: ChangeId,
        state: ChangeState,
        note: Option<&str>,
    ) -> Result<(), StoreError> {
        let keeps_old = state != ChangeState::NotWritten;
        one_row(self.conn.execute(
            "UPDATE changes SET state = ?2, note = ?3,
                old_bytes = CASE WHEN ?4 THEN old_bytes END
             WHERE id = ?1",
            params![id.0, state.as_str(), note, keeps_old],
        )?)
    }

    /// The files changes of this chat may have left: those the owner was told
    /// of, and those of writes and undos that never ended. A change that leaves
    /// one must name it in its note by its temporary name.
    pub fn kept_files(&self, session: SessionId) -> Result<Vec<PathBuf>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, folder, path, temp_name AS temp FROM changes
             WHERE session_id = ?1 AND (instr(note, CAST(temp_name AS TEXT)) > 0
                OR (state = ?2 AND folder_inode IS NOT NULL))
             UNION ALL
             SELECT id, folder, path, undo_temp AS temp FROM changes
             WHERE session_id = ?1 AND undo_temp IS NOT NULL
                AND (instr(note, CAST(undo_temp AS TEXT)) > 0 OR state = ?3)
             ORDER BY id",
        )?;
        let asked = params![
            session.0,
            ChangeState::Planned.as_str(),
            ChangeState::Undoing.as_str()
        ];
        let rows = statement.query_map(asked, |row| {
            let below = path_in(row, "path")?;
            let parent = below.parent().unwrap_or(Path::new(""));
            Ok(path_in(row, "folder")?
                .join(parent)
                .join(path_in(row, "temp")?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The changes of a chat, the oldest first.
    pub fn listed_changes(&self, session: SessionId) -> Result<Vec<Listed>, StoreError> {
        let query = format!("{LISTED} WHERE session_id = ?1 ORDER BY id");
        let mut statement = self.conn.prepare(&query)?;
        let rows = statement.query_map([session.0], Listed::from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// One change, unless its chat was deleted.
    pub fn listed_change(&self, id: ChangeId) -> Result<Option<Listed>, StoreError> {
        let query = format!("{LISTED} WHERE id = ?1");
        let found = self.conn.query_row(&query, [id.0], Listed::from_row);
        Ok(found.optional()?)
    }

    /// The changes that are still `Planned`, the oldest first, each with the
    /// answer that asked for it. A row that can't be read is an error of its
    /// own, so that it hides no other.
    pub fn unsettled_changes(&self) -> Result<Vec<UnsettledRow>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT * FROM changes WHERE state = ?1 ORDER BY id")?;
        let planned = [ChangeState::Planned.as_str()];
        let rows = statement.query_map(planned, |row| {
            let answer = MessageId(row.get("answer_id")?);
            Ok((answer, Unsettled::from_row(row)))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Adds `words` under the answer, for the owner alone: no engine is ever
    /// given a message's problem. Words that stand there already aren't added.
    /// Returns all that stands there now.
    pub fn tell_owner(&mut self, answer: MessageId, words: &str) -> Result<String, StoreError> {
        one_row(self.conn.execute(
            "UPDATE messages SET problem = CASE
                WHEN instr(problem, ?2) > 0 THEN problem
                ELSE coalesce(problem || ' ', '') || ?2 END
             WHERE id = ?1",
            params![answer.0, words],
        )?)?;
        let problem = "SELECT problem FROM messages WHERE id = ?1";
        let problem = self.conn.query_row(problem, [answer.0], |row| row.get(0))?;
        Ok(problem)
    }
}
