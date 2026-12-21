//! The store's one error type, so callers can tell a damaged or newer store
//! from a passing failure.

use std::fmt;
use std::path::PathBuf;

use rusqlite::ErrorCode;

use super::SessionId;

/// What went wrong opening or using the store. Rook shows it to the owner;
/// none of these change or remove the file.
#[derive(Debug)]
pub enum StoreError {
    /// Neither `$XDG_DATA_HOME` nor `$HOME` is an absolute path.
    NoDataFolder,
    /// A link, something other than a plain file or folder, or one owned by
    /// another user, where the store or its folder should be.
    NotPrivate(PathBuf),
    /// The file is not a database, or SQLite found it damaged.
    Damaged(String),
    /// A newer Rook wrote this store.
    TooNew { found: u32, known: u32 },
    /// A migration failed and was rolled back.
    Migration {
        version: u32,
        source: rusqlite::Error,
    },
    /// A session's folder is not a plain absolute path.
    BadFolder(PathBuf),
    /// The session does not exist, or was deleted.
    NoSuchSession(SessionId),
    /// Reading or changing a file or folder failed.
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// Any other error from SQLite.
    Sqlite(rusqlite::Error),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::NoDataFolder => {
                write!(f, "neither XDG_DATA_HOME nor HOME is an absolute path")
            }
            StoreError::NotPrivate(path) => write!(
                f,
                "{} is a link, not a plain file or folder, or not the owner's; Rook left it alone",
                path.display()
            ),
            StoreError::Damaged(detail) => write!(
                f,
                "the conversation store is damaged ({detail}); Rook left the file as it was"
            ),
            StoreError::TooNew { found, known } => write!(
                f,
                "the conversation store is at version {found}, newer than this Rook knows ({known}); Rook left it as it was"
            ),
            StoreError::Migration { version, source } => write!(
                f,
                "updating the conversation store to version {version} failed and was undone: {source}"
            ),
            StoreError::BadFolder(path) => {
                write!(f, "{} is not a plain absolute folder path", path.display())
            }
            StoreError::NoSuchSession(id) => write!(f, "there is no session {}", id.0),
            StoreError::Io { path, source } => write!(f, "{}: {source}", path.display()),
            StoreError::Sqlite(source) => write!(f, "conversation store: {source}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> StoreError {
        // A value in the file this Rook cannot read counts as damage too.
        let damaged = matches!(error, rusqlite::Error::FromSqlConversionFailure(..))
            || matches!(
                error.sqlite_error_code(),
                Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt)
            );
        if damaged {
            return StoreError::Damaged(error.to_string());
        }
        StoreError::Sqlite(error)
    }
}
