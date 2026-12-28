//! Changes one file in one step, or takes the change back: Rook's one way to
//! write over a file in the owner's working folder (docs/rook-git.md).

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{CString, OsStr, OsString, c_int};
use std::fs::{self, File, Metadata, Permissions};
use std::io::{self, ErrorKind, Read, Write};
use std::ops::Deref;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt, fchown};
use std::path::{Component, Path, PathBuf};
use std::ptr::null_mut;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use sha2::{Digest, Sha256};

use crate::change::SIZE_LIMIT;
use crate::policy::open_real_folder;
use crate::random::random_hex;

/// How the names of Rook's own files beside the owner's begin.
pub(crate) const PREFIX: &str = ".rook-write-";

/// How many random bytes a name of Rook's own ends in, written in hex.
const OWN_BYTES: usize = 8;

/// The names of Rook's own that this Rook is working with now.
static IN_USE: Mutex<BTreeSet<OsString>> = Mutex::new(BTreeSet::new());

/// The permissions of a new file that has not gone in yet: closed to others.
const WAITING: u32 = 0o600;

/// Why a change is taken back.
const TARGET_CHANGED: &str = "it changed in the last moment";
const FOLDER_MOVED: &str = "its folder was moved or replaced";

/// Why a change was not made, or not wholly.
pub(crate) struct Stopped {
    pub(crate) is_changed: bool,
    pub(crate) why: String,
}

/// A folder held open. Names are looked up in it, so a link put in its path
/// afterwards can't lead a write elsewhere.
pub(crate) struct Folder {
    handle: File,
    top: PathBuf,
    below: PathBuf,
    /// Its top was opened through no link: see `real`.
    is_real: bool,
}

impl Folder {
    /// The folder at `below` under `top`, reached through no link under `top`.
    pub(crate) fn open(top: &Path, below: &Path) -> io::Result<Folder> {
        Folder::top(top)?.down(below)
    }

    /// The folder at the real path `top`, through no link anywhere: for a path
    /// that was real when it was noted, so that a link put there since is
    /// refused, as `policy::open_judged` refuses it.
    pub(crate) fn real(top: &Path) -> io::Result<Folder> {
        let handle = open_real_folder(top)?;
        Ok(Folder {
            handle,
            top: top.into(),
            below: PathBuf::new(),
            is_real: true,
        })
    }

    /// The folder at `below` this one, through no link.
    pub(crate) fn down(self, below: &Path) -> io::Result<Folder> {
        below
            .components()
            .try_fold(self, |folder, part| folder.enter(part))
    }

    /// That folder, or the nearest one above it that is there.
    pub(crate) fn nearest(top: &Path, below: &Path) -> io::Result<Folder> {
        let mut folder = Folder::top(top)?;
        for part in below.components() {
            let Ok(next) = folder.enter(part) else {
                break;
            };
            folder = next;
        }
        Ok(folder)
    }

    /// As `nearest`, but only a missing folder ends the walk: whatever else is
    /// in the way, a link too, is an error.
    pub(crate) fn nearest_or_fail(top: &Path, below: &Path) -> io::Result<Folder> {
        Folder::top(top)?.down_while_there(below)
    }

    /// `nearest_or_fail` from this folder.
    pub(crate) fn down_while_there(mut self, below: &Path) -> io::Result<Folder> {
        for part in below.components() {
            match self.enter(part) {
                Ok(next) => self = next,
                Err(e) if e.kind() == ErrorKind::NotFound => break,
                Err(e) => return Err(e),
            }
        }
        Ok(self)
    }

    /// Holds what a name in this folder is, a link as itself, so that it can be
    /// asked about without looking the name up again.
    pub(crate) fn hold(&self, name: &OsStr) -> io::Result<File> {
        self.open_at(name, libc::O_PATH, 0)
    }

    /// That folder, making those that are missing and saving each on the disk.
    pub(crate) fn make(top: &Path, below: &Path) -> io::Result<Folder> {
        let top = Folder::top(top)?;
        below.components().try_fold(top, |folder, part| {
            folder.add_folder(part.as_os_str())?;
            folder.enter(part)
        })
    }

    /// The top may be behind a link: it is the folder the owner chose.
    fn top(path: &Path) -> io::Result<Folder> {
        let handle = File::options()
            .read(true)
            .custom_flags(libc::O_PATH | libc::O_DIRECTORY)
            .open(path)?;
        Ok(Folder {
            handle,
            top: path.into(),
            below: PathBuf::new(),
            is_real: false,
        })
    }

    fn enter(&self, part: Component<'_>) -> io::Result<Folder> {
        let Component::Normal(name) = part else {
            return Err(io::Error::other("the path leaves its folder"));
        };
        Ok(Folder {
            handle: self.open_at(name, libc::O_PATH | libc::O_DIRECTORY, 0)?,
            top: self.top.clone(),
            below: self.below.join(name),
            is_real: self.is_real,
        })
    }

    /// Where it is under its top.
    pub(crate) fn below(&self) -> &Path {
        &self.below
    }

    /// Its number on the drive, which stays with it when it is renamed.
    pub(crate) fn inode(&self) -> io::Result<u64> {
        Ok(self.handle.metadata()?.ino())
    }

    /// Leads to a name in this folder, wherever the folder is by now.
    pub(crate) fn path(&self, name: &OsStr) -> PathBuf {
        fd_path(&self.handle).join(name)
    }

    /// Where a name in this folder is now, for the owner to read.
    fn shown(&self, name: &OsStr) -> String {
        let folder =
            fs::read_link(fd_path(&self.handle)).unwrap_or_else(|_| self.top.join(&self.below));
        folder.join(name).display().to_string()
    }

    /// Whether its path still leads to the folder that is held.
    fn is_still_there(&self) -> bool {
        let held = self.handle.metadata();
        // Opened the same way as the first time.
        let top = match self.is_real {
            true => Folder::real(&self.top),
            false => Folder::top(&self.top),
        };
        let now = top.and_then(|top| top.down(&self.below));
        let there = now.and_then(|now| now.handle.metadata());
        matches!((held, there), (Ok(held), Ok(there)) if identity(&held) == identity(&there))
    }

    /// Opens a name in this folder, never what a link leads to.
    fn open_at(&self, name: &OsStr, flags: c_int, mode: u32) -> io::Result<File> {
        let name = c_string(name)?;
        let flags = flags | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        // SAFETY: the folder is open and the name outlives the call.
        let fd = unsafe { libc::openat(self.handle.as_raw_fd(), name.as_ptr(), flags, mode) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the kernel just gave Rook this descriptor, and nothing else owns it.
        Ok(unsafe { File::from_raw_fd(fd) })
    }

    /// Makes the folder `name` here if it is missing, and enters it. Says
    /// whether it was made now.
    pub(crate) fn make_one(&self, name: &OsStr) -> io::Result<(Folder, bool)> {
        let is_made = self.add_folder(name)?;
        Ok((self.enter(Component::Normal(name))?, is_made))
    }

    /// A folder that is there already is left as it is. False then.
    fn add_folder(&self, name: &OsStr) -> io::Result<bool> {
        self.add_folder_saved_by(name, || self.sync())
    }

    /// `add_folder`, which has `save` put a new folder's name on the disk.
    fn add_folder_saved_by(
        &self,
        name: &OsStr,
        save: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<bool> {
        let c_name = c_string(name)?;
        // SAFETY: the folder is open and the name outlives the call.
        match done(unsafe { libc::mkdirat(self.handle.as_raw_fd(), c_name.as_ptr(), 0o777) }) {
            // One that can't be saved is taken away: the caller never knew of it.
            Ok(()) => save().map(|()| true).inspect_err(|_| {
                let _ = self.remove_folder(name);
            }),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Removes an empty folder from this one. It follows no link.
    pub(crate) fn remove_folder(&self, name: &OsStr) -> io::Result<()> {
        fs::remove_dir(self.path(name))
    }

    /// The SHA-256 of the plain file at `name`, or None if nothing is there.
    pub(crate) fn hash(&self, name: &OsStr) -> io::Result<Option<[u8; 32]>> {
        let file = match self.open_at(name, libc::O_RDONLY | libc::O_NONBLOCK, 0) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            file => file?,
        };
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(io::Error::other("it is not a plain file"));
        }
        // Rook writes no file longer than a card shows, so more is never read.
        let limit = SIZE_LIMIT as u64;
        if meta.len() > limit {
            return Err(io::Error::other("it is longer than what Rook writes"));
        }
        pour(file.take(limit), &mut io::sink()).map(Some)
    }

    fn add_link(&self, name: &OsStr, target: &[u8]) -> io::Result<()> {
        let name = c_string(name)?;
        let target = CString::new(target)?;
        // SAFETY: the folder is open, and both texts outlive the call.
        done(unsafe { libc::symlinkat(target.as_ptr(), self.handle.as_raw_fd(), name.as_ptr()) })
    }

    /// Removes one file or link from this folder. It follows none.
    pub(crate) fn remove(&self, name: &OsStr) -> io::Result<()> {
        fs::remove_file(self.path(name))
    }

    /// Saves the names in the folder on the disk. A folder the owner may not
    /// read, or a drive that can't save one, is left to the system.
    fn sync(&self) -> io::Result<()> {
        let flags = libc::O_RDONLY | libc::O_DIRECTORY;
        let opened = match self.open_at(OsStr::new("."), flags, 0) {
            Ok(opened) => opened,
            Err(e) if e.kind() == ErrorKind::PermissionDenied => return Ok(()),
            Err(e) => return Err(e),
        };
        match opened.sync_all() {
            Err(e) if matches!(e.raw_os_error(), Some(libc::EINVAL | libc::EOPNOTSUPP)) => Ok(()),
            synced => synced,
        }
    }
}

/// Leads to the opened file or folder itself, wherever its path leads by now.
pub(crate) fn fd_path(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

/// A rename that never replaces anything: it swaps the two, or fails when the
/// new name is taken.
pub(crate) fn rename(
    from: &Folder,
    name: &OsStr,
    to: &Folder,
    new_name: &OsStr,
    how: libc::c_uint,
) -> io::Result<()> {
    let name = c_string(name)?;
    let new_name = c_string(new_name)?;
    // SAFETY: both folders are open, and both names outlive the call.
    let renamed = done(unsafe {
        libc::renameat2(
            from.handle.as_raw_fd(),
            name.as_ptr(),
            to.handle.as_raw_fd(),
            new_name.as_ptr(),
            how,
        )
    });
    renamed.map_err(|e| match e.raw_os_error() {
        Some(libc::EINVAL) => {
            io::Error::other("this drive can't replace a file safely, in one step")
        }
        _ => e,
    })
}

/// The permission bits of a new file.
#[derive(Clone, Copy)]
pub(crate) enum Mode {
    /// Exactly these.
    Exactly(u32),
    /// What the umask leaves of these, as for any new file.
    AsNew(u32),
}

/// A new file or link under a name of Rook's own, to put in a file's place.
pub(crate) struct New {
    name: OwnName,
    id: (u64, u64),
    holds: Holds,
}

/// What Rook wrote into it, and the permissions it is to have.
enum Holds {
    File { sha: [u8; 32], mode: Cell<u32> },
    Link(Vec<u8>),
}

impl New {
    /// A whole file, saved on the disk, or none.
    pub(crate) fn file(folder: &Folder, bytes: &[u8], mode: Mode) -> io::Result<New> {
        New::file_named(folder, own_name()?, bytes, mode)
    }

    /// The same under a name the caller got from `own_name`, so that it can be
    /// written down before the file exists.
    pub(crate) fn file_named(
        folder: &Folder,
        name: OwnName,
        bytes: &[u8],
        mode: Mode,
    ) -> io::Result<New> {
        // Its own permissions come only as it goes in: see `settle`.
        let first = match mode {
            Mode::Exactly(_) => WAITING,
            Mode::AsNew(bits) => bits,
        };
        let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL;
        let mut file = folder.open_at(&name, flags, first)?;
        let mut write = || {
            file.write_all(bytes)?;
            file.sync_all()?;
            file.metadata()
        };
        let meta = write().inspect_err(|_| {
            let _ = folder.remove(&name);
        })?;
        let holds = Holds::File {
            sha: Sha256::digest(bytes).into(),
            mode: Cell::new(match mode {
                Mode::Exactly(bits) => bits,
                Mode::AsNew(_) => meta.mode() & 0o7777,
            }),
        };
        Ok(New {
            name,
            id: identity(&meta),
            holds,
        })
    }

    pub(crate) fn link(folder: &Folder, target: &[u8]) -> io::Result<New> {
        let name = own_name()?;
        folder.add_link(&name, target)?;
        let meta = folder.path(&name).symlink_metadata()?;
        Ok(New {
            name,
            id: identity(&meta),
            holds: Holds::Link(target.into()),
        })
    }

    /// Gives a new file the group, access lists and other extended attributes
    /// of the old one, and says what it can't keep; the rest is kept. The file
    /// stays closed to others. An error stops the change.
    pub(crate) fn keep(&self, folder: &Folder, old: &Seen) -> io::Result<Option<String>> {
        let (Holds::File { .. }, Some(old)) = (&self.holds, &old.file) else {
            return Ok(None);
        };
        let file = folder.open_at(&self.name, libc::O_RDONLY | libc::O_NONBLOCK, 0)?;
        let meta = file.metadata()?;
        self.check_ours(&meta)?;
        // Most files have nothing to be given: then nothing is written again.
        let same = attributes(&file).is_ok_and(|has| old.attributes.as_ref() == Some(&has));
        if same && meta.gid() == old.group {
            return Ok(None);
        }
        // Writing an attribute takes the right to write.
        file.set_permissions(Permissions::from_mode(WAITING))?;
        let mut lost = Vec::new();
        let given = give(&file, old, &mut lost);
        // An access list opens the file to others: closed again, whatever
        // happened, so that it is also still known as Rook's waiting file.
        file.set_permissions(Permissions::from_mode(WAITING))?;
        given?;
        file.sync_all()?;
        let lost = lost.join(", its ");
        Ok((!lost.is_empty()).then(|| format!("Rook can't keep its {lost}")))
    }

    /// Gives the file its own permissions, only now that it goes in: before, its
    /// group and access list were not the old one's. Also proves that Rook's
    /// name still leads to the file Rook made, and that it holds what Rook wrote.
    fn settle(&self, folder: &Folder) -> io::Result<()> {
        // A link has neither: only which file it is can be looked at.
        let Holds::File { sha, mode } = &self.holds else {
            return self.check_ours(&folder.path(&self.name).symlink_metadata()?);
        };
        let file = folder.open_at(&self.name, libc::O_RDONLY | libc::O_NONBLOCK, 0)?;
        self.check_ours(&file.metadata()?)?;
        file.set_permissions(Permissions::from_mode(mode.get()))?;
        file.sync_all()?;
        // A drive may give other permissions than asked: those are looked for.
        mode.set(file.metadata()?.mode() & 0o7777);
        // Last, just before it goes in. The file was opened while it was
        // waiting, so this also reads one whose permissions now forbid it.
        if pour(file, &mut io::sink())? != *sha {
            return Err(io::Error::other(
                "Rook's new file was changed before it could go in",
            ));
        }
        Ok(())
    }

    fn check_ours(&self, meta: &Metadata) -> io::Result<()> {
        if identity(meta) == self.id {
            return Ok(());
        }
        Err(io::Error::other(
            "something else took the place of Rook's new file",
        ))
    }

    /// Removes it, unless something else has its name by now, or it no longer
    /// holds exactly what Rook wrote.
    pub(crate) fn remove(&self, folder: &Folder) {
        if self.is_at(folder, &self.name, false) {
            let _ = folder.remove(&self.name);
        }
    }

    /// Its number on the drive, which it keeps in the file's place.
    pub(crate) fn inode(&self) -> u64 {
        self.id.1
    }

    /// Whether `meta` is of the file Rook made.
    pub(crate) fn is_file(&self, meta: &Metadata) -> bool {
        identity(meta) == self.id
    }

    /// Whether something of another program stands at its waiting name, which
    /// the way back of a swap can bring there. For after `remove`.
    pub(crate) fn left_something(&self, folder: &Folder) -> bool {
        folder.path(&self.name).symlink_metadata().is_ok()
    }

    /// Whether `name` is the file Rook made and holds what Rook wrote. Once
    /// `settled`, it has its own permissions, and where they keep Rook from
    /// reading it the rest has to do. Before, it may still be waiting.
    fn is_at(&self, folder: &Folder, name: &OsStr, settled: bool) -> bool {
        self.as_made(folder, name, settled).unwrap_or(false)
    }

    /// The same, with an error where Rook could not look.
    fn as_made(&self, folder: &Folder, name: &OsStr, settled: bool) -> io::Result<bool> {
        let path = folder.path(name);
        let meta = match path.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
            meta => meta?,
        };
        if identity(&meta) != self.id {
            return Ok(false);
        }
        match &self.holds {
            Holds::Link(target) => Ok(path.read_link()?.as_os_str().as_bytes() == target),
            Holds::File { sha, mode } => {
                let bits = meta.mode() & 0o7777;
                if bits != mode.get() && (settled || bits != WAITING) {
                    return Ok(false);
                }
                let flags = libc::O_RDONLY | libc::O_NONBLOCK;
                let read = folder
                    .open_at(name, flags, 0)
                    .and_then(|file| pour(file, &mut io::sink()));
                match read {
                    Ok(now) => Ok(now == *sha),
                    Err(e) if settled && e.kind() == ErrorKind::PermissionDenied => Ok(true),
                    Err(e) => Err(e),
                }
            }
        }
    }
}

/// What a file is besides its content, which the caller checks. It must be the
/// same before and after a change.
#[derive(PartialEq, Eq)]
pub(crate) struct Seen {
    id: (u64, u64),
    /// How many names it has.
    names: u64,
    /// None for anything but a plain file.
    file: Option<Extras>,
}

#[derive(PartialEq, Eq)]
struct Extras {
    group: u32,
    /// None when they could not be listed.
    attributes: Option<Attributes>,
}

/// Each value is None when it could not be read.
type Attributes = BTreeMap<CString, Option<Vec<u8>>>;

fn see(folder: &Folder, name: &OsStr) -> io::Result<Seen> {
    let meta = folder.path(name).symlink_metadata()?;
    let extras = || -> io::Result<Extras> {
        let flags = libc::O_RDONLY | libc::O_NONBLOCK;
        let opened = folder.open_at(name, flags, 0);
        Ok(Extras {
            group: meta.gid(),
            attributes: if_readable(opened.and_then(|file| attributes(&file)))?,
        })
    };
    Ok(Seen {
        id: identity(&meta),
        names: meta.nlink(),
        file: meta.is_file().then(extras).transpose()?,
    })
}

/// None for what Rook may not read. A failing drive is not that: it stays an
/// error.
fn if_readable<T>(read: io::Result<T>) -> io::Result<Option<T>> {
    match read {
        Ok(found) => Ok(Some(found)),
        Err(e) if e.raw_os_error() == Some(libc::EIO) => Err(e),
        Err(_) => Ok(None),
    }
}

/// The extended attributes of a file, access lists among them.
fn attributes(file: &File) -> io::Result<Attributes> {
    let fd = file.as_raw_fd();
    // SAFETY: `sized` gives a buffer of `size` bytes, or none and a size of zero.
    let listed = sized(|room, size| unsafe { libc::flistxattr(fd, room.cast(), size) });
    let names = match listed {
        Err(e) if e.raw_os_error() == Some(libc::EOPNOTSUPP) => return Ok(Attributes::new()),
        listed => listed?,
    };
    let names = names.split(|&b| b == 0).filter(|name| !name.is_empty());
    names
        .map(|name| {
            let name = CString::new(name)?;
            // SAFETY: the name ends in a NUL, and the buffer is as for the list.
            let value = sized(|room, size| unsafe {
                libc::fgetxattr(fd, name.as_ptr(), room.cast(), size)
            });
            Ok((name, if_readable(value)?))
        })
        .collect()
}

/// Asks for the length, then for the bytes.
fn sized(call: impl Fn(*mut u8, usize) -> isize) -> io::Result<Vec<u8>> {
    let length = |answer: isize| usize::try_from(answer).map_err(|_| io::Error::last_os_error());
    let mut bytes = vec![0; length(call(null_mut(), 0))?];
    let filled = length(call(bytes.as_mut_ptr(), bytes.len()))?;
    bytes.truncate(filled);
    Ok(bytes)
}

/// Makes the new file's group and attributes those of the old one, also removing
/// those that its folder gave it, and names each that it can't.
fn give(file: &File, old: &Extras, lost: &mut Vec<String>) -> io::Result<()> {
    // The group first: an access list speaks of the owning group.
    if file.metadata()?.gid() != old.group {
        let changed = fchown(file, None, Some(old.group));
        or_lost(changed, "group".into(), lost)?;
    }
    let unread = "extended attributes, which Rook can't read";
    let Some(old) = &old.attributes else {
        lost.push(unread.into());
        return Ok(());
    };
    let now = match attributes(file) {
        Ok(now) => now,
        Err(e) => return or_lost(Err(e), unread.into(), lost),
    };
    let fd = file.as_raw_fd();
    let shown = |name: &CString| format!("attribute {}", name.to_string_lossy());
    for name in now.keys().filter(|name| !old.contains_key(*name)) {
        // SAFETY: the name ends in a NUL and outlives the call.
        let removed = done(unsafe { libc::fremovexattr(fd, name.as_ptr()) });
        or_lost(removed, shown(name), lost)?;
    }
    // The access list last: it can take away the right to write the others.
    let mut old: Vec<_> = old.iter().collect();
    old.sort_by_key(|(name, _)| name.as_bytes() == b"system.posix_acl_access");
    for (name, value) in old {
        let Some(value) = value else {
            lost.push(shown(name));
            continue;
        };
        // One that the system gave it already may not be set again.
        if now.get(name).and_then(Option::as_ref) == Some(value) {
            continue;
        }
        // SAFETY: the name ends in a NUL, and the value is as long as said.
        let set = done(unsafe {
            libc::fsetxattr(fd, name.as_ptr(), value.as_ptr().cast(), value.len(), 0)
        });
        or_lost(set, shown(name), lost)?;
    }
    Ok(())
}

/// Counts what can't be given as lost. A full or failing drive is not that: it
/// stays an error.
fn or_lost(given: io::Result<()>, what: String, lost: &mut Vec<String>) -> io::Result<()> {
    match given {
        Ok(()) => Ok(()),
        Err(e)
            if matches!(
                e.raw_os_error(),
                Some(libc::ENOSPC | libc::EDQUOT | libc::EIO)
            ) =>
        {
            Err(e)
        }
        Err(_) => {
            lost.push(what);
            Ok(())
        }
    }
}

/// Moves `new`, which waits in `from`, to a name in `at` that nothing has.
pub(crate) fn add(from: &Folder, new: &New, at: &Folder, name: &OsStr) -> Result<(), Stopped> {
    new.settle(from).map_err(unchanged)?;
    rename(from, &new.name, at, name, libc::RENAME_NOREPLACE).map_err(unchanged)?;
    // A test of the writer can change things before the look below.
    #[cfg(test)]
    crate::writer::testing::reached(&at.top, crate::writer::Point::Moved);
    added(from, new, at, name)
}

/// Looks at what `add` put at `name`.
fn added(from: &Folder, new: &New, at: &Folder, name: &OsStr) -> Result<(), Stopped> {
    if !at.is_still_there() {
        let back = rename(at, name, from, &new.name, libc::RENAME_NOREPLACE);
        let stays = format!("what Rook added is now {}", at.shown(name));
        let new_name = &new.name;
        return Err(taken_back(
            back,
            FOLDER_MOVED,
            &stays,
            from,
            new_name,
            Some(new),
        ));
    }
    check_in_place(new, at, name, None)?;
    saved(at)
}

/// Puts `new` in the place of the file `name` in one step, or takes the file
/// away when there is no `new`. `go` gets what was seen just before, and may
/// still refuse. `is_expected` looks at what came out, which nothing reaches by
/// its name any more; if it is not what was expected, it goes straight back. If
/// another program changed or removed the new file meanwhile, that stays so, and
/// the old file is kept.
pub(crate) fn swap(
    at: &Folder,
    name: &OsStr,
    new: Option<(&Folder, &New)>,
    go: impl FnOnce(&Seen) -> io::Result<()>,
    is_expected: impl FnOnce(&Path) -> bool,
) -> Result<(), Stopped> {
    swapped(at, name, new, go, is_expected, false, None)
}

/// As `swap`, but the old file stays if it changed after the look at what came
/// out: a program that had it open may have written to it.
pub(crate) fn swap_watching(
    at: &Folder,
    name: &OsStr,
    new: Option<(&Folder, &New)>,
    go: impl FnOnce(&Seen) -> io::Result<()>,
    is_expected: impl FnOnce(&Path) -> bool,
) -> Result<(), Stopped> {
    swapped(at, name, new, go, is_expected, true, None)
}

/// As `swap_watching` without a new file, by way of `aside`, a name from
/// `own_name` that the caller wrote down first.
pub(crate) fn take_away(
    at: &Folder,
    name: &OsStr,
    aside: OwnName,
    go: impl FnOnce(&Seen) -> io::Result<()>,
    is_expected: impl FnOnce(&Path) -> bool,
) -> Result<(), Stopped> {
    swapped(at, name, None, go, is_expected, true, Some(aside))
}

fn swapped(
    at: &Folder,
    name: &OsStr,
    new: Option<(&Folder, &New)>,
    go: impl FnOnce(&Seen) -> io::Result<()>,
    is_expected: impl FnOnce(&Path) -> bool,
    is_watched: bool,
    aside_name: Option<OwnName>,
) -> Result<(), Stopped> {
    // Look at the old file.
    let old = see(at, name).map_err(unchanged)?;
    go(&old).map_err(unchanged)?;

    // The old file goes to the new one's name in the step that brings the new
    // one here, or aside under a name of Rook's own. The same call in reverse
    // brings it back.
    let (aside, own, how) = match new {
        Some((folder, new)) => {
            new.settle(folder).map_err(unchanged)?;
            (folder, new.name.clone(), libc::RENAME_EXCHANGE)
        }
        None => {
            let own = aside_name.map_or_else(own_name, Ok);
            (at, own.map_err(unchanged)?, libc::RENAME_NOREPLACE)
        }
    };
    rename(at, name, aside, &own, how).map_err(unchanged)?;

    // Look again at what came out, then at the folder.
    let path = aside.path(&own);
    // Stamped before the look, so that a write during it counts, here and
    // below. A program that has the file open still can write afterwards.
    let looked = stamp(&path);
    let is_old = is_expected(&path)
        && see(aside, &own).is_ok_and(|now| now == old)
        && looked.is_some()
        && stamp(&path) == looked;
    let new = new.map(|(_, new)| new);
    let cause = if is_old {
        (!at.is_still_there()).then_some(FOLDER_MOVED)
    } else {
        Some(TARGET_CHANGED)
    };

    // Not as expected, or the folder moved: take it back.
    if let Some(cause) = cause {
        let back = rename(aside, &own, at, name, how);
        // Each name in these words is relied on: `Store::kept_files` looks for it.
        let stays = format!("the old file is now {}", aside.shown(&own));
        return Err(taken_back(back, cause, &stays, aside, &own, new));
    }

    // What stands at the name is not the new file as made: nothing is removed.
    if let Some(new) = new {
        check_in_place(new, at, name, Some((aside, &own)))?;
    }

    // A test can write to the old file here.
    #[cfg(test)]
    crate::writer::testing::reached(&at.top, crate::writer::Point::Looked);
    if is_watched && stamp(&path) != looked {
        // The message names the file: `Store::kept_files` finds it by that.
        let found = match new {
            Some(_) => "the new file is in its place, but the old file",
            None => "the file was taken away, but it",
        };
        return Err(Stopped {
            is_changed: true,
            why: format!(
                "{found} changed at the same moment, so it was kept at {}",
                aside.shown(&own)
            ),
        });
    }

    // Remove the old file and save the folder. `Store::kept_files` relies on the
    // name in the words.
    aside.remove(&own).map_err(|e| Stopped {
        is_changed: true,
        why: format!(
            "the old file could not be removed and is now {}: {e}",
            aside.shown(&own)
        ),
    })?;
    saved(at)
}

/// Looks at what stands at `name` once `new` went in. Anything but that file as
/// made stays there: the owner's newest save must not vanish under a hidden
/// name. `old` is where the old version is, if there was one.
fn check_in_place(
    new: &New,
    at: &Folder,
    name: &OsStr,
    old: Option<(&Folder, &OsStr)>,
) -> Result<(), Stopped> {
    let found = new.as_made(at, name, true);
    if matches!(found, Ok(true)) {
        return Ok(());
    }
    let is_removed = at
        .path(name)
        .symlink_metadata()
        .is_err_and(|e| e.kind() == ErrorKind::NotFound);
    let mut why = match found {
        Err(_) => "Rook couldn't check the new file, so it was left as it is",
        Ok(_) if is_removed => "another program removed the file at the same moment",
        Ok(_) => "the file was changed at the same moment and was left as it is",
    }
    .to_string();
    // `Store::kept_files` finds the old version by its name in these words.
    if let Some((folder, own)) = old {
        why = format!("{why}; the old version is now at {}", folder.shown(own));
    }
    Err(Stopped {
        is_changed: true,
        why,
    })
}

/// What to say after the way back, which gave `back`. If it failed, `stays`
/// says what was left where. `own` is the name Rook used, and `new` the file it
/// had put in place.
fn taken_back(
    back: io::Result<()>,
    cause: &str,
    stays: &str,
    aside: &Folder,
    own: &OsStr,
    new: Option<&New>,
) -> Stopped {
    if let Err(e) = back {
        return Stopped {
            is_changed: true,
            why: format!("{cause}, and it could not be put back: {stays}: {e}"),
        };
    }
    // The way back can bring out what a third program put there meanwhile.
    let why = if new.is_some_and(|new| !new.is_at(aside, own, true)) {
        // `Store::kept_files` finds the file by its name in these words.
        let there = aside.shown(own);
        format!("{cause}, so Rook took its change back. What was there instead is now {there}")
    } else {
        format!("{cause}, so Rook took its change back")
    };
    Stopped {
        is_changed: false,
        why,
    }
}

/// Stopped before anything changed.
pub(crate) fn unchanged(e: io::Error) -> Stopped {
    Stopped {
        is_changed: false,
        why: e.to_string(),
    }
}

/// Saves the folder, so that the change also holds after a power cut.
fn saved(at: &Folder) -> Result<(), Stopped> {
    at.sync().map_err(|e| Stopped {
        is_changed: true,
        why: format!("it was changed, but may not be on the disk yet: {e}"),
    })
}

/// What a file looks like from outside. It changes whenever the file does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stamp([i64; 7]);

impl Stamp {
    pub(crate) fn of(meta: &Metadata) -> Stamp {
        Stamp([
            i64::from(meta.mode()),
            meta.ino().cast_signed(),
            meta.size().cast_signed(),
            meta.mtime(),
            meta.mtime_nsec(),
            meta.ctime(),
            meta.ctime_nsec(),
        ])
    }

    pub(crate) fn bytes(&self) -> Vec<u8> {
        self.0.iter().flat_map(|n| n.to_be_bytes()).collect()
    }
}

/// The stamp of the file at `path`, if it can be looked at.
fn stamp(path: &Path) -> Option<Stamp> {
    path.symlink_metadata().ok().map(|meta| Stamp::of(&meta))
}

/// Writes all that is left of `from` to `to`, and returns its SHA-256.
pub(crate) fn pour(mut from: impl Read, to: &mut dyn Write) -> io::Result<[u8; 32]> {
    let mut hash = Sha256::new();
    let mut part = vec![0; 64 * 1024];
    loop {
        let count = match from.read(&mut part) {
            Ok(0) => return Ok(hash.finalize().into()),
            Ok(count) => count,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        hash.update(&part[..count]);
        to.write_all(&part[..count])?;
    }
}

/// Which file it is, whatever its name.
pub(crate) fn identity(meta: &Metadata) -> (u64, u64) {
    (meta.dev(), meta.ino())
}

/// A name of Rook's own, in use until the last holder of it drops it.
#[derive(Clone)]
pub(crate) struct OwnName(Arc<Claim>);

struct Claim(OsString);

impl Deref for OwnName {
    type Target = OsStr;

    fn deref(&self) -> &OsStr {
        &self.0.0
    }
}

impl AsRef<Path> for OwnName {
    fn as_ref(&self) -> &Path {
        Path::new(&**self)
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        in_use().remove(&self.0);
    }
}

fn in_use() -> MutexGuard<'static, BTreeSet<OsString>> {
    IN_USE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A name of Rook's own that no file has yet.
pub(crate) fn own_name() -> io::Result<OwnName> {
    let random = random_hex::<OWN_BYTES>()?;
    let name = OsString::from(format!("{PREFIX}{random}"));
    in_use().insert(name.clone());
    Ok(OwnName(Arc::new(Claim(name))))
}

/// Whether a change of this Rook still works with `name`.
pub(crate) fn is_in_use(name: &OsStr) -> bool {
    in_use().contains(name)
}

/// Whether `name` is `begin` and then exactly what `own_name` ends a name in.
pub(crate) fn has_own_form(name: &OsStr, begin: &str) -> bool {
    let is_hex = |byte: &u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    let end = name.as_bytes().strip_prefix(begin.as_bytes());
    end.is_some_and(|end| end.len() == 2 * OWN_BYTES && end.iter().all(is_hex))
}

fn c_string(name: &OsStr) -> io::Result<CString> {
    Ok(CString::new(name.as_bytes())?)
}

/// The answer of a call that returns 0 when it worked.
fn done(answer: c_int) -> io::Result<()> {
    if answer == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(test)]
pub(crate) mod tests;
