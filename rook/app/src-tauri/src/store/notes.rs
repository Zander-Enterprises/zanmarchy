//! Memory's notes (#211): short texts that are Rook's own, kept for whichever
//! engine answers. See docs/rook-memory.md.

use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;
use serde_json::Value;

use super::{Folder, Message, MessageId, SessionId, Store, StoreError, now_ms, unreadable};
use crate::chat::view::Private;
use crate::memory::NoteText;

/// A note's number. A deleted note's number is never given out again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NoteId(pub i64);

/// One note. `Debug` doesn't show its words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub id: NoteId,
    pub text: Private<String>,
    /// The project folder it belongs to; none for everywhere.
    pub project: Option<PathBuf>,
    /// The chat it came from; none if the owner typed it.
    pub chat: Option<SessionId>,
    /// That chat has been deleted since.
    pub chat_gone: bool,
    /// Whether cloud engines may get it.
    pub cloud: bool,
    /// Milliseconds since 1970.
    pub created_ms: i64,
    /// When its text was last changed, in milliseconds since 1970.
    pub updated_ms: i64,
}

/// Which notes an answer got: their numbers only, so that a deleted note's text
/// is gone, and how many didn't fit.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct NotesUsed {
    pub used: Vec<i64>,
    pub left_out: usize,
}

impl NotesUsed {
    pub fn is_empty(&self) -> bool {
        self.used.is_empty() && self.left_out == 0
    }

    /// Reads the `notes` and `notes_left_out` columns of a message row.
    pub(super) fn from_row(row: &Row<'_>) -> rusqlite::Result<NotesUsed> {
        let column = row.as_ref().column_index("notes")?;
        let numbers: Option<String> = row.get(column)?;
        let used = numbers.map(|numbers| serde_json::from_str(&numbers));
        let used = used
            .transpose()
            .map_err(|error| unreadable(column, "notes", error.to_string()))?;
        Ok(NotesUsed {
            used: used.unwrap_or_default(),
            left_out: row.get::<_, u32>("notes_left_out")? as usize,
        })
    }
}

/// What became of a message that asked Rook to remember something.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Remembered {
    /// The note's number, never its text.
    Saved(i64),
    /// Why no note was made. It doesn't repeat the text.
    Refused(String),
}

impl Remembered {
    /// Reads the `memory_note` and `memory_refused` columns of a message row.
    pub(super) fn from_row(row: &Row<'_>) -> rusqlite::Result<Option<Remembered>> {
        let saved: Option<i64> = row.get("memory_note")?;
        let refused: Option<String> = row.get("memory_refused")?;
        Ok(saved
            .map(Remembered::Saved)
            .or(refused.map(Remembered::Refused)))
    }
}

impl Note {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Note> {
        let project: Option<Vec<u8>> = row.get("project")?;
        Ok(Note {
            id: NoteId(row.get("id")?),
            text: Private(row.get("text")?),
            project: project.map(|bytes| PathBuf::from(OsString::from_vec(bytes))),
            chat: row.get::<_, Option<i64>>("session_id")?.map(SessionId),
            chat_gone: row.get("chat_gone")?,
            cloud: row.get("cloud")?,
            created_ms: row.get("created_ms")?,
            updated_ms: row.get("updated_ms")?,
        })
    }
}

/// Writes a new note, for local models only, after checking its folder.
fn insert_note(
    conn: &Connection,
    text: &NoteText,
    project: Option<&Path>,
    chat: Option<SessionId>,
    made_ms: i64,
) -> Result<NoteId, StoreError> {
    if let Some(path) = project {
        Folder::Project(path.to_path_buf()).check()?;
    }
    conn.execute(
        "INSERT INTO notes (text, project, session_id, created_ms, updated_ms)
         VALUES (?1, ?2, ?3, ?4, ?4)",
        params![
            text.as_str(),
            project.map(|path| path.as_os_str().as_bytes()),
            chat.map(|id| id.0),
            made_ms
        ],
    )?;
    Ok(NoteId(conn.last_insert_rowid()))
}

impl Store {
    /// Saves a note, for local models only. `project` is stored as a chat's
    /// project folder is; none means everywhere.
    pub fn add_note(
        &mut self,
        text: &NoteText,
        project: Option<&Path>,
        chat: Option<SessionId>,
    ) -> Result<NoteId, StoreError> {
        insert_note(&self.conn, text, project, chat, now_ms())
    }

    /// Marks the owner's `message` with what it asked to have remembered: the
    /// note of that text in that place, made now if there is none, or why there
    /// can't be one. Returns a note made now.
    pub fn remember(
        &mut self,
        message: &mut Message,
        asked: Result<NoteText, String>,
        project: Option<&Path>,
    ) -> Result<Option<NoteId>, StoreError> {
        let tx = self.conn.transaction()?;
        let mut made = None;
        let outcome = match asked {
            Ok(text) => {
                let place = project.map(|path| path.as_os_str().as_bytes());
                let found = tx
                    .query_row(
                        "SELECT id FROM notes WHERE text = ?1 AND project IS ?2",
                        params![text.as_str(), place],
                        |row| row.get(0).map(NoteId),
                    )
                    .optional()?;
                let id = match found {
                    Some(id) => id,
                    // Made when the message was, so a later change shows.
                    None => {
                        let chat = Some(message.session);
                        let id = insert_note(&tx, &text, project, chat, message.created_ms)?;
                        made = Some(id);
                        id
                    }
                };
                Remembered::Saved(id.0)
            }
            Err(why) => Remembered::Refused(why),
        };
        let (note, refused) = match &outcome {
            Remembered::Saved(id) => (Some(*id), None),
            Remembered::Refused(why) => (None, Some(why)),
        };
        tx.execute(
            "UPDATE messages SET memory_note = ?2, memory_refused = ?3 WHERE id = ?1",
            params![message.id.0, note, refused],
        )?;
        tx.commit()?;
        message.remembered = Some(outcome);
        Ok(made)
    }

    /// Every note, the one changed last first.
    pub fn notes(&self) -> Result<Vec<Note>, StoreError> {
        // A chat's number is never given out again, so a missing one is gone.
        let mut statement = self.conn.prepare(
            "SELECT id, text, project, session_id, cloud, created_ms, updated_ms,
                 session_id IS NOT NULL
                     AND NOT EXISTS (SELECT 1 FROM sessions WHERE sessions.id = notes.session_id)
                     AS chat_gone
             FROM notes ORDER BY updated_ms DESC, id DESC",
        )?;
        let rows = statement.query_map([], Note::from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Changes a note's text. A new text is for local models only again; the
    /// same text changes nothing. Returns false if there was no such note.
    pub fn edit_note(&mut self, id: NoteId, text: &NoteText) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE notes SET
                 cloud = CASE WHEN text = ?2 THEN cloud ELSE 0 END,
                 updated_ms = CASE WHEN text = ?2 THEN updated_ms ELSE ?3 END,
                 text = ?2
             WHERE id = ?1",
            params![id.0, text.as_str(), now_ms()],
        )?;
        Ok(changed > 0)
    }

    /// Allows a note for cloud engines, or takes that back. A yes is for the
    /// text `seen`: if the note reads otherwise by now, nothing is allowed.
    /// Returns false for that, or if there was no such note.
    pub fn set_note_cloud(
        &mut self,
        id: NoteId,
        allowed: bool,
        seen: &str,
    ) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE notes SET cloud = ?2 WHERE id = ?1 AND (?2 = 0 OR text = ?3)",
            params![id.0, allowed, seen],
        )?;
        Ok(changed > 0)
    }

    /// Saves which notes an answer got.
    pub fn set_answer_notes(
        &mut self,
        answer: MessageId,
        notes: &NotesUsed,
    ) -> Result<(), StoreError> {
        let numbers = Value::from(notes.used.clone()).to_string();
        self.conn.execute(
            "UPDATE messages SET notes = ?2, notes_left_out = ?3 WHERE id = ?1",
            params![answer.0, numbers, notes.left_out as i64],
        )?;
        Ok(())
    }

    /// Deletes a note; `secure_delete` overwrites its text in the file.
    /// Returns false if there was no such note.
    pub fn delete_note(&mut self, id: NoteId) -> Result<bool, StoreError> {
        let deleted = self
            .conn
            .execute("DELETE FROM notes WHERE id = ?1", [id.0])?;
        Ok(deleted > 0)
    }
}
