//! What fills the disk, for the Storage page. Only sizes leave: the page sends no
//! path, no name of a file or folder goes out, and no file is opened.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind};
use std::mem::MaybeUninit;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, TryLockError};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::drive::mount_id;

const MOST_ENTRIES: usize = 2_000_000;
const MOST_DEPTH: usize = 64;
const MOST_TIME: Duration = Duration::from_secs(30);
/// What `statfs` calls Btrfs.
const BTRFS: libc::__fsword_t = 0x9123_683E;

const NO_HOME: &str = "Rook does not know where your home folder is.";
const NOT_MEASURED: &str = "Rook could not measure this disk.";
const BUSY: &str = "A scan is already running. Try again in half a minute.";

/// One scan at a time: a second would only make both slower.
static SCANNING: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Models,
    Projects,
    Documents,
    Media,
    Downloads,
    Caches,
}

/// The folders of the home folder that are measured, and the part each counts
/// toward. Caches are last: they hold the most files, so a limit costs the rest
/// least. Projects come before Documents, which holds them.
const FOLDERS: [(&str, Kind); 8] = [
    (".ollama", Kind::Models),
    ("Videos", Kind::Media),
    ("Pictures", Kind::Media),
    ("Music", Kind::Media),
    ("Downloads", Kind::Downloads),
    ("Documents/Projects", Kind::Projects),
    ("Documents", Kind::Documents),
    (".cache", Kind::Caches),
];

/// The disk that holds the home folder, in bytes.
#[derive(Debug, Serialize)]
pub(crate) struct Usage {
    total: u64,
    used: u64,
    /// What can still be written, which leaves out what only root may use.
    free: u64,
    btrfs: bool,
    /// Only when a scan was asked for.
    scan: Option<Scan>,
}

#[derive(Debug, Serialize)]
struct Scan {
    parts: Vec<Part>,
    /// A limit on time, files or depth was reached.
    stopped: bool,
    /// Something was not read: no permission, a link, or another drive.
    unread: bool,
}

#[derive(Debug, Serialize)]
struct Part {
    kind: Kind,
    bytes: u64,
    /// Not all of it was read, so it takes this much or more.
    at_least: bool,
}

/// Used and free space, and with `scan` the measured folders too.
#[tauri::command]
pub(crate) async fn disk_usage(scan: bool) -> Result<Usage, String> {
    tauri::async_runtime::spawn_blocking(move || usage(std::env::var_os("HOME"), scan))
        .await
        .map_err(|_| "The scan stopped unexpectedly.".to_string())?
        .map_err(str::to_string)
}

fn usage(home: Option<OsString>, scan: bool) -> Result<Usage, &'static str> {
    let path = PathBuf::from(home.ok_or(NO_HOME)?);
    // A relative folder is wherever Rook was started, and "/" is no home.
    if !path.is_absolute() || path.parent().is_none() {
        return Err(NO_HOME);
    }
    // The home folder itself may be a link; nothing under it is followed.
    let home = File::open(path).map_err(|_| NOT_MEASURED)?;
    let mut usage = space(&statfs(&home).map_err(|_| NOT_MEASURED)?);
    if !scan {
        return Ok(usage);
    }
    let _one = match SCANNING.try_lock() {
        Ok(guard) => guard,
        // A scan that panicked left nothing behind that this one reads.
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => return Err(BUSY),
    };
    usage.scan = Some(measure(&home, MOST_ENTRIES, MOST_TIME).map_err(|_| NOT_MEASURED)?);
    Ok(usage)
}

fn statfs(folder: &File) -> io::Result<libc::statfs> {
    let mut stats = MaybeUninit::<libc::statfs>::zeroed();
    // SAFETY: `folder` owns the descriptor, and `stats` has room for the answer.
    if unsafe { libc::fstatfs(folder.as_raw_fd(), stats.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: it is plain numbers, zeroed before the kernel filled it in.
    Ok(unsafe { stats.assume_init() })
}

fn space(stats: &libc::statfs) -> Usage {
    let unit = u64::try_from(stats.f_frsize).unwrap_or(0);
    let total = stats.f_blocks.saturating_mul(unit);
    Usage {
        total,
        used: total.saturating_sub(stats.f_bfree.saturating_mul(unit)),
        free: stats.f_bavail.saturating_mul(unit),
        btrfs: stats.f_type == BTRFS,
        scan: None,
    }
}

/// Opens a folder, and fails on a link or anything else that is not a folder.
fn directory(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
}

/// The open folder's own path: what is read through it is in that folder, even
/// when its name has changed since.
fn handle(folder: &File) -> PathBuf {
    format!("/proc/self/fd/{}", folder.as_raw_fd()).into()
}

/// `directory` for each step of `under`, so that no step is a link.
fn open_under(home: &File, under: &str) -> io::Result<File> {
    let mut steps = under.split('/');
    let first = steps.next().unwrap_or_default();
    let mut folder = directory(&handle(home).join(first))?;
    for step in steps {
        folder = directory(&handle(&folder).join(step))?;
    }
    Ok(folder)
}

fn measure(home: &File, entries: usize, time: Duration) -> io::Result<Scan> {
    let mut walk = Walk {
        mount: mount_id(&handle(home))?,
        left: entries,
        until: Instant::now() + time,
        counted: HashSet::new(),
        stopped: false,
        unread: false,
    };
    let mut scan = Scan {
        parts: Vec::new(),
        stopped: false,
        unread: false,
    };
    for (under, kind) in FOLDERS {
        let Some(bytes) = walk.folder(home, under) else {
            continue;
        };
        let at_least = walk.stopped || walk.unread;
        scan.stopped |= std::mem::take(&mut walk.stopped);
        scan.unread |= std::mem::take(&mut walk.unread);
        match scan.parts.iter_mut().find(|part| part.kind == kind) {
            Some(part) => {
                part.bytes = part.bytes.saturating_add(bytes);
                part.at_least |= at_least;
            }
            None => scan.parts.push(Part {
                kind,
                bytes,
                at_least,
            }),
        }
    }
    Ok(scan)
}

struct Walk {
    mount: u64,
    /// How many more entries may be looked at.
    left: usize,
    until: Instant,
    /// The measured folders and the files with several names, so each counts once.
    counted: HashSet<(u64, u64)>,
    stopped: bool,
    unread: bool,
}

impl Walk {
    /// The bytes of one of `FOLDERS`; `None` if there is none.
    fn folder(&mut self, home: &File, under: &str) -> Option<u64> {
        let folder = match open_under(home, under) {
            Ok(folder) => folder,
            Err(error) if error.kind() == ErrorKind::NotFound => return None,
            Err(_) => {
                self.unread = true;
                return Some(0);
            }
        };
        let Ok(about) = folder.metadata() else {
            self.unread = true;
            return Some(0);
        };
        let bytes = self.size(&folder, 0);
        self.counted.insert((about.dev(), about.ino()));
        Some(bytes)
    }

    /// The bytes on disk of the files under `folder`.
    fn size(&mut self, folder: &File, depth: usize) -> u64 {
        if depth >= MOST_DEPTH {
            self.stopped = true;
            return 0;
        }
        let path = handle(folder);
        if mount_id(&path).ok() != Some(self.mount) {
            self.unread = true;
            return 0;
        }
        let entries = match fs::read_dir(path) {
            Ok(entries) => entries,
            Err(error) => {
                self.failed(&error);
                return 0;
            }
        };
        let mut bytes = 0_u64;
        for entry in entries {
            if self.left == 0 || Instant::now() >= self.until {
                self.stopped = true;
                break;
            }
            self.left -= 1;
            match entry.and_then(|entry| self.entry(&entry.path(), depth)) {
                Ok(size) => bytes = bytes.saturating_add(size),
                Err(error) => self.failed(&error),
            }
        }
        bytes
    }

    /// What has gone since it was listed takes no space; the rest is a gap.
    fn failed(&mut self, error: &io::Error) {
        if error.kind() != ErrorKind::NotFound {
            self.unread = true;
        }
    }

    fn entry(&mut self, path: &Path, depth: usize) -> io::Result<u64> {
        let about = path.symlink_metadata()?;
        let id = (about.dev(), about.ino());
        if about.is_dir() {
            if self.counted.contains(&id) {
                return Ok(0);
            }
            return Ok(self.size(&directory(path)?, depth + 1));
        }
        if about.nlink() > 1 && !self.counted.insert(id) {
            return Ok(0);
        }
        Ok(about.blocks().saturating_mul(512))
    }
}

#[cfg(test)]
mod tests;
