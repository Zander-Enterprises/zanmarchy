//! Deletes the folder of an OpenCode launch, with the chat copies in it, once
//! nothing uses it. Only a folder that Rook made and marked is touched. All of
//! it works from opened folders and follows no link, so nothing that is swapped
//! or planted meanwhile can lead it elsewhere. See "Folders" in
//! docs/rook-runtime.md.

use std::ffi::{CString, OsStr};
use std::fmt;
use std::fs::{self, File, OpenOptions, Permissions, TryLockError};
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::replacer::fd_path;
use crate::store::file;

/// The sign that Rook made a launch folder. It holds the folder's name, and
/// Rook keeps it locked while it may use the folder.
pub(super) const MARK: &str = "rook-launch";

/// How many files and folders one cleanup deletes at most. The next one goes on.
pub(super) const MAX_ENTRIES: usize = 100_000;
const MAX_DEPTH: usize = 64;
/// How many launch folders one cleanup looks at.
const MAX_FOLDERS: usize = 10_000;

/// The longest a cleanup waits for a folder that seems in use. A program that
/// is just being started holds copies of Rook's open files, the locked mark
/// too, until it runs: milliseconds, far longer on a busy PC. A second covers
/// that and is short beside a start of OpenCode. What really uses the folder
/// stays, however long Rook waits.
pub(super) const WAIT: Duration = Duration::from_secs(1);
const TICK: Duration = Duration::from_millis(50);

/// Why a folder was left. It never names a file, since a name could hold words
/// of a chat.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Kept {
    /// Nothing shows that Rook made it.
    NotRooks,
    InUse,
    Failed(String),
}

impl fmt::Display for Kept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Kept::NotRooks => write!(f, "it doesn't look like Rook's any more"),
            Kept::InUse => write!(f, "a program may still use it"),
            Kept::Failed(why) => write!(f, "{why}"),
        }
    }
}

impl From<io::Error> for Kept {
    fn from(error: io::Error) -> Kept {
        match error.raw_os_error() {
            // Missing, a link, no folder, or on another file system.
            Some(libc::ENOENT | libc::ELOOP | libc::ENOTDIR | libc::EXDEV) => Kept::NotRooks,
            _ => Kept::Failed(error.to_string()),
        }
    }
}

/// Marks the new launch folder `root` as Rook's. It is in use until the answer
/// is dropped. The mark gets its name only once it is locked, so another Rook
/// never finds it free.
pub(super) fn mark(root: &Path, name: &str) -> io::Result<File> {
    let new = root.join("rook-launch.new");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(file::FILE_MODE)
        .open(&new)?;
    file.write_all(name.as_bytes())?;
    file.lock()?;
    fs::rename(&new, root.join(MARK))?;
    Ok(file)
}

/// Deletes what earlier launches left in `all`, for example after a crash.
/// Returns what failed, in words for the owner.
pub(super) fn sweep(all: &Path) -> Vec<String> {
    let dir = match open_all(all) {
        Ok(dir) => dir,
        Err(e) if e.kind() == ErrorKind::NotFound => return Vec::new(),
        Err(e) => return vec![e.to_string()],
    };
    let entries = match fs::read_dir(fd_path(&dir)) {
        Ok(entries) => entries,
        Err(e) => return vec![e.to_string()],
    };
    let mut left = MAX_ENTRIES;
    let mut failed = Vec::new();
    // One wait for all of them, so that many held folders don't add up.
    let until = Instant::now() + WAIT;
    for entry in entries.flatten().take(MAX_FOLDERS) {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if let Err(Kept::Failed(why)) = clear(&dir, name, &mut left, until) {
            failed.push(format!("{name}: {why}"));
        }
    }
    failed
}

/// Opens the folder that holds all launch folders. Not through a link, and
/// only if nobody else can change it.
pub(super) fn open_all(all: &Path) -> io::Result<File> {
    let dir = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(all)?;
    let meta = dir.metadata()?;
    if meta.uid() != file::uid() || meta.mode() & 0o022 != 0 {
        return Err(io::Error::other("others can change the folder around it"));
    }
    Ok(dir)
}

/// Deletes the launch folder `name` in `all`, and at most `left` files and
/// folders in it. The mark goes last, so a later cleanup can finish what this
/// one could not. A folder that seems in use is asked about again until
/// `until`, and at least once.
pub(super) fn clear(all: &File, name: &str, left: &mut usize, until: Instant) -> Result<(), Kept> {
    if !is_launch_name(name) {
        return Err(Kept::NotRooks);
    }
    let root = match open_in(all, OsStr::new(name), libc::O_DIRECTORY) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        root => root?,
    };
    let meta = root.metadata()?;
    if meta.uid() != file::uid() || meta.dev() != all.metadata()?.dev() {
        return Err(Kept::NotRooks);
    }
    // Without waiting, should it be a pipe.
    let mark = open_in(&root, OsStr::new(MARK), libc::O_NONBLOCK)?;
    let meta = mark.metadata()?;
    if !meta.is_file() || meta.uid() != file::uid() {
        return Err(Kept::NotRooks);
    }
    let mut says = Vec::new();
    (&mark).take(64).read_to_end(&mut says)?;
    if says != name.as_bytes() {
        return Err(Kept::NotRooks);
    }
    wait_until(until, || match mark.try_lock() {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(e)) => Err(e),
    })?;
    // A program that Rook is just starting holds copies of the folders opened
    // here too.
    wait_until(until, || is_used(name).map(|used| !used))?;
    let failed = |e: io::Error| Kept::Failed(e.to_string());
    empty(&root, Some(MARK), MAX_DEPTH, left).map_err(failed)?;
    unlink(&root, OsStr::new(MARK), 0).map_err(failed)?;
    unlink(all, OsStr::new(name), libc::AT_REMOVEDIR).map_err(failed)
}

/// Asks `is_free` again until it says yes or `until` has passed, and at least
/// once.
fn wait_until(until: Instant, mut is_free: impl FnMut() -> io::Result<bool>) -> Result<(), Kept> {
    let mut asks_again = true;
    while !is_free().map_err(|e| Kept::Failed(e.to_string()))? {
        if !asks_again {
            return Err(Kept::InUse);
        }
        std::thread::sleep(TICK);
        asks_again = Instant::now() < until;
    }
    Ok(())
}

/// The form of `random_hex::<16>()`.
fn is_launch_name(name: &str) -> bool {
    name.len() == 32 && name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whether another program has the launch folder `name` in its environment, as
/// its working folder or open. That finds an OpenCode that outlived its Rook,
/// and what it started. The name is random, so nothing else holds it. Programs
/// of other users, and those that hide themselves, can't be looked at.
fn is_used(name: &str) -> io::Result<bool> {
    let holds = |bytes: &[u8]| bytes.windows(name.len()).any(|w| w == name.as_bytes());
    let leads_there = |link: PathBuf| {
        let target = fs::read_link(link);
        target.is_ok_and(|target| holds(target.as_os_str().as_bytes()))
    };
    let rook = std::process::id();
    for entry in fs::read_dir("/proc")? {
        let entry = entry?;
        let pid = entry.file_name().to_str().and_then(|n| n.parse().ok());
        if pid.is_none_or(|pid: u32| pid == rook) {
            continue;
        }
        let dir = entry.path();
        if fs::read(dir.join("environ")).is_ok_and(|env| holds(&env))
            || leads_there(dir.join("cwd"))
        {
            return Ok(true);
        }
        let Ok(files) = fs::read_dir(dir.join("fd")) else {
            continue;
        };
        if files.flatten().any(|file| leads_there(file.path())) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Deletes what is in `dir`, except `keep`. It goes on past what can't be
/// deleted, and returns the first error at the end.
fn empty(dir: &File, keep: Option<&str>, depth: usize, left: &mut usize) -> io::Result<()> {
    if depth == 0 {
        return Err(io::Error::other("its folders are nested too deep"));
    }
    let meta = dir.metadata()?;
    // Rook makes the config folder read-only.
    if meta.mode() & 0o700 != 0o700 {
        dir.set_permissions(Permissions::from_mode(file::DIR_MODE))?;
    }
    let mut done = Ok(());
    for entry in fs::read_dir(fd_path(dir))? {
        let name = entry?.file_name();
        if keep.is_some_and(|keep| name == keep) {
            continue;
        }
        if *left == 0 {
            return done.and(Err(io::Error::other(
                "it holds more than Rook deletes at once",
            )));
        }
        *left -= 1;
        done = done.and(delete(dir, &name, meta.dev(), depth, left));
    }
    done
}

/// Deletes `name` in `dir`, which is on the file system `dev`, with all that is
/// in it. A link goes as a link.
fn delete(dir: &File, name: &OsStr, dev: u64, depth: usize, left: &mut usize) -> io::Result<()> {
    match unlink(dir, name, 0) {
        // A real folder: a link to one was just deleted.
        Err(e) if e.raw_os_error() == Some(libc::EISDIR) => {}
        done => return done,
    }
    let inner = open_in(dir, name, libc::O_DIRECTORY)?;
    if inner.metadata()?.dev() != dev {
        return Err(io::Error::from_raw_os_error(libc::EXDEV));
    }
    empty(&inner, None, depth - 1, left)?;
    unlink(dir, name, libc::AT_REMOVEDIR)
}

/// Opens `name` in `dir` to read it. The kernel refuses a link, a way out of
/// `dir` and another mount.
fn open_in(dir: &File, name: &OsStr, flags: libc::c_int) -> io::Result<File> {
    let name = CString::new(name.as_bytes())?;
    // SAFETY: open_how holds only integers, for which zero is valid.
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = (libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW | flags) as u64;
    how.resolve = libc::RESOLVE_BENEATH | libc::RESOLVE_NO_SYMLINKS | libc::RESOLVE_NO_XDEV;
    // SAFETY: dir is open, name and how outlive the call, and the size is
    // how's own.
    let fd = unsafe {
        libc::syscall(
            libc::SYS_openat2,
            dir.as_raw_fd(),
            name.as_ptr(),
            &raw const how,
            size_of::<libc::open_how>(),
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the kernel just gave Rook this descriptor, and nothing else owns it.
    Ok(unsafe { File::from_raw_fd(fd as i32) })
}

/// Deletes `name` in `dir`: a file or a link, or an empty folder with
/// `AT_REMOVEDIR`. It follows no link.
fn unlink(dir: &File, name: &OsStr, flags: libc::c_int) -> io::Result<()> {
    let name = CString::new(name.as_bytes())?;
    // SAFETY: dir is open, and name outlives the call.
    if unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), flags) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
