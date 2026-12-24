//! Where the store lives, and how its files are kept private to the owner.

use std::ffi::OsString;
use std::fs::{self, DirBuilder, OpenOptions, Permissions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use super::StoreError;

/// The folder inside the data folder, shared with Rook's other data.
pub const DIR_NAME: &str = "rook";

/// The database file.
pub const FILE_NAME: &str = "rook.db";

/// Files SQLite may write next to the database. They hold the same private
/// text, so they get the same mode. SQLite gives a journal or write-ahead log
/// the mode of the database itself; Rook also fixes any left from before.
pub const SIDE_SUFFIXES: [&str; 3] = ["-journal", "-wal", "-shm"];

/// The mode of the database and its side files.
pub const FILE_MODE: u32 = 0o600;

/// The mode of the `rook` folder when Rook creates it.
pub const DIR_MODE: u32 = 0o700;

/// `$XDG_DATA_HOME`, or `$HOME/.local/share` when it is unset, empty or
/// relative (the XDG spec says to ignore a relative one). `var` reads one
/// environment variable, so tests never look at the real ones.
pub fn data_home(var: impl Fn(&str) -> Option<OsString>) -> Result<PathBuf, StoreError> {
    let absolute = |name: &str| var(name).map(PathBuf::from).filter(|p| p.is_absolute());
    if let Some(dir) = absolute("XDG_DATA_HOME") {
        return Ok(dir);
    }
    absolute("HOME")
        .map(|home| home.join(".local/share"))
        .ok_or(StoreError::NoDataFolder)
}

/// The database and every side file SQLite may write next to it. These are
/// the paths no engine may open (R6a's deny list). Pass the real path from
/// `Store::path`; R6a also denies the linked spelling.
pub fn private_files(db: &Path) -> Vec<PathBuf> {
    let mut files = vec![db.to_path_buf()];
    files.extend(side_files(db));
    files
}

/// The side files SQLite may write next to `db`, in `SIDE_SUFFIXES` order.
pub fn side_files(db: &Path) -> Vec<PathBuf> {
    SIDE_SUFFIXES
        .iter()
        .map(|suffix| {
            let mut name = db.as_os_str().to_owned();
            name.push(suffix);
            PathBuf::from(name)
        })
        .collect()
}

/// Makes the folder and the database file if they are missing, and leaves
/// the file and any side files at mode 0600 whatever the umask is. Refuses a
/// link, anything that is not a plain file, and a file or folder owned by
/// someone else, so the store never ends up somewhere it was not meant to be.
/// Changes nothing else: an existing file's contents, and an existing
/// folder's mode, are left as they were. Returns the database's real path:
/// the folder, or one above it, may be a link (into dotfiles, say).
pub fn prepare(db: &Path) -> Result<PathBuf, StoreError> {
    let not_private = || StoreError::NotPrivate(db.to_path_buf());
    let dir = db
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .ok_or_else(not_private)?;
    let name = db.file_name().ok_or_else(not_private)?;
    make_dir(dir)?;
    let db = fs::canonicalize(dir).map_err(io_error(dir))?.join(name);
    make_file(&db)?;
    for side in side_files(&db) {
        fix_side_file(&side)?;
    }
    Ok(db)
}

/// The name `replace` writes under before the text takes the file's place.
pub(crate) fn next_to(file: &Path) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(".new");
    PathBuf::from(name)
}

/// Replaces `real` whole, so a crash leaves the old file or the new one. The
/// new one is at `FILE_MODE` before any text is in it, and does not stay behind
/// when writing fails. The caller has checked the folder and the file.
pub(crate) fn replace(real: &Path, text: &[u8]) -> Result<(), StoreError> {
    let next = next_to(real);
    // A leftover from a save that was cut off.
    match fs::remove_file(&next) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(io_error(&next)(e)),
        _ => {}
    }
    let mut out = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(FILE_MODE)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&next)
        .map_err(io_error(&next))?;
    // The umask may have taken bits away, even the owner's own.
    out.set_permissions(Permissions::from_mode(FILE_MODE))
        .and_then(|()| out.write_all(text))
        .and_then(|()| out.sync_all())
        .map_err(io_error(&next))
        .and_then(|()| fs::rename(&next, real).map_err(io_error(real)))
        .inspect_err(|_| {
            // The first failure is the one to report.
            let _ = fs::remove_file(&next);
        })
}

pub(crate) fn uid() -> u32 {
    // SAFETY: geteuid takes nothing, cannot fail and touches no memory.
    unsafe { libc::geteuid() }
}

fn io_error(path: &Path) -> impl FnOnce(std::io::Error) -> StoreError + '_ {
    move |source| StoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// An existing folder (or a link to one, as some owners keep their data
/// elsewhere) must be the owner's and closed to writes by the group and other
/// users, who could otherwise swap the file; its mode is otherwise left
/// alone. A new one is made at 0700.
pub(crate) fn make_dir(dir: &Path) -> Result<(), StoreError> {
    match fs::metadata(dir) {
        Ok(meta) => {
            if meta.is_dir() && meta.uid() == uid() && meta.mode() & 0o022 == 0 {
                return Ok(());
            }
            return Err(StoreError::NotPrivate(dir.to_path_buf()));
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(io_error(dir)(e)),
    }
    if let Some(parent) = dir.parent() {
        fs::create_dir_all(parent).map_err(io_error(parent))?;
    }
    match DirBuilder::new().mode(DIR_MODE).create(dir) {
        Ok(()) => {}
        // Made by someone else in the meantime: check it as an existing one.
        Err(e) if e.kind() == ErrorKind::AlreadyExists => return make_dir(dir),
        Err(e) => return Err(io_error(dir)(e)),
    }
    // The umask may have taken bits away, even the owner's own.
    fs::set_permissions(dir, Permissions::from_mode(DIR_MODE)).map_err(io_error(dir))
}

/// Opens (or creates) the file without following a link, checks it, and sets
/// its mode on the open file, so the check and the change are about the same
/// file.
fn make_file(db: &Path) -> Result<(), StoreError> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .mode(FILE_MODE)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(db)
        .map_err(|e| match e.raw_os_error() {
            Some(libc::ELOOP) => StoreError::NotPrivate(db.to_path_buf()),
            _ => io_error(db)(e),
        })?;
    let meta = file.metadata().map_err(io_error(db))?;
    if !meta.is_file() || meta.uid() != uid() {
        return Err(StoreError::NotPrivate(db.to_path_buf()));
    }
    if meta.mode() & 0o7777 != FILE_MODE {
        file.set_permissions(Permissions::from_mode(FILE_MODE))
            .map_err(io_error(db))?;
    }
    Ok(())
}

/// A side file left by an earlier run (a hot journal SQLite still needs, for
/// example) is kept, never removed, and made private.
fn fix_side_file(side: &Path) -> Result<(), StoreError> {
    let meta = match fs::symlink_metadata(side) {
        Ok(meta) => meta,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(io_error(side)(e)),
    };
    if !meta.is_file() || meta.uid() != uid() {
        return Err(StoreError::NotPrivate(side.to_path_buf()));
    }
    if meta.mode() & 0o7777 != FILE_MODE {
        fs::set_permissions(side, Permissions::from_mode(FILE_MODE)).map_err(io_error(side))?;
    }
    Ok(())
}
