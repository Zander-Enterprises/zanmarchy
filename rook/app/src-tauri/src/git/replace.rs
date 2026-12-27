//! What `discard`, `stash` and `merge` make of the working folder's files,
//! each changed by `crate::replacer`. The rules are in docs/rook-git.md.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::Path;

use super::lines::content;
use super::read::{LINK, Name, Reader, failed};
use super::run::{Args, GitError, KNOWS_ATTR_SOURCE, Kind, Options};
use super::trash::{Found, look_at};
use crate::replacer::{
    self, Folder, Mode, New, PREFIX, Seen, Stopped, has_own_form, is_in_use, unchanged,
};

/// Git's mode for a file that may be run as a program.
pub(super) const PROGRAM: &str = "100755";

/// How the names of the files begin that an older Rook left behind.
const OLDER: &str = ".rook-discard-";

/// How the names of all files begin that a Rook can leave behind.
const LEFTOVERS: [&str; 2] = [PREFIX, OLDER];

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

/// Files that Rook seems to have left when a change did not finish, in ignored
/// folders too. Each may be the owner's old file, so they are only shown.
/// Refused while a change by Rook runs, which has such files of its own.
pub fn leftovers(reader: &Reader<'_>) -> Result<Vec<Name>, GitError> {
    let _held = reader.git.hold(reader.path)?;
    // Only these patterns count as ignored here, not the owner's.
    let mut args = Args::new("ls-files")
        .opt("--others")
        .opt("--ignored")
        .opt("-z");
    for begin in LEFTOVERS {
        args = args.opt_value("--exclude", format!("{begin}*"));
    }
    let answer = reader.read(&args)?;
    let names = answer.split(|&b| b == 0).filter(|name| !name.is_empty());
    let names = names.map(Name::new);
    Ok(names.filter(|name| was_left(reader.path, name)).collect())
}

/// A plain file under exactly a name Rook makes, which no change of this Rook
/// works with.
fn was_left(top: &Path, name: &Name) -> bool {
    let below: &Path = name.as_ref();
    let file = below.file_name().unwrap_or_default();
    // Asked before the disk: what a change keeps is there when its name is free.
    LEFTOVERS.iter().any(|begin| has_own_form(file, begin))
        && !is_in_use(file)
        && top
            .join(below)
            .symlink_metadata()
            .is_ok_and(|m| m.is_file())
}

/// Whether a name begins as such a leftover's does. "Stage all" must leave all
/// of these out.
pub fn is_leftover(name: &Name) -> bool {
    let name = name.bytes().rsplit(|&b| b == b'/').next();
    let starts = |begin: &&str| name.is_some_and(|name| name.starts_with(begin.as_bytes()));
    LEFTOVERS.iter().any(starts)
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

/// The folder a file is in, under the top of the working folder.
fn folder_of(name: &Name) -> &Path {
    let name: &Path = name.as_ref();
    name.parent().unwrap_or(Path::new(""))
}

/// The permission bits of the new file. A private file stays private.
fn new_mode(planned: &Planned) -> Mode {
    let is_program = matches!(&planned.after, After::Stored { mode, .. } if mode == PROGRAM);
    match (&planned.found, &planned.after) {
        (Found::File { mode, .. }, After::Lines(_)) => Mode::Exactly(mode & 0o777),
        (Found::File { mode, .. }, _) if is_program => {
            Mode::Exactly((mode | ((mode & 0o444) >> 2)) & 0o777)
        }
        (Found::File { mode, .. }, _) => Mode::Exactly(mode & 0o666),
        // The umask takes the rest, as for a file that Git writes.
        _ if is_program => Mode::AsNew(0o777),
        _ => Mode::AsNew(0o666),
    }
}

/// A new file that waits next to the one it will replace, whole and on the
/// disk. Dropping it removes only what it wrote itself.
pub(super) struct Ready<'a> {
    reader: Reader<'a>,
    planned: &'a Planned,
    /// With the folder it waits in, under the top. None when the file only goes.
    new: Option<(std::path::PathBuf, New)>,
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
        let mut ready = Ready {
            reader: *reader,
            planned,
            new: None,
        };
        let bytes = match &planned.after {
            After::Gone => return Ok(ready),
            After::Lines(bytes) => bytes.clone(),
            After::Stored { mode, id } if mode == LINK => content(reader, mode, id)?,
            After::Stored { id, .. } => checked_out(reader, &planned.name, id, attributes)?,
        };
        // Its folder may be gone, or be a file that goes first.
        let folder = Folder::nearest(reader.path, folder_of(&planned.name)).map_err(not_made)?;
        let new = if matches!(&planned.after, After::Stored { mode, .. } if mode == LINK) {
            New::link(&folder, &bytes)
        } else {
            New::file(&folder, &bytes, new_mode(planned))
        };
        ready.new = Some((folder.below().into(), new.map_err(not_made)?));
        Ok(ready)
    }

    pub(super) fn name(&self) -> &Name {
        &self.planned.name
    }

    pub(super) fn goes(&self) -> bool {
        self.new.is_none()
    }

    /// Puts the new file in the old one's place, or takes the old one away. If
    /// that is not what was copied, it goes straight back.
    pub(super) fn swap(&self) -> Result<(), Stopped> {
        self.swap_with(look_at)
    }

    /// `look` is what looks at what came out. It is another one only in tests.
    pub(super) fn swap_with(
        &self,
        look: impl FnOnce(&Path) -> io::Result<Found>,
    ) -> Result<(), Stopped> {
        let top = self.reader.path;
        let name: &Path = self.planned.name.as_ref();
        let file = name.file_name().unwrap_or_default();
        let waits = match &self.new {
            Some((below, new)) => Some((Folder::open(top, below).map_err(unchanged)?, new)),
            None => None,
        };
        let waits = waits.as_ref().map(|(folder, new)| (folder, *new));
        let expected = &self.planned.found;
        if let (Found::Nothing, Some((from, new))) = (expected, waits) {
            // A link above it would lead out of the repository. `Folder::make`
            // refuses one too; this check is kept for its plain message.
            if self.reader.is_blocked(&self.planned.name) {
                return Err(unchanged(io::Error::other(
                    "something else is in its place",
                )));
            }
            let at = Folder::make(top, folder_of(&self.planned.name)).map_err(unchanged)?;
            return replacer::add(from, new, &at, file);
        }
        let at = Folder::open(top, folder_of(&self.planned.name)).map_err(unchanged)?;
        let target = at.path(file);
        let go = |old: &Seen| {
            // A file that changed since it was planned is not touched at all.
            if !look_at(&target).is_ok_and(|now| now == *expected) {
                return Err(io::Error::other(
                    "it changed in the last moment, so it was left as it is",
                ));
            }
            // Git's own checkout keeps no group or attribute either, so what
            // can't be kept stops nothing here. A failed write does.
            if let Some((folder, new)) = waits {
                new.keep(folder, old)?;
            }
            Ok(())
        };
        let came_out = |path: &Path| look(path).is_ok_and(|now| now == *expected);
        replacer::swap(&at, file, waits, go, came_out)
    }
}

impl Drop for Ready<'_> {
    fn drop(&mut self) {
        let Some((below, new)) = &self.new else {
            return;
        };
        if let Ok(folder) = Folder::open(self.reader.path, below) {
            new.remove(&folder);
        }
    }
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
