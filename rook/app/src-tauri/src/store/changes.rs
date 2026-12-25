//! The record of each file Rook writes after a yes (#59). A row is there before
//! the disk changes, so that a crash in between leaves a change Rook can still
//! tell about. It goes with its chat.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use rusqlite::{Row, params};

use super::{MessageId, SessionId, Store, StoreError, now_ms, unreadable};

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
}

impl ChangeState {
    fn as_str(self) -> &'static str {
        match self {
            ChangeState::Planned => "planned",
            ChangeState::Written => "written",
            ChangeState::NotWritten => "not_written",
            ChangeState::Unknown => "unknown",
        }
    }
}

/// A new file Rook is about to write. The store keeps paths as their bytes.
pub struct Planned<'a> {
    /// The chat's folder, and the file's path below it.
    pub folder: &'a Path,
    pub path: &'a Path,
    /// The name the file has, beside its place, until it goes in.
    pub temp: &'a OsStr,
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
    pub new_hash: [u8; 32],
    pub made_folders: Vec<PathBuf>,
    /// The folder that takes the file, by its number on the drive. None if the
    /// write never got as far as noting it, so that nothing of the file was
    /// written.
    pub folder_inode: Option<u64>,
}

impl Unsettled {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Unsettled> {
        let path = |name: &str| -> rusqlite::Result<PathBuf> {
            Ok(OsString::from_vec(row.get(name)?).into())
        };
        let hash: Vec<u8> = row.get("new_hash")?;
        let column = row.as_ref().column_index("new_hash")?;
        let new_hash: [u8; 32] = hash.try_into().map_err(|_| {
            unreadable(column, "new_hash", "a hash of the wrong length".to_string())
        })?;
        let folders: Vec<u8> = row.get("made_folders")?;
        let folders = folders.split(|&byte| byte == 0);
        let inode: Option<i64> = row.get("folder_inode")?;
        Ok(Unsettled {
            folder_inode: inode.map(i64::cast_unsigned),
            id: ChangeId(row.get("id")?),
            folder: path("folder")?,
            path: path("path")?,
            temp: OsString::from_vec(row.get("temp_name")?),
            new_hash,
            made_folders: folders
                .filter(|folder| !folder.is_empty())
                .map(|folder| PathBuf::from(OsStr::from_bytes(folder)))
                .collect(),
        })
    }
}

impl Store {
    /// Saves a change before it is made.
    pub fn record_change(
        &mut self,
        session: SessionId,
        answer: MessageId,
        planned: &Planned<'_>,
    ) -> Result<ChangeId, StoreError> {
        let folders = planned.made_folders.iter();
        let folders: Vec<_> = folders.map(|one| one.as_os_str().as_bytes()).collect();
        // No path holds a NUL byte, so one stands between two.
        let folders = folders.join(&0);
        self.conn.execute(
            "INSERT INTO changes (session_id, answer_id, folder, path, temp_name, new_hash,
                made_folders, lines_added, lines_removed, state, created_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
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
                now_ms()
            ],
        )?;
        Ok(ChangeId(self.conn.last_insert_rowid()))
    }

    /// Notes which folder takes the file. Nothing of the file is written before.
    pub fn record_folder(&mut self, id: ChangeId, inode: u64) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE changes SET folder_inode = ?2 WHERE id = ?1",
            params![id.0, inode.cast_signed()],
        )?;
        Ok(())
    }

    /// Saves how a change ended. `note` is what the owner was told of it.
    pub fn settle_change(
        &mut self,
        id: ChangeId,
        state: ChangeState,
        note: Option<&str>,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE changes SET state = ?2, note = ?3 WHERE id = ?1",
            params![id.0, state.as_str(), note],
        )?;
        Ok(())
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
    /// given a message's problem.
    pub fn tell_owner(&mut self, answer: MessageId, words: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE messages SET problem = coalesce(problem || ' ', '') || ?2 WHERE id = ?1",
            params![answer.0, words],
        )?;
        Ok(())
    }
}
