//! Saves one project file through the replacer. The old version must still be
//! the one the editor opened, and nothing is written unless the swap works.

use std::ffi::OsStr;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{Editor, MAX_BYTES, read_file, stamp, too_large};
use crate::change::why_impossible_in;
use crate::policy::{self, EditorVerdict, Policy, Refusal};
use crate::replacer::{self, Folder, Mode, New, Seen};
#[cfg(test)]
use crate::writer::{Point, testing};

#[cfg(test)]
mod tests;

/// What `editor_save` returns.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SaveAnswer {
    /// The new text is on the disk, with a new stamp. If the owner had said yes
    /// to the old file, `file` is what that yes now holds for, so that not every
    /// save asks again. None when nothing was asked.
    Saved { stamp: String, file: Option<String> },
    /// The file on the disk is not the version the stamp named.
    Changed,
    /// The file may hold a sign-in; a yes is for this `file` only.
    Ask { file: String },
}

/// What the old version is, as the replacer will check it again.
struct Expected {
    id: (u64, u64),
    mode: u32,
    len: u64,
    hash: [u8; 32],
    stamp: String,
}

impl Editor {
    /// Saves `text` over `path` only if `stamp` still names the file on disk.
    pub fn save(
        &self,
        session: i64,
        path: &str,
        text: &str,
        stamp: &str,
        confirmed: Option<&str>,
    ) -> Result<SaveAnswer, String> {
        let session = self.session(crate::store::SessionId(session))?;
        let policy = Policy::new(&self.desk.var).map_err(owner)?;
        let project = self.project_folder(&policy, &session.folder)?;
        let relative = Path::new(path);
        let (target, is_asked) = match policy.judge_editor(&project, relative) {
            EditorVerdict::Refused(refusal) => return Err(refusal.for_owner()),
            EditorVerdict::AskFirst(target) if confirmed != Some(&target.identity()) => {
                return Ok(SaveAnswer::Ask {
                    file: target.identity(),
                });
            }
            EditorVerdict::AskFirst(target) => (target, true),
            EditorVerdict::Allowed(target) => (target, false),
        };
        if target.is_folder() == Some(true) {
            return Err(format!("{path:?} is a folder, not a file"));
        }
        let Some(file) = target.open().map_err(owner)? else {
            return Ok(SaveAnswer::Changed);
        };
        let (old_text, current) = read_file(&file, path)?;
        if current != stamp {
            return Ok(SaveAnswer::Changed);
        }
        let old_meta = file
            .metadata()
            .map_err(|error| format!("{path:?} can't be read: {error}"))?;
        if old_meta.nlink() > 1 {
            return Err(format!(
                "{path:?} has more than one name (a hard link), so the editor won't save it"
            ));
        }
        let place = Place::of(&project, target.path(), path)?;
        place.refuse_unsafe(&file, policy.home())?;
        policy
            .refuse_editor_save(&project, relative, &target)
            .map_err(owner)?;
        if text.len() as u64 > MAX_BYTES {
            return Err(too_large(path));
        }
        if text.as_bytes().contains(&0) {
            return Err(format!(
                "{path:?} holds a NUL byte, so it is not a text file"
            ));
        }

        let expected = Expected {
            id: replacer::identity(&old_meta),
            mode: old_meta.mode() & 0o7777,
            len: old_meta.len(),
            hash: Sha256::digest(old_text.as_bytes()).into(),
            stamp: current,
        };
        let Some((stamp, file)) = write_version(&place, text, &expected)? else {
            return Ok(SaveAnswer::Changed);
        };
        Ok(SaveAnswer::Saved {
            stamp,
            file: is_asked.then_some(file),
        })
    }
}

/// Where the file is, its folder held open.
struct Place<'a> {
    /// The tests' hooks go by it.
    #[cfg(test)]
    project: &'a Path,
    real: &'a Path,
    /// The path as the owner knows it.
    shown: &'a str,
    folder: Folder,
    name: &'a OsStr,
}

impl<'a> Place<'a> {
    fn of(project: &'a Path, real: &'a Path, shown: &'a str) -> Result<Place<'a>, String> {
        let below = real.strip_prefix(project).map_err(|_| {
            format!("{shown:?} is outside its project, so the editor won't save it")
        })?;
        let name = below
            .file_name()
            .ok_or_else(|| format!("{shown:?} has no file name"))?;
        let folder = Folder::real(project)
            .and_then(|top| top.down(below.parent().unwrap_or(Path::new(""))))
            .map_err(|error| format!("Rook can't open the folder of {shown:?}: {error}"))?;
        Ok(Place {
            #[cfg(test)]
            project,
            real,
            shown,
            folder,
            name,
        })
    }

    /// Refuses where a swap isn't safe: the same rule as for the chat's changes.
    fn refuse_unsafe(&self, file: &File, home: &Path) -> Result<(), String> {
        let shown = self.shown;
        match why_impossible_in(&self.folder, Some(file), home) {
            Ok(None) => Ok(()),
            Ok(Some(why)) => Err(format!("Rook can't save {shown:?}. {why}")),
            Err(error) => Err(format!(
                "Rook couldn't check whether it can save {shown:?} safely, so it didn't: {error}"
            )),
        }
    }

    /// The error when something is in the file's place, or nothing, and Rook
    /// can't tell that it is the new text.
    fn unconfirmed(&self, why: &str) -> String {
        format!(
            "Rook can't confirm that {:?} was saved: {why}. Keep the text here, and look at {}.",
            self.shown,
            self.real.display()
        )
    }
}

fn owner(refusal: Refusal) -> String {
    refusal.for_owner()
}

/// Writes the new version beside the old one and swaps it in. Gives the new
/// stamp and identity, or None if another program changed the file. Whatever
/// fails after the new file was made removes it.
fn write_version(
    place: &Place<'_>,
    text: &str,
    expected: &Expected,
) -> Result<Option<(String, String)>, String> {
    let Place {
        real,
        shown,
        folder,
        name,
        ..
    } = place;
    // Why it stopped, where that is not only that the file changed.
    let mut why_not: Option<String> = None;
    let mut is_other = false;

    let new = New::file(folder, text.as_bytes(), Mode::Exactly(expected.mode))
        .map_err(|error| format!("{shown:?} couldn't be written: {error}"))?;
    let go = |seen: &Seen| {
        #[cfg(test)]
        testing::reached(place.project, Point::Temporary);
        match still_same(real, shown, expected) {
            Ok(true) => {}
            Ok(false) => is_other = true,
            Err(why) => why_not = Some(why),
        }
        if is_other || why_not.is_some() {
            return Err(io::Error::other("it is not the version that was opened"));
        }
        // Without its group or access list, others could read or write it.
        let lost = new.keep(folder, seen)?;
        #[cfg(test)]
        let lost = testing::lost_unless_asked(place.project, lost);
        if let Some(lost) = lost {
            return Err(io::Error::other(lost));
        }
        #[cfg(test)]
        testing::reached(place.project, Point::LastLook);
        Ok(())
    };
    // Set by the look at what came out; `go` holds the other two.
    let mut came_out_other = false;
    let mut came_out_why: Option<String> = None;
    let came_out = |old: &Path| {
        #[cfg(test)]
        testing::reached(place.project, Point::Moved);
        match still_same_content(old, shown, expected) {
            Ok(is_same) => came_out_other = !is_same,
            Err(why) => came_out_why = Some(why),
        }
        !came_out_other && came_out_why.is_none()
    };
    let outcome = replacer::swap_watching(folder, name, Some((folder, &new)), go, came_out);
    new.remove(folder);
    let stopped = match outcome {
        Ok(()) => return new_version(place, &new, text).map(Some),
        Err(stopped) => stopped,
    };
    if stopped.is_changed {
        return Err(place.unconfirmed(&stopped.why));
    }
    // The owner must hear where another program's file went.
    let must_tell = new.left_something(folder);
    if (is_other || came_out_other) && !must_tell {
        return Ok(None);
    }
    let why = why_not.or(came_out_why).filter(|_| !must_tell);
    Err(format!(
        "Rook did not save {shown:?}: {}",
        why.unwrap_or(stopped.why)
    ))
}

/// Whether the path still holds the version the editor read, as its whole
/// stamp says.
fn still_same(path: &Path, shown: &str, expected: &Expected) -> Result<bool, String> {
    let Some(file) = open_nofollow(path, shown)? else {
        return Ok(false);
    };
    let Some((meta, hash)) = look(&file, shown)? else {
        return Ok(false);
    };
    Ok(stamp(&meta, &hash) == expected.stamp)
}

/// Whether what came out of the swap is the old version, before its change
/// time can count as moved.
fn still_same_content(path: &Path, shown: &str, expected: &Expected) -> Result<bool, String> {
    let Some(file) = open_nofollow(path, shown)? else {
        return Ok(false);
    };
    let Some((meta, hash)) = look(&file, shown)? else {
        return Ok(false);
    };
    Ok(replacer::identity(&meta) == expected.id
        && meta.mode() & 0o7777 == expected.mode
        && meta.len() == expected.len
        && meta.nlink() == 1
        && hash == expected.hash)
}

/// The stamp and the identity of the new version, read back from its place.
fn new_version(place: &Place<'_>, new: &New, text: &str) -> Result<(String, String), String> {
    let unconfirmed = |why: &str| place.unconfirmed(why);
    let file = open_nofollow(place.real, place.shown).map_err(|why| unconfirmed(&why))?;
    let file = file.ok_or_else(|| unconfirmed("the file can't be opened now"))?;
    let looked = look(&file, place.shown).map_err(|why| unconfirmed(&why))?;
    let (meta, hash) = looked.ok_or_else(|| unconfirmed("something else is there now"))?;
    let wanted: [u8; 32] = Sha256::digest(text.as_bytes()).into();
    if !new.is_file(&meta) || hash != wanted {
        return Err(unconfirmed("another program changed it at once"));
    }
    Ok((stamp(&meta, &hash), policy::identity_of(&meta)))
}

/// Opens a real path without following a link or waiting on a pipe.
fn open_nofollow(path: &Path, shown: &str) -> Result<Option<File>, String> {
    let opened = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path);
    match opened {
        Ok(file) => Ok(Some(file)),
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::NotFound | ErrorKind::PermissionDenied
            ) || error.raw_os_error() == Some(libc::ELOOP) =>
        {
            Ok(None)
        }
        Err(error) => Err(format!("{shown:?} can't be read: {error}")),
    }
}

/// The metadata and SHA-256 of a plain file within the editor's limit.
fn look(file: &File, shown: &str) -> Result<Option<(Metadata, [u8; 32])>, String> {
    let meta = file
        .metadata()
        .map_err(|error| format!("{shown:?} can't be read: {error}"))?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return Ok(None);
    }
    let hash = replacer::pour(file.take(MAX_BYTES + 1), &mut io::sink())
        .map_err(|error| format!("{shown:?} can't be read: {error}"))?;
    Ok(Some((meta, hash)))
}
