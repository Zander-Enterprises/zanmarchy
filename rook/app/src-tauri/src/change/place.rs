//! Why Rook could never make a change, going by where the file is and what may
//! be done with it. Only a card says it: no answer given at once depends on it.

use std::ffi::{CString, OsStr};
use std::fs::File;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use libc::{__fsword_t, c_int};

use crate::drive::mount_id;
use crate::replacer::{Folder, fd_path, identity};
use crate::store::file::uid;

/// The kinds of drive on which Rook can change a file safely: Btrfs, ext4, XFS,
/// F2FS and the one that lives in memory.
const SAFE_KINDS: [__fsword_t; 5] = [
    libc::BTRFS_SUPER_MAGIC,
    libc::EXT4_SUPER_MAGIC,
    libc::XFS_SUPER_MAGIC,
    libc::F2FS_SUPER_MAGIC,
    libc::TMPFS_MAGIC,
];

/// Setuid, setgid and sticky.
const SPECIAL_BITS: u32 = 0o7000;

/// Why Rook could never change the file at `below` in the chat's `folder`, as
/// the disk says now, or None. `read` tells which file was read; None is a new
/// one, which is judged by the nearest folder that is there.
pub(super) fn why_impossible(
    folder: &Path,
    below: &Path,
    read: Option<(u64, u64)>,
    home: &Path,
) -> Option<String> {
    match look(folder, below, read, home) {
        Ok(Some(place)) => place.why_impossible(uid()).map(str::to_string),
        Ok(None) => Some("Another file is there now, so Rook won't change it.".to_string()),
        Err(error) => Some(format!(
            "Rook couldn't check whether it can change this file safely, so it won't. The system \
             said: {error}."
        )),
    }
}

/// The same at a yes, asked of what is held open to write: the folder, and the
/// file that is there. The error is the system's, and can name a path.
pub(crate) fn why_impossible_in(
    folder: &Folder,
    file: Option<&File>,
    home: &Path,
) -> io::Result<Option<&'static str>> {
    let place = Place::look(folder, file, home)?;
    Ok(place.why_impossible(uid()))
}

/// Opens where the change would go, through no link, and asks about that. None
/// means that another file than the one read is there now.
fn look(
    folder: &Path,
    below: &Path,
    read: Option<(u64, u64)>,
    home: &Path,
) -> io::Result<Option<Place>> {
    let above = below.parent().unwrap_or(Path::new(""));
    let Some(read) = read else {
        return Place::look(&Folder::nearest_or_fail(folder, above)?, None, home).map(Some);
    };
    let folder = Folder::open(folder, above)?;
    let file = folder.hold(below.file_name().unwrap_or_default())?;
    // What was read is a regular file that the approval holds open
    // (`Node::_held`), so nothing else can have its number.
    if identity(&file.metadata()?) != read {
        return Ok(None);
    }
    Place::look(&folder, Some(&file), home).map(Some)
}

/// What counts about where a change would go.
struct Place {
    home_mount: u64,
    mount: u64,
    kind: __fsword_t,
    /// The file that is there; None for a new one.
    file: Option<OldFile>,
    folder_is_writable: bool,
}

struct OldFile {
    owner: u32,
    mode: u32,
    is_writable: bool,
}

impl Place {
    /// Asks about the held `file` in `folder`, or about a new one that would go there.
    fn look(folder: &Folder, file: Option<&File>, home: &Path) -> io::Result<Place> {
        let here = folder.path(OsStr::new("."));
        let at = file.map_or_else(|| here.clone(), fd_path);
        Ok(Place {
            home_mount: mount_id(home)?,
            mount: mount_id(&at)?,
            kind: kind_of(&at)?,
            file: file.map(OldFile::look).transpose()?,
            folder_is_writable: may(&here, libc::W_OK | libc::X_OK),
        })
    }

    /// The first reason against a change by the user `me`, one sentence.
    fn why_impossible(&self, me: u32) -> Option<&'static str> {
        if let Some(why) = on_another_drive(self.mount, self.home_mount) {
            return Some(why);
        }
        if !SAFE_KINDS.contains(&self.kind) {
            return Some(
                "It is on a kind of drive that Rook can't change files on safely, such as a \
                 Windows drive or a network folder.",
            );
        }
        if let Some(why) = self.file.as_ref().and_then(|file| file.why_impossible(me)) {
            return Some(why);
        }
        if self.folder_is_writable {
            return None;
        }
        Some(match self.file {
            Some(_) => {
                "The folder the file is in is read-only, and Rook would have to write in it to \
                 change the file."
            }
            None => "The folder it would go in is read-only.",
        })
    }
}

/// Rook changes only what is on the drive that holds the home folder: the
/// owner's decision, a second built-in drive included (#59, comment 8296).
fn on_another_drive(mount: u64, home_mount: u64) -> Option<&'static str> {
    (mount != home_mount).then_some(
        "It is on another drive than your home folder, and Rook can't make changes there yet.",
    )
}

impl OldFile {
    /// Asks about a held file.
    fn look(file: &File) -> io::Result<OldFile> {
        let meta = file.metadata()?;
        Ok(OldFile {
            owner: meta.uid(),
            mode: meta.mode(),
            is_writable: may(&fd_path(file), libc::W_OK),
        })
    }

    fn why_impossible(&self, me: u32) -> Option<&'static str> {
        if self.owner != me {
            return Some("The file belongs to another user.");
        }
        // Rook would swap a new file in, which this setting does not stop by itself.
        if !self.is_writable {
            return Some("The file is read-only.");
        }
        (self.mode & SPECIAL_BITS != 0)
            .then_some("The file has a special permission that Rook can't keep safely.")
    }
}

/// Whether Rook's user may do `what` with `path`, as the system decides it.
fn may(path: &Path, what: c_int) -> bool {
    let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: the path ends in a NUL.
    unsafe { libc::faccessat(libc::AT_FDCWD, path.as_ptr(), what, libc::AT_EACCESS) == 0 }
}

/// The kind of drive, as its number in the kernel.
fn kind_of(path: &Path) -> io::Result<__fsword_t> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: statfs holds only integers, for which zero is valid.
    let mut about: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: the path ends in a NUL, and `about` has room for the answer.
    if unsafe { libc::statfs(path.as_ptr(), &raw mut about) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(about.f_type)
}

#[cfg(test)]
mod tests;
