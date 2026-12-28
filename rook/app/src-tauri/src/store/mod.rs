//! Rook's conversation store: every session, its messages and the one folder
//! it is bound to, in `$XDG_DATA_HOME/rook/rook.db`, private to the owner.
//!
//! Rook is the only reader and writer. No engine may open these files. R6a
//! builds its deny list from `private_files(store.path())`, the real path
//! with any linked folders resolved, and also denies the linked spelling the
//! owner gave, since an engine could name the file either way. Never store
//! credentials or tokens here.
//!
//! Deleting a conversation overwrites its text in `rook.db` (SQLite's
//! `secure_delete`). That does not reach copies outside the file: the
//! rollback journal of a deleting write is removed, not overwritten, so its
//! old pages stay in free disk blocks until reused, and on btrfs or another
//! copy-on-write filesystem, older blocks and snapshots keep earlier
//! versions of the file.

pub mod changes;
pub mod cloud;
mod error;
pub mod file;
pub mod notes;
pub mod projects;
pub mod schema;
pub mod search;
#[cfg(test)]
mod tests;

use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ValueRef};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params};

use crate::team;

pub use error::StoreError;
pub use file::{private_files, side_files};

/// The folder a session works in. The path is kept exactly as it was given,
/// even after the folder disappears. Only `Store::relink` changes it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Folder {
    /// The owner's home folder, with broad access.
    Home(PathBuf),
    /// A project, normally `~/Documents/Projects/<name>`.
    Project(PathBuf),
}

impl Folder {
    pub fn path(&self) -> &Path {
        match self {
            Folder::Home(path) | Folder::Project(path) => path,
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Folder::Home(_) => "home",
            Folder::Project(_) => "project",
        }
    }

    /// Only an absolute path with no `.`, `..`, doubled or trailing slash,
    /// so one folder is always stored the same way.
    fn check(&self) -> Result<(), StoreError> {
        let path = self.path();
        let plain = path.is_absolute()
            && !path.components().any(|part| part == Component::ParentDir)
            && path.components().collect::<PathBuf>().as_os_str() == path.as_os_str();
        if plain {
            return Ok(());
        }
        Err(StoreError::BadFolder(path.to_path_buf()))
    }

    /// Reads the `folder_kind` and `folder_path` columns of a session row.
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Folder> {
        let kind_column = row.as_ref().column_index("folder_kind")?;
        let kind: String = row.get(kind_column)?;
        let path: Vec<u8> = row.get("folder_path")?;
        let path = PathBuf::from(std::ffi::OsString::from_vec(path));
        match kind.as_str() {
            "home" => Ok(Folder::Home(path)),
            "project" => Ok(Folder::Project(path)),
            other => Err(unreadable(
                kind_column,
                "folder_kind",
                format!("folder kind {other:?}"),
            )),
        }
    }
}

/// Who wrote a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

impl Role {
    fn as_str(self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Assistant => "assistant",
        }
    }
}

impl FromSql for Role {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Role> {
        match value.as_str()? {
            "user" => Ok(Role::User),
            "assistant" => Ok(Role::Assistant),
            other => Err(FromSqlError::Other(
                format!("message role {other:?}").into(),
            )),
        }
    }
}

/// How far a message got. The owner's own are always complete.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Being written. If Rook ends meanwhile it stays so, and what is there
    /// is only a part.
    Unfinished,
    Complete,
    /// The owner stopped it, or closed Rook.
    Stopped,
    Failed,
}

impl Progress {
    fn as_str(self) -> &'static str {
        match self {
            Progress::Unfinished => "unfinished",
            Progress::Complete => "complete",
            Progress::Stopped => "stopped",
            Progress::Failed => "failed",
        }
    }
}

impl FromSql for Progress {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Progress> {
        match value.as_str()? {
            "unfinished" => Ok(Progress::Unfinished),
            "complete" => Ok(Progress::Complete),
            "stopped" => Ok(Progress::Stopped),
            "failed" => Ok(Progress::Failed),
            other => Err(FromSqlError::Other(
                format!("message state {other:?}").into(),
            )),
        }
    }
}

/// A session's number. A deleted session's number is never given out again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(pub i64);

/// A message's number, in the order messages were added.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MessageId(pub i64);

/// One conversation and the folder it is bound to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub id: SessionId,
    pub title: String,
    pub folder: Folder,
    /// The model the owner pinned to this session (#60), if any.
    pub pinned_model: Option<String>,
    /// The owner turned memory off for this chat (#211).
    pub memory_off: bool,
    /// The chat answers with the cloud model (#253). The owner can't set it yet.
    pub cloud: bool,
    /// Milliseconds since 1970.
    pub created_ms: i64,
    /// When the last message was added, in milliseconds since 1970.
    pub updated_ms: i64,
}

/// One message in a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub id: MessageId,
    pub session: SessionId,
    pub role: Role,
    pub content: String,
    /// The model that answered, as the engine reported it (#50); none for the
    /// owner's own messages, or if the engine didn't say.
    pub model: Option<String>,
    /// The engine that answered.
    pub engine: Option<String>,
    pub state: Progress,
    /// Why an answer ended early, for the owner.
    pub problem: Option<String>,
    /// The notes an answer got.
    pub notes: notes::NotesUsed,
    /// Of the owner's: what became of its asking to be remembered.
    pub remembered: Option<notes::Remembered>,
    /// Its chat was a cloud chat when it was added (#253).
    pub cloud: bool,
    /// Added before its chat was relinked, so of another folder (#253).
    pub other_folder: bool,
    pub created_ms: i64,
}

/// How much of a chat the store holds, for the question before a delete.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Holds {
    pub messages: u32,
    /// Notes saved from it, which stay when it is deleted.
    pub notes: u32,
    /// Old versions kept of files replaced for it, which go with it.
    pub old_versions: u32,
}

/// What `Store::save_answer` writes.
pub struct Answer<'a> {
    pub content: &'a str,
    pub state: Progress,
    pub engine: Option<&'a str>,
    pub model: Option<&'a str>,
    pub problem: Option<&'a str>,
}

impl Session {
    /// Reads a row selected with `SESSION_COLUMNS`.
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Session> {
        Ok(Session {
            id: SessionId(row.get("id")?),
            title: row.get("title")?,
            folder: Folder::from_row(row)?,
            pinned_model: row.get("pinned_model")?,
            memory_off: row.get("memory_off")?,
            cloud: row.get("cloud")?,
            created_ms: row.get("created_ms")?,
            updated_ms: row.get("updated_ms")?,
        })
    }
}

impl Message {
    /// Reads a row selected with `MESSAGE_COLUMNS`.
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Message> {
        Ok(Message {
            id: MessageId(row.get("id")?),
            session: SessionId(row.get("session_id")?),
            role: row.get("role")?,
            content: row.get("content")?,
            model: row.get("model")?,
            engine: row.get("engine")?,
            state: row.get("state")?,
            problem: row.get("problem")?,
            notes: notes::NotesUsed::from_row(row)?,
            remembered: notes::Remembered::from_row(row)?,
            cloud: row.get("cloud")?,
            other_folder: row.get("other_folder")?,
            created_ms: row.get("created_ms")?,
        })
    }
}

/// A value in the file that this Rook cannot read.
fn unreadable(index: usize, column: &str, detail: String) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        index,
        rusqlite::types::Type::Text,
        format!("{column}: {detail}").into(),
    )
}

/// An open store. Writes take `&mut self`; share it behind a `Mutex`.
pub struct Store {
    conn: Connection,
    path: PathBuf,
}

const MESSAGE_COLUMNS: &str = "id, session_id, role, content, model, engine, state, problem, \
     notes, notes_left_out, memory_note, memory_refused, cloud, other_folder, created_ms";

const SESSION_COLUMNS: &str =
    "id, title, folder_kind, folder_path, pinned_model, memory_off, cloud, created_ms, updated_ms";

/// The settings row that holds the model chosen for all chats (#60).
const CHOSEN_MODEL: &str = "chosen_model";
/// The settings row with the models of the last job, as JSON.
const TEAM_MODELS: &str = "team_models";
/// The settings row with the other machine the owner chose, as JSON.
const MACHINE: &str = "machine";

/// The settings row that holds the owner's words for a role.
fn words_key(role: team::Role) -> String {
    format!("role_words.{}", role.key())
}

impl Store {
    /// The store's place for this user: `$XDG_DATA_HOME/rook/rook.db`, or
    /// `~/.local/share/rook/rook.db`.
    pub fn default_path() -> Result<PathBuf, StoreError> {
        let data_home = file::data_home(|name| std::env::var_os(name))?;
        Ok(data_home.join(file::DIR_NAME).join(file::FILE_NAME))
    }

    /// Opens the store at its default place, creating it if needed.
    pub fn open_default() -> Result<Store, StoreError> {
        Store::open(&Store::default_path()?)
    }

    /// Opens or creates the store at `path`, makes it private and brings its
    /// schema up to date. A damaged store, or one from a newer Rook, is
    /// refused and left exactly as it was.
    pub fn open(path: &Path) -> Result<Store, StoreError> {
        Store::open_with(path, schema::MIGRATIONS)
    }

    fn open_with(path: &Path, migrations: &[&str]) -> Result<Store, StoreError> {
        // SQLite's no-follow refuses a link anywhere in the path, so it gets
        // the folder's real path; the file itself is still never a link.
        let path = &file::prepare(path)?;
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_NOFOLLOW
            | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let mut conn = Connection::open_with_flags(path, flags)?;
        // secure_delete overwrites a deleted conversation's text in the file;
        // temp_store keeps SQLite's scratch data out of /tmp; trusted_schema
        // and cell_size_check refuse tricks and damage in the file itself.
        // synchronous EXTRA also saves the journal's removal: without it a
        // power cut can undo the record of a change that reached the disk.
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA synchronous = EXTRA;
             PRAGMA secure_delete = ON;
             PRAGMA temp_store = MEMORY;
             PRAGMA trusted_schema = OFF;
             PRAGMA cell_size_check = ON;",
        )?;
        check_integrity(&conn)?;
        schema::migrate(&mut conn, migrations)?;
        Ok(Store {
            conn,
            path: path.to_path_buf(),
        })
    }

    /// The database's real path, with any linked folders resolved.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn schema_version(&self) -> Result<u32, StoreError> {
        schema::version(&self.conn)
    }

    /// Starts a session bound to `folder`. The folder need not exist.
    pub fn create_session(
        &mut self,
        folder: &Folder,
        title: &str,
    ) -> Result<SessionId, StoreError> {
        folder.check()?;
        let now = now_ms();
        self.conn.execute(
            "INSERT INTO sessions (title, folder_kind, folder_path, created_ms, updated_ms)
             VALUES (?1, ?2, ?3, ?4, ?4)",
            params![
                title,
                folder.kind(),
                folder.path().as_os_str().as_bytes(),
                now
            ],
        )?;
        Ok(SessionId(self.conn.last_insert_rowid()))
    }

    /// The newest session bound to `folder` that nothing was done with: it has no
    /// title, messages, pinned model or memory switched off, isn't a cloud chat
    /// and isn't one of `except`. Marks it as just used, as if it had been
    /// created now.
    pub fn take_unused(
        &mut self,
        folder: &Folder,
        except: &[SessionId],
    ) -> Result<Option<SessionId>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id FROM sessions
             WHERE folder_kind = ?1 AND folder_path = ?2 AND title = '' AND pinned_model IS NULL
                 AND memory_off = 0 AND cloud = 0 AND NOT EXISTS (SELECT 1 FROM messages WHERE messages.session_id = sessions.id)
             ORDER BY id DESC",
        )?;
        let path = folder.path().as_os_str().as_bytes();
        let ids = statement
            .query_map(params![folder.kind(), path], |row| {
                row.get(0).map(SessionId)
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let Some(id) = ids.into_iter().find(|id| !except.contains(id)) else {
            return Ok(None);
        };
        self.conn.execute(
            "UPDATE sessions SET updated_ms = ?2 WHERE id = ?1",
            params![id.0, now_ms()],
        )?;
        Ok(Some(id))
    }

    /// One session, or none if it does not exist.
    pub fn session(&self, id: SessionId) -> Result<Option<Session>, StoreError> {
        let sql = format!("SELECT {SESSION_COLUMNS} FROM sessions WHERE id = ?1");
        let row = self
            .conn
            .query_row(&sql, [id.0], Session::from_row)
            .optional()?;
        Ok(row)
    }

    /// Every session, the most recently used first.
    pub fn sessions(&self) -> Result<Vec<Session>, StoreError> {
        let sql =
            format!("SELECT {SESSION_COLUMNS} FROM sessions ORDER BY updated_ms DESC, id DESC");
        let mut statement = self.conn.prepare(&sql)?;
        let rows = statement.query_map([], Session::from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every session as `sessions` has them, each with the start of the owner's
    /// first message: at most `limit` characters, or none if there is none.
    pub fn sessions_with_questions(
        &self,
        limit: u32,
    ) -> Result<Vec<(Session, Option<String>)>, StoreError> {
        let sql = format!(
            "SELECT {SESSION_COLUMNS},
                 (SELECT substr(messages.content, 1, ?1) FROM messages
                  WHERE messages.session_id = sessions.id AND messages.role = 'user'
                  ORDER BY messages.id LIMIT 1) AS question
             FROM sessions ORDER BY updated_ms DESC, id DESC"
        );
        let mut statement = self.conn.prepare(&sql)?;
        let rows = statement.query_map([limit], |row| {
            Ok((Session::from_row(row)?, row.get("question")?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Binds a project session to the project folder `to`, if it is still bound
    /// to `from`. Returns false and changes nothing if it isn't, if it is a Home
    /// session, or if there is no such session. It never changes the kind, so no
    /// relink can turn a project session into a Home session. What was said so
    /// far is marked as of another folder (#253).
    pub fn relink(&mut self, id: SessionId, from: &Path, to: &Path) -> Result<bool, StoreError> {
        Folder::Project(to.to_path_buf()).check()?;
        let tx = self.conn.transaction()?;
        let changed = tx.execute(
            "UPDATE sessions SET folder_path = ?3
             WHERE id = ?1 AND folder_kind = 'project' AND folder_path = ?2",
            params![id.0, from.as_os_str().as_bytes(), to.as_os_str().as_bytes()],
        )?;
        if changed > 0 {
            let sql = "UPDATE messages SET other_folder = 1 WHERE session_id = ?1";
            tx.execute(sql, [id.0])?;
        }
        tx.commit()?;
        Ok(changed > 0)
    }

    /// Deletes a session and all its messages. Returns false if there was
    /// no such session.
    pub fn delete_session(&mut self, id: SessionId) -> Result<bool, StoreError> {
        let deleted = self
            .conn
            .execute("DELETE FROM sessions WHERE id = ?1", [id.0])?;
        Ok(deleted > 0)
    }

    /// Pins a model to a session, or unpins it with `None`. Returns false if
    /// there was no such session.
    pub fn pin_model(&mut self, id: SessionId, model: Option<&str>) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE sessions SET pinned_model = ?2 WHERE id = ?1",
            params![id.0, model],
        )?;
        Ok(changed > 0)
    }

    /// Turns memory off for a session, or on again. Returns false if there was
    /// no such session.
    pub fn set_memory_off(&mut self, id: SessionId, off: bool) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE sessions SET memory_off = ?2 WHERE id = ?1",
            params![id.0, off],
        )?;
        Ok(changed > 0)
    }

    /// Gives a session a name of its own, or with "" takes it away again. It
    /// doesn't count as use. Returns false if there was no such session.
    pub fn rename(&mut self, id: SessionId, title: &str) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE sessions SET title = ?2 WHERE id = ?1",
            params![id.0, title],
        )?;
        Ok(changed > 0)
    }

    /// The model the owner chose for every chat (#60), if any.
    pub fn chosen_model(&self) -> Result<Option<String>, StoreError> {
        self.setting(CHOSEN_MODEL)
    }

    /// Saves the model chosen for every chat, or clears it with `None`. A
    /// chat's own pin stays and still wins for that chat.
    pub fn set_chosen_model(&mut self, model: Option<&str>) -> Result<(), StoreError> {
        self.set_setting(CHOSEN_MODEL, model)
    }

    /// Which models did the last job, as it was saved.
    pub fn team_models(&self) -> Result<Option<String>, StoreError> {
        self.setting(TEAM_MODELS)
    }

    pub fn set_team_models(&mut self, models: &str) -> Result<(), StoreError> {
        self.set_setting(TEAM_MODELS, Some(models))
    }

    /// The other machine the owner chose, as it was saved.
    pub fn machine(&self) -> Result<Option<String>, StoreError> {
        self.setting(MACHINE)
    }

    pub fn set_machine(&mut self, machine: Option<&str>) -> Result<(), StoreError> {
        self.set_setting(MACHINE, machine)
    }

    /// The owner's own words for a role, if they wrote any.
    pub fn role_words(&self, role: team::Role) -> Result<Option<String>, StoreError> {
        self.setting(&words_key(role))
    }

    /// Saves the owner's words for a role, or goes back to Rook's with `None`.
    pub fn set_role_words(
        &mut self,
        role: team::Role,
        words: Option<&str>,
    ) -> Result<(), StoreError> {
        self.set_setting(&words_key(role), words)
    }

    fn setting(&self, key: &str) -> Result<Option<String>, StoreError> {
        let sql = "SELECT value FROM settings WHERE key = ?1";
        let found = self.conn.query_row(sql, [key], |row| row.get(0));
        Ok(found.optional()?)
    }

    fn set_setting(&mut self, key: &str, value: Option<&str>) -> Result<(), StoreError> {
        match value {
            Some(value) => self.conn.execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
                params![key, value],
            )?,
            None => self
                .conn
                .execute("DELETE FROM settings WHERE key = ?1", [key])?,
        };
        Ok(())
    }

    /// Adds a message to the end of a session and marks the session as just
    /// used.
    pub fn add_message(
        &mut self,
        id: SessionId,
        role: Role,
        content: &str,
        model: Option<&str>,
    ) -> Result<MessageId, StoreError> {
        let tx = self.conn.transaction()?;
        let message = insert_message(&tx, id, role, content, model, Progress::Complete)?;
        tx.commit()?;
        Ok(message.id)
    }

    /// Adds the owner's `question`, if there is one, and an unfinished empty
    /// answer after it: both or neither. Marks the session as just used.
    pub fn begin_answer(
        &mut self,
        id: SessionId,
        question: Option<&str>,
    ) -> Result<(Option<Message>, Message), StoreError> {
        let tx = self.conn.transaction()?;
        let question = question
            .map(|text| insert_message(&tx, id, Role::User, text, None, Progress::Complete))
            .transpose()?;
        let answer = insert_message(&tx, id, Role::Assistant, "", None, Progress::Unfinished)?;
        tx.commit()?;
        Ok((question, answer))
    }

    /// Saves how far an unfinished answer is. One that has ended is never
    /// changed. Returns false for that, or if it no longer exists.
    pub fn save_answer(&mut self, id: MessageId, answer: &Answer<'_>) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE messages SET content = ?2, state = ?3, engine = ?4, model = ?5, problem = ?6
             WHERE id = ?1 AND state = 'unfinished'",
            params![
                id.0,
                answer.content,
                answer.state.as_str(),
                answer.engine,
                answer.model,
                answer.problem
            ],
        )?;
        Ok(changed > 0)
    }

    /// Counts a session's messages and the notes saved from it. Both are 0 for
    /// one that does not exist.
    pub fn holds(&self, id: SessionId) -> Result<Holds, StoreError> {
        let sql = "SELECT (SELECT COUNT(*) FROM messages WHERE session_id = ?1) AS messages,
             (SELECT COUNT(*) FROM notes WHERE session_id = ?1) AS notes,
             (SELECT COUNT(old_bytes) FROM changes WHERE session_id = ?1) AS old_versions";
        let holds = self.conn.query_row(sql, [id.0], |row| {
            Ok(Holds {
                messages: row.get("messages")?,
                notes: row.get("notes")?,
                old_versions: row.get("old_versions")?,
            })
        })?;
        Ok(holds)
    }

    /// A session's messages, oldest first.
    pub fn messages(&self, id: SessionId) -> Result<Vec<Message>, StoreError> {
        let sql =
            format!("SELECT {MESSAGE_COLUMNS} FROM messages WHERE session_id = ?1 ORDER BY id");
        let mut statement = self.conn.prepare(&sql)?;
        let rows = statement.query_map([id.0], Message::from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

/// SQLite's own quick check of the whole file.
fn check_integrity(conn: &Connection) -> Result<(), StoreError> {
    let answer: String = conn.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    if answer == "ok" {
        return Ok(());
    }
    Err(StoreError::Damaged(answer))
}

/// Adds a message to the end of a session and marks the session as just used.
fn insert_message(
    conn: &Connection,
    id: SessionId,
    role: Role,
    content: &str,
    model: Option<&str>,
    state: Progress,
) -> Result<Message, StoreError> {
    let now = now_ms();
    let cloud: bool = conn
        .query_row(
            "UPDATE sessions SET updated_ms = ?2 WHERE id = ?1 RETURNING cloud",
            params![id.0, now],
            |row| row.get(0),
        )
        .optional()?
        .ok_or(StoreError::NoSuchSession(id))?;
    conn.execute(
        "INSERT INTO messages (session_id, role, content, model, state, cloud, created_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            id.0,
            role.as_str(),
            content,
            model,
            state.as_str(),
            cloud,
            now
        ],
    )?;
    Ok(Message {
        id: MessageId(conn.last_insert_rowid()),
        session: id,
        role,
        content: content.to_string(),
        model: model.map(str::to_string),
        engine: None,
        state,
        problem: None,
        notes: notes::NotesUsed::default(),
        remembered: None,
        cloud,
        other_folder: false,
        created_ms: now,
    })
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}
