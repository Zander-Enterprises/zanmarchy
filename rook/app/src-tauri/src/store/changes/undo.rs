//! What the record holds for an undo (#59). An undo is recorded before the disk
//! changes, as a write is, and a change is undone at most once.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;

use rusqlite::{OptionalExtension, Row, params};

use super::{ChangeId, ChangeState, hash_in, inode_in, one_row, path_in};
use crate::store::{MessageId, SessionId, Store, StoreError};

/// One change, with all an undo asks of it.
pub struct Undoable {
    pub id: ChangeId,
    pub answer: MessageId,
    pub folder: PathBuf,
    pub path: PathBuf,
    pub state: ChangeState,
    /// None for a file Rook created.
    pub old_hash: Option<[u8; 32]>,
    pub old_bytes: Option<Vec<u8>>,
    pub new_hash: [u8; 32],
    pub folder_inode: Option<u64>,
    pub file_inode: Option<u64>,
    /// The temporary name of the last try to undo it.
    pub undo_temp: Option<OsString>,
}

/// The answer of an unfinished undo, and its row as far as it can be read.
pub type UndoingRow = (MessageId, rusqlite::Result<Undoing>);

/// An undo that no one has said the end of.
pub struct Undoing {
    pub id: ChangeId,
    pub folder: PathBuf,
    pub path: PathBuf,
    /// Saved at once for a file put back, and only after the Trash copy for one
    /// Rook created. With none, the file was not touched.
    pub temp: Option<OsString>,
    pub old_hash: Option<[u8; 32]>,
    pub new_hash: [u8; 32],
    pub folder_inode: Option<u64>,
}

fn new_hash_in(row: &Row<'_>) -> rusqlite::Result<[u8; 32]> {
    // The column is NOT NULL.
    hash_in(row, "new_hash")?.ok_or(rusqlite::Error::QueryReturnedNoRows)
}

fn temp_in(row: &Row<'_>) -> rusqlite::Result<Option<OsString>> {
    let temp: Option<Vec<u8>> = row.get("undo_temp")?;
    Ok(temp.map(OsString::from_vec))
}

impl Undoable {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Undoable> {
        let state: String = row.get("state")?;
        Ok(Undoable {
            id: ChangeId(row.get("id")?),
            answer: MessageId(row.get("answer_id")?),
            folder: path_in(row, "folder")?,
            path: path_in(row, "path")?,
            state: ChangeState::named(&state),
            old_hash: hash_in(row, "old_hash")?,
            old_bytes: row.get("old_bytes")?,
            new_hash: new_hash_in(row)?,
            folder_inode: inode_in(row, "folder_inode")?,
            file_inode: inode_in(row, "file_inode")?,
            undo_temp: temp_in(row)?,
        })
    }
}

impl Undoing {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Undoing> {
        Ok(Undoing {
            id: ChangeId(row.get("id")?),
            folder: path_in(row, "folder")?,
            path: path_in(row, "path")?,
            temp: temp_in(row)?,
            old_hash: hash_in(row, "old_hash")?,
            new_hash: new_hash_in(row)?,
            folder_inode: inode_in(row, "folder_inode")?,
        })
    }
}

impl Store {
    /// The change with this number, if it is one of this chat's.
    pub fn undoable(
        &self,
        session: SessionId,
        id: ChangeId,
    ) -> Result<Option<Undoable>, StoreError> {
        let query = "SELECT * FROM changes WHERE session_id = ?1 AND id = ?2";
        let asked = params![session.0, id.0];
        let found = self.conn.query_row(query, asked, Undoable::from_row);
        Ok(found.optional()?)
    }

    /// Records that a written change is being undone. An error for any other,
    /// so that none is undone twice.
    pub fn begin_undo(&mut self, id: ChangeId, temp: Option<&OsStr>) -> Result<(), StoreError> {
        one_row(self.conn.execute(
            "UPDATE changes SET state = ?2, undo_temp = ?3 WHERE id = ?1 AND state = ?4",
            params![
                id.0,
                ChangeState::Undoing.as_str(),
                temp.map(OsStr::as_bytes),
                ChangeState::Written.as_str()
            ],
        )?)
    }

    /// Saves the temporary name of an undo, before the file is touched.
    pub fn name_undo_temp(&mut self, id: ChangeId, temp: &OsStr) -> Result<(), StoreError> {
        one_row(self.conn.execute(
            "UPDATE changes SET undo_temp = ?2 WHERE id = ?1",
            params![id.0, temp.as_bytes()],
        )?)
    }

    /// Notes which file an undo puts back. It is not in its place before.
    pub fn name_undo_file(&mut self, id: ChangeId, inode: u64) -> Result<(), StoreError> {
        one_row(self.conn.execute(
            "UPDATE changes SET undo_inode = ?2 WHERE id = ?1",
            params![id.0, inode.cast_signed()],
        )?)
    }

    /// Saves how an undo ended. `words` are added to what the owner was told of
    /// the change before, which can name files a write left. Where the undone
    /// change had replaced the very file the change before it wrote, that one
    /// now counts the file put back as its own, so that it can be undone next.
    pub fn settle_undo(
        &mut self,
        id: ChangeId,
        state: ChangeState,
        words: Option<&str>,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        one_row(tx.execute(
            "UPDATE changes SET state = ?2, note = CASE
                WHEN ?3 IS NULL OR instr(note, ?3) > 0 THEN note
                ELSE coalesce(note || ' ', '') || ?3 END
             WHERE id = ?1",
            params![id.0, state.as_str(), words],
        )?)?;
        if state == ChangeState::Undone {
            tx.execute(
                "UPDATE changes SET file_inode = undone.undo_inode
                 FROM changes AS undone
                 WHERE undone.id = ?1 AND undone.undo_inode IS NOT NULL
                    AND changes.new_hash = undone.old_hash
                    AND changes.file_inode = undone.old_inode
                    AND changes.id = (SELECT max(id) FROM changes AS earlier
                        WHERE earlier.id < undone.id AND earlier.state = ?2
                            AND earlier.folder || '/' || earlier.path
                                = undone.folder || '/' || undone.path)",
                params![id.0, ChangeState::Written.as_str()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The undos that never ended, the oldest first.
    pub fn unsettled_undos(&self) -> Result<Vec<UndoingRow>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT * FROM changes WHERE state = ?1 ORDER BY id")?;
        let undoing = [ChangeState::Undoing.as_str()];
        let rows = statement.query_map(undoing, |row| {
            let answer = MessageId(row.get("answer_id")?);
            Ok((answer, Undoing::from_row(row)))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
