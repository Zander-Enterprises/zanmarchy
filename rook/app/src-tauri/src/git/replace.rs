//! Replaces, removes or brings back one file of the working folder in one step,
//! or puts it back as it was. `discard`, `stash` and `merge` change files with
//! it, inside `trash::copy_then_change`. The rules are in docs/rook-git.md.

use std::ffi::{CString, OsStr};
use std::fs::{self, File, Permissions};
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use super::lines::content;
use super::read::{LINK, Name, Reader, Stamp, failed};
use super::run::{Args, GitError, KNOWS_ATTR_SOURCE, Kind, Options};
use super::trash::{Found, look_at};
use crate::random::random_hex;

/// Git's mode for a file that may be run as a program.
pub(super) const PROGRAM: &str = "100755";

/// How the names of Rook's own files next to the owner's begin.
const BESIDE: &str = ".rook-discard-";

/// What becomes of one file.
#[derive(Debug)]
pub(super) enum After {
    Gone,
    /// What Git has, written to the disk as Git would.
    Stored {
        mode: String,
        id: String,
    },
    /// Exactly these bytes, with the mode the file has now.
    Lines(Vec<u8>),
}

#[derive(Debug)]
pub(super) struct Planned {
    pub(super) name: Name,
    pub(super) found: Found,
    pub(super) after: After,
}

/// Files that a Rook which was killed in the middle left, in ignored folders
/// too. Each may be the owner's old file, so they are only shown. Refused while
/// a change by Rook runs, which has such files of its own.
pub fn leftovers(reader: &Reader<'_>) -> Result<Vec<Name>, GitError> {
    let _held = reader.git.hold(reader.path)?;
    // Only this pattern counts as ignored here, not the owner's.
    let args = Args::new("ls-files")
        .opt("--others")
        .opt("--ignored")
        .opt("--exclude=.rook-discard-*")
        .opt("-z");
    let answer = reader.read(&args)?;
    let names = answer.split(|&b| b == 0).filter(|name| !name.is_empty());
    Ok(names.map(Name::new).filter(is_leftover).collect())
}

/// Whether a file has the name of such a leftover. "Stage all" must leave
/// these out.
pub fn is_leftover(name: &Name) -> bool {
    let name = name.bytes().rsplit(|&b| b == b'/').next();
    name.is_some_and(|name| name.starts_with(BESIDE.as_bytes()))
}

/// Whether one of the files that change is a `.gitattributes`. These decide on
/// filters and line endings, and the ones on the disk are then not the ones
/// that count afterwards. A Git that can't read others is refused, unless the
/// file is the only one.
pub(super) fn attributes_change(reader: &Reader<'_>, files: &[&Planned]) -> Result<bool, OldGit> {
    let is_one = |file: &&&Planned| {
        let name: &Path = file.name.as_ref();
        name.file_name() == Some(OsStr::new(".gitattributes"))
    };
    let Some(attributes) = files.iter().find(is_one) else {
        return Ok(false);
    };
    if reader.git.version() >= KNOWS_ATTR_SOURCE {
        return Ok(true);
    }
    if files.len() == 1 {
        return Ok(false);
    }
    Err(OldGit(attributes.name.clone()))
}

/// Git can't take attributes from a version of this `.gitattributes`.
#[derive(Debug)]
pub(super) struct OldGit(pub(super) Name);

/// What Git has of a file, as a checkout writes it: with the owner's filters
/// and line endings. `attributes` is the commit or tree whose `.gitattributes`
/// count; None for those on the disk.
pub(super) fn checked_out(
    reader: &Reader<'_>,
    name: &Name,
    id: &str,
    attributes: Option<&str>,
) -> Result<Vec<u8>, GitError> {
    let args = Args::new("cat-file")
        .opt("--filters")
        .opt_value("--path", name)
        .name(id);
    let options = Options {
        cancel: reader.cancel.cloned(),
        attributes: attributes.map(String::from),
        ..Options::default()
    };
    let output = reader.git.run(reader.path, Kind::Read, &args, options)?;
    Ok(output.stdout)
}

/// The folder a file is in, or the nearest one above it that is there: the
/// others may be gone, or be files that go first.
fn nearest_folder(reader: &Reader<'_>, name: &Name) -> PathBuf {
    let name: &Path = name.as_ref();
    let mut folder = reader.path.to_path_buf();
    for part in name.parent().into_iter().flat_map(Path::components) {
        let next = folder.join(part);
        if !next.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
            break;
        }
        folder = next;
    }
    folder
}

/// Whether a file is `found`, and nothing wrote to it while `look` read it. A
/// program that has it open still can.
fn is_still(path: &Path, found: &Found, look: impl FnOnce(&Path) -> io::Result<Found>) -> bool {
    let stamp = || path.symlink_metadata().ok().map(|meta| Stamp::of(&meta));
    let before = stamp();
    let is_same = look(path).is_ok_and(|now| now == *found);
    is_same && before.is_some() && stamp() == before
}

/// A new file next to the one it will replace, whole and on the disk. Dropping
/// it removes only what it wrote itself.
pub(super) struct Ready<'a> {
    reader: Reader<'a>,
    planned: &'a Planned,
    full: PathBuf,
    beside: PathBuf,
    /// None when the file only goes.
    new: Option<Found>,
}

/// Why a file was not swapped, or not wholly.
pub(super) struct Stopped {
    pub(super) is_changed: bool,
    pub(super) why: String,
}

/// Where `swap_all` stopped. Nothing was changed when `done` is empty.
pub(super) struct StoppedAt {
    pub(super) done: Vec<Name>,
    pub(super) why: String,
}

/// Swaps every file, and stops at the first that can't be. `after_each` also
/// runs for that one.
pub(super) fn swap_all(
    ready: &[Ready<'_>],
    after_each: impl Fn(&Ready<'_>),
) -> Result<(), StoppedAt> {
    let mut done = Vec::new();
    for file in ready {
        let swapped = file.swap();
        after_each(file);
        let Err(stopped) = swapped else {
            done.push(file.name().clone());
            continue;
        };
        if stopped.is_changed {
            done.push(file.name().clone());
        }
        let why = format!("{}: {}", file.name().shown(), stopped.why);
        return Err(StoppedAt { done, why });
    }
    Ok(())
}

impl<'a> Ready<'a> {
    /// `attributes` is for `checked_out`.
    pub(super) fn make(
        reader: &Reader<'a>,
        planned: &'a Planned,
        attributes: Option<&str>,
    ) -> Result<Ready<'a>, GitError> {
        let not_made = |e: io::Error| {
            failed(format!(
                "Rook could not write next to {}: {e}",
                planned.name.shown()
            ))
        };
        let random = random_hex::<8>().map_err(not_made)?;
        let mut ready = Ready {
            reader: *reader,
            planned,
            full: reader.path.join(&planned.name),
            beside: nearest_folder(reader, &planned.name).join(format!("{BESIDE}{random}")),
            new: None,
        };
        let bytes = match &planned.after {
            After::Gone => return Ok(ready),
            After::Lines(bytes) => bytes.clone(),
            After::Stored { mode, id } if mode == LINK => content(reader, mode, id)?,
            After::Stored { id, .. } => checked_out(reader, &planned.name, id, attributes)?,
        };
        if matches!(&planned.after, After::Stored { mode, .. } if mode == LINK) {
            symlink(OsStr::from_bytes(&bytes), &ready.beside).map_err(not_made)?;
            ready.new = Some(Found::Link(bytes));
        } else {
            write_new(&ready.beside, &bytes, planned).map_err(not_made)?;
            ready.new = Some(look_at(&ready.beside).map_err(not_made)?);
        }
        Ok(ready)
    }

    pub(super) fn name(&self) -> &Name {
        &self.planned.name
    }

    pub(super) fn goes(&self) -> bool {
        self.new.is_none()
    }

    /// Puts the new file in the old one's place in one step, and only then looks
    /// at the old one, which nothing can reach by its name any more. If it is
    /// not what was copied, it goes straight back.
    pub(super) fn swap(&self) -> Result<(), Stopped> {
        self.swap_with(look_at)
    }

    /// `look` is another one only in tests.
    pub(super) fn swap_with(
        &self,
        look: impl FnOnce(&Path) -> io::Result<Found>,
    ) -> Result<(), Stopped> {
        let unchanged = |e: io::Error| Stopped {
            is_changed: false,
            why: e.to_string(),
        };
        let how = match (&self.planned.found, &self.new) {
            (Found::Nothing, _) => {
                // A link above it would lead out of the repository.
                if self.reader.is_blocked(&self.planned.name) {
                    return Err(unchanged(io::Error::other(
                        "something else is in its place",
                    )));
                }
                if let Some(folder) = self.full.parent() {
                    fs::create_dir_all(folder).map_err(unchanged)?;
                }
                return rename(&self.beside, &self.full, libc::RENAME_NOREPLACE).map_err(unchanged);
            }
            (_, Some(_)) => {
                rename(&self.beside, &self.full, libc::RENAME_EXCHANGE).map_err(unchanged)?;
                libc::RENAME_EXCHANGE
            }
            (_, None) => {
                rename(&self.full, &self.beside, libc::RENAME_NOREPLACE).map_err(unchanged)?;
                libc::RENAME_NOREPLACE
            }
        };
        if is_still(&self.beside, &self.planned.found, look) {
            return fs::remove_file(&self.beside).map_err(|e| Stopped {
                is_changed: true,
                why: format!(
                    "the old file could not be removed and is now {}: {e}",
                    self.beside.display()
                ),
            });
        }
        match rename(&self.beside, &self.full, how) {
            Ok(()) => Err(Stopped {
                is_changed: false,
                why: "it changed in the last moment, so it was left as it is".into(),
            }),
            Err(e) => Err(Stopped {
                is_changed: true,
                why: format!(
                    "it changed in the last moment and could not be put back. It is now {}: {e}",
                    self.beside.display()
                ),
            }),
        }
    }
}

impl Drop for Ready<'_> {
    fn drop(&mut self) {
        let Some(new) = &self.new else {
            return;
        };
        // After a failed swap, the owner's file can have this name.
        if look_at(&self.beside).is_ok_and(|there| there == *new) {
            let _ = fs::remove_file(&self.beside);
        }
    }
}

/// Writes a whole new file, or leaves none.
fn write_new(path: &Path, bytes: &[u8], planned: &Planned) -> io::Result<()> {
    let is_program = matches!(&planned.after, After::Stored { mode, .. } if mode == PROGRAM);
    // A private file stays private.
    let mode = match (&planned.found, &planned.after) {
        (Found::File { mode, .. }, After::Lines(_)) => Some(mode & 0o777),
        (Found::File { mode, .. }, _) if is_program => Some((mode | ((mode & 0o444) >> 2)) & 0o777),
        (Found::File { mode, .. }, _) => Some(mode & 0o666),
        _ => None,
    };
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .mode(match (mode, is_program) {
            (Some(_), _) => 0o600,
            // The umask takes the rest, as for a file that Git writes.
            (None, true) => 0o777,
            (None, false) => 0o666,
        })
        .open(path)?;
    let mut finish = || {
        file.write_all(bytes)?;
        if let Some(mode) = mode {
            file.set_permissions(Permissions::from_mode(mode))?;
        }
        file.sync_all()
    };
    let written = finish();
    if written.is_err() {
        let _ = fs::remove_file(path);
    }
    written
}

/// A rename that never replaces anything: it swaps the two, or fails when the
/// new name is taken.
pub(super) fn rename(from: &Path, to: &Path, how: libc::c_uint) -> io::Result<()> {
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: both names end in a NUL and outlive the call.
    let done = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            how,
        )
    };
    if done == 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    Err(match e.raw_os_error() {
        Some(libc::EINVAL) => {
            io::Error::other("this drive can't replace a file safely, in one step")
        }
        _ => e,
    })
}

/// The folders a new file was in, up to the first that is not empty.
pub(super) fn remove_empty_folders(reader: &Reader<'_>, name: &Name) {
    let name: &Path = name.as_ref();
    let folders = name.ancestors().skip(1);
    for folder in folders.take_while(|folder| !folder.as_os_str().is_empty()) {
        if fs::remove_dir(reader.path.join(folder)).is_err() {
            return;
        }
    }
}
