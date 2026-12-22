//! Puts a copy of files in the desktop's Trash before a change that can lose
//! them. Without a whole copy on the disk, the change does not start. The
//! rules are in docs/rook-git.md.

use std::ffi::{CString, OsStr, OsString};
use std::fmt;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::mem::{MaybeUninit, zeroed};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::read::{Name, Reader, hex};
use super::run::{Args, GitError, Held};
use crate::store::file::data_home;

/// How many bytes of a file's name its copy keeps. A name can have 255, and the
/// Trash adds a number and `.trashinfo`.
const NAME_BYTES: usize = 200;

/// How many names are tried for one copy.
const NAME_TRIES: u32 = 10_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrashError {
    /// Neither `$XDG_DATA_HOME` nor `$HOME` says where it is.
    NoFolder,
    /// Part of the Trash is a link, a file or someone else's.
    NotOurs(PathBuf),
    /// It is inside the repository, and Git does not ignore it.
    InRepository(PathBuf),
    /// Neither a file nor a link, or not reachable without following a link.
    NotAFile(Name),
    /// It is not (any more) what it was when the owner was asked.
    Changed(Name),
    Cannot {
        path: PathBuf,
        why: String,
    },
}

impl fmt::Display for TrashError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let shown = |path: &Path| Name::new(path.as_os_str().as_bytes()).shown();
        match self {
            TrashError::NoFolder => f.write_str(
                "Rook could not find the Trash, because neither XDG_DATA_HOME nor HOME is an absolute path. Without a copy there, nothing was changed.",
            ),
            TrashError::NotOurs(path) => write!(
                f,
                "Rook did not use the Trash, because {} is not a folder of yours. Without a copy there, nothing was changed.",
                shown(path)
            ),
            TrashError::InRepository(path) => write!(
                f,
                "The Trash for this drive, {}, is inside this repository, and Git does not ignore it. A copy there could end up in a commit, so nothing was changed. Add it to `.git/info/exclude` first.",
                shown(path)
            ),
            TrashError::NotAFile(name) => write!(
                f,
                "{} is not a file or a link, so Rook can't put a copy in the Trash, and nothing was changed.",
                name.shown()
            ),
            TrashError::Changed(name) => write!(
                f,
                "{} changed just now, so nothing was done: look at it again.",
                name.shown()
            ),
            TrashError::Cannot { path, why } => write!(
                f,
                "Rook could not put a copy in the Trash, so nothing was changed. The problem was with {}: {why}",
                shown(path)
            ),
        }
    }
}

impl std::error::Error for TrashError {}

fn cannot(path: &Path) -> impl FnOnce(io::Error) -> TrashError {
    let path = path.to_path_buf();
    move |e| TrashError::Cannot {
        path,
        why: e.to_string(),
    }
}

/// What is at a name, exactly enough to tell whether it changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Found {
    Nothing,
    File {
        sha: [u8; 32],
        /// The permission bits.
        mode: u32,
    },
    /// Where it leads. It is never followed.
    Link(Vec<u8>),
    /// A folder, pipe or device, or something behind a link.
    Other,
}

impl Found {
    /// The same text only for the same thing, for a confirmation.
    pub(super) fn mark(&self) -> String {
        match self {
            Found::Nothing => "nothing".into(),
            Found::File { sha, mode } => format!("file {mode:o} {}", hex(sha)),
            Found::Link(target) => format!("link {}", hex(target)),
            Found::Other => "other".into(),
        }
    }
}

/// What is at a name in the working folder.
pub(super) fn look(reader: &Reader<'_>, name: &Name) -> io::Result<Found> {
    if reader.is_blocked(name) {
        return Ok(Found::Other);
    }
    look_at(&reader.path.join(name))
}

pub(super) fn look_at(path: &Path) -> io::Result<Found> {
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Ok(Found::Nothing);
        }
        Err(e) => return Err(e),
    };
    if meta.is_symlink() {
        let target = path.read_link()?.into_os_string();
        return Ok(Found::Link(target.into_vec()));
    }
    if !meta.is_file() {
        return Ok(Found::Other);
    }
    let Some(file) = open_plain(path)? else {
        return Ok(Found::Other);
    };
    let mode = file.metadata()?.permissions().mode() & 0o7777;
    let sha = pour(file, &mut io::sink())?;
    Ok(Found::File { sha, mode })
}

/// Opens a file, never what a link leads to, and never waits for a pipe. None
/// when it is not a plain file.
pub(super) fn open_plain(path: &Path) -> io::Result<Option<File>> {
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let is_file = file.metadata()?.is_file();
    Ok(is_file.then_some(file))
}

/// Writes all that is left of `from` to `to`, and returns its SHA-256.
fn pour(mut from: File, to: &mut dyn Write) -> io::Result<[u8; 32]> {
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

/// A copy that is in the Trash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Copied {
    /// The file in the repository.
    pub path: Name,
    /// The whole path of the copy.
    pub copy: Name,
    #[serde(skip)]
    info: PathBuf,
}

impl Copied {
    /// For a change that did not start. Both names were made by `Place`.
    fn take_back(&self) {
        let _ = fs::remove_file(&self.copy);
        let _ = fs::remove_file(&self.info);
    }
}

/// The owner's Trash, as the freedesktop.org Trash specification (1.0) has it.
#[derive(Clone, Debug)]
pub struct Trash {
    home: PathBuf,
}

impl Trash {
    pub fn of_the_owner() -> Result<Trash, TrashError> {
        let data = data_home(|name| std::env::var_os(name)).map_err(|_| TrashError::NoFolder)?;
        Ok(Trash::at(data.join("Trash")))
    }

    /// `home` is used for files on its own drive; other drives have their own
    /// Trash.
    pub fn at(home: PathBuf) -> Trash {
        Trash { home }
    }

    fn place_for(&self, folder: &Path) -> Result<Place, TrashError> {
        let drive = mount_id(folder).map_err(cannot(folder))?;
        let there = self.home.ancestors().find(|path| path.exists());
        let there = there.ok_or_else(|| TrashError::NotOurs(self.home.clone()))?;
        if mount_id(there).map_err(cannot(there))? == drive {
            if let Some(above) = self.home.parent() {
                let mut all = DirBuilder::new();
                all.recursive(true).mode(0o700);
                all.create(above).map_err(cannot(above))?;
            }
            // The owner may keep the Trash elsewhere and link to it.
            return Place::open(&self.home, None, Links::Followed);
        }
        let top = folder
            .ancestors()
            .take_while(|above| mount_id(above).is_ok_and(|id| id == drive))
            .last();
        Place::on_drive(top.unwrap_or(folder))
    }

    /// Copies every file, or none. `files` are names in the working folder with
    /// what was found there; each must still be the same after all copies are
    /// on the disk. A file that is not there has no copy.
    fn copy_all(
        &self,
        reader: &Reader<'_>,
        files: &[(Name, Found)],
    ) -> Result<Vec<Copied>, TrashError> {
        for (name, found) in files {
            if *found == Found::Other {
                return Err(TrashError::NotAFile(name.clone()));
            }
        }
        let there = files.iter().filter(|(_, found)| *found != Found::Nothing);
        let mut copies = Copies(Vec::new());
        let mut place = None;
        for (name, found) in there {
            let top = reader.path.canonicalize().map_err(cannot(reader.path))?;
            let place = match &mut place {
                Some(place) => place,
                none => {
                    let found = self.place_for(&top)?;
                    found.check_not_shown(reader, &top)?;
                    none.insert(found)
                }
            };
            copies.0.push(place.copy(&top.join(name), name, found)?);
        }
        if let Some(place) = &place {
            place.sync()?;
        }
        for (name, found) in files {
            let now = look(reader, name).map_err(cannot(name.as_ref()))?;
            if now != *found {
                return Err(TrashError::Changed(name.clone()));
            }
        }
        Ok(std::mem::take(&mut copies.0))
    }
}

/// Copies made so far. They go again unless all of them could be made.
struct Copies(Vec<Copied>);

impl Drop for Copies {
    fn drop(&mut self) {
        self.0.iter().for_each(Copied::take_back);
    }
}

/// Puts a copy of `files` in the Trash and only then runs `change`, which gets
/// the copies, to name them if it stops in the middle. When a copy can't be
/// made, or a file is not what `look` found before, `change` does not run and
/// the Trash is as it was. `_held` is the lock of the reader's repository.
///
/// Nothing locks a working file, so one can still change while `change` runs.
/// So `change` must change files only with `replace::Ready`, which looks once
/// more at each file as it replaces it.
pub(super) fn copy_then_change<T, E: From<TrashError>>(
    _held: &Held<'_>,
    trash: &Trash,
    reader: &Reader<'_>,
    files: &[(Name, Found)],
    change: impl FnOnce(&[Copied]) -> Result<T, E>,
) -> Result<T, E> {
    let copies = trash.copy_all(reader, files)?;
    change(&copies)
}

/// Whether the Trash's own folder may be a link.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Links {
    Followed,
    Refused,
}

/// One Trash folder, ready for copies.
#[derive(Debug)]
struct Place {
    folder: PathBuf,
    files: PathBuf,
    info: PathBuf,
    /// The top of its drive. The Trash of another drive names files from there.
    top: Option<PathBuf>,
}

impl Place {
    fn open(folder: &Path, top: Option<&Path>, links: Links) -> Result<Place, TrashError> {
        let place = Place {
            folder: folder.into(),
            files: folder.join("files"),
            info: folder.join("info"),
            top: top.map(Path::to_path_buf),
        };
        private_folder(&place.folder, links)?;
        private_folder(&place.files, Links::Refused)?;
        private_folder(&place.info, Links::Refused)?;
        Ok(place)
    }

    /// The Trash of a drive that is not the one of the home folder:
    /// `.Trash/<user>` if an administrator made a safe `.Trash`, or else
    /// `.Trash-<user>`.
    fn on_drive(top: &Path) -> Result<Place, TrashError> {
        let user = own_id();
        let shared = top.join(".Trash");
        let is_safe = shared
            .symlink_metadata()
            .is_ok_and(|meta| meta.is_dir() && meta.mode() & libc::S_ISVTX != 0);
        if is_safe
            && let Ok(place) =
                Place::open(&shared.join(user.to_string()), Some(top), Links::Refused)
        {
            return Ok(place);
        }
        let own = top.join(format!(".Trash-{user}"));
        Place::open(&own, Some(top), Links::Refused)
    }

    /// Refuses a Trash whose copies would show up as new files of the
    /// repository. `top` is the repository's folder, without links.
    fn check_not_shown(&self, reader: &Reader<'_>, top: &Path) -> Result<(), TrashError> {
        let folder = self.folder.canonicalize().map_err(cannot(&self.folder))?;
        let Ok(inside) = folder.strip_prefix(top) else {
            return Ok(());
        };
        for part in ["files/x", "info/x"] {
            let args = Args::new("check-ignore").opt("--quiet");
            match reader.read(&args.path(Path::new(".").join(inside).join(part))) {
                Ok(_) => {}
                Err(GitError::Failed { code: Some(1), .. }) => {
                    return Err(TrashError::InRepository(folder));
                }
                Err(e) => {
                    return Err(TrashError::Cannot {
                        path: folder,
                        why: e.to_string(),
                    });
                }
            }
        }
        Ok(())
    }

    /// Copies one file or link, and checks that the copy is what was found.
    fn copy(&self, original: &Path, name: &Name, found: &Found) -> Result<Copied, TrashError> {
        let copied = self.claim(original, name)?;
        let copy: &Path = copied.copy.as_ref();
        // From here on, nothing else can have the copy's name: only what this
        // makes may be removed again.
        match self.fill(original, copy, name, found) {
            Ok(()) => Ok(copied),
            Err((is_made, e)) => {
                if is_made {
                    copied.take_back();
                } else {
                    let _ = fs::remove_file(&copied.info);
                }
                Err(e)
            }
        }
    }

    /// Takes a free name by writing its `.trashinfo`, which must come first.
    fn claim(&self, original: &Path, name: &Name) -> Result<Copied, TrashError> {
        let base = original.file_name().unwrap_or(OsStr::new("file"));
        let text = self.info_text(original);
        for number in 1..=NAME_TRIES {
            let free = numbered(base.as_bytes(), number);
            let mut info = free.clone();
            info.push(".trashinfo");
            let info = self.info.join(info);
            let mut file = match new_file(&info, 0o600) {
                Ok(file) => file,
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(cannot(&info)(e)),
            };
            let copy = self.files.join(&free);
            // Left there by something that did not write an info file.
            if copy.symlink_metadata().is_ok() {
                let _ = fs::remove_file(&info);
                continue;
            }
            let written = file
                .write_all(text.as_bytes())
                .and_then(|()| file.sync_all());
            if let Err(e) = written {
                let _ = fs::remove_file(&info);
                return Err(cannot(&info)(e));
            }
            return Ok(Copied {
                path: name.clone(),
                copy: Name::new(copy.as_os_str().as_bytes()),
                info,
            });
        }
        Err(TrashError::Cannot {
            path: self.info.clone(),
            why: "it holds too many files of the same name".into(),
        })
    }

    fn info_text(&self, original: &Path) -> String {
        let named = match &self.top {
            Some(top) => original.strip_prefix(top).unwrap_or(original),
            None => original,
        };
        format!(
            "[Trash Info]\nPath={}\nDeletionDate={}\n",
            percent_encoded(named.as_os_str().as_bytes()),
            local_time()
        )
    }

    /// An error says whether the copy was begun, so that it can go again.
    fn fill(
        &self,
        original: &Path,
        copy: &Path,
        name: &Name,
        found: &Found,
    ) -> Result<(), (bool, TrashError)> {
        let changed = || TrashError::Changed(name.clone());
        let sha = match found {
            Found::Link(target) => {
                symlink(OsStr::from_bytes(target), copy).map_err(|e| (false, cannot(copy)(e)))?;
                None
            }
            Found::File { sha, mode } => {
                let from = open_plain(original).map_err(|e| (false, cannot(original)(e)))?;
                let from = from.ok_or_else(|| (false, changed()))?;
                // Only the owner's own bits: the original's folder may have
                // kept others out, and the Trash may not.
                let mut to =
                    new_file(copy, (mode & 0o700) | 0o400).map_err(|e| (false, cannot(copy)(e)))?;
                let copied = pour(from, &mut to).and_then(|sha| to.sync_all().map(|()| sha));
                let copied = copied.map_err(|e| (true, cannot(copy)(e)))?;
                if copied != *sha {
                    return Err((true, changed()));
                }
                Some(sha)
            }
            Found::Nothing | Found::Other => {
                return Err((false, TrashError::NotAFile(name.clone())));
            }
        };
        let is_same = match (look_at(copy).map_err(|e| (true, cannot(copy)(e)))?, sha) {
            (Found::File { sha: written, .. }, Some(sha)) => written == *sha,
            (link, None) => link == *found,
            _ => false,
        };
        if is_same {
            return Ok(());
        }
        let e = TrashError::Cannot {
            path: copy.into(),
            why: "the copy is not the same as the file".into(),
        };
        Err((true, e))
    }

    /// The names of the copies must survive a crash too, not only their content.
    fn sync(&self) -> Result<(), TrashError> {
        for folder in [&self.files, &self.info, &self.folder] {
            File::open(folder)
                .and_then(|opened| opened.sync_all())
                .map_err(cannot(folder))?;
        }
        Ok(())
    }
}

/// Makes a folder only the owner can open, or checks the one that is there.
fn private_folder(path: &Path, links: Links) -> Result<(), TrashError> {
    match DirBuilder::new().mode(0o700).create(path) {
        Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(cannot(path)(e)),
        _ => {}
    }
    let meta = match links {
        Links::Followed => path.metadata(),
        Links::Refused => path.symlink_metadata(),
    };
    let meta = meta.map_err(cannot(path))?;
    if !meta.is_dir() || meta.uid() != own_id() {
        return Err(TrashError::NotOurs(path.into()));
    }
    Ok(())
}

fn new_file(path: &Path, mode: u32) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
}

/// `notes.txt`, then `notes.2.txt` and so on.
fn numbered(base: &[u8], number: u32) -> OsString {
    let mut end = base.len().min(NAME_BYTES);
    // Not in the middle of a letter.
    while end < base.len() && end > 0 && base[end] & 0xc0 == 0x80 {
        end -= 1;
    }
    let base = match &base[..end] {
        // It was not text.
        [] => &b"file"[..],
        base => base,
    };
    if number == 1 {
        return OsString::from_vec(base.to_vec());
    }
    let dot = base.iter().rposition(|&b| b == b'.').filter(|&at| at > 0);
    let (stem, ending) = base.split_at(dot.unwrap_or(base.len()));
    let number = format!(".{number}");
    OsString::from_vec([stem, number.as_bytes(), ending].concat())
}

fn percent_encoded(path: &[u8]) -> String {
    let mut out = String::with_capacity(path.len());
    for &b in path {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Now, as `YYYY-MM-DDThh:mm:ss` in the owner's time zone.
fn local_time() -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let seconds = now.map_or(0, |now| now.as_secs().cast_signed());
    // SAFETY: `tm` is plain numbers and a pointer, for which zeros are valid.
    let mut at: libc::tm = unsafe { zeroed() };
    // SAFETY: both point to values that outlive the call.
    unsafe { libc::localtime_r(&raw const seconds, &raw mut at) };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        at.tm_year + 1900,
        at.tm_mon + 1,
        at.tm_mday,
        at.tm_hour,
        at.tm_min,
        at.tm_sec
    )
}

fn own_id() -> u32 {
    // SAFETY: geteuid only reads the process's user id.
    unsafe { libc::geteuid() }
}

/// Which mounted drive a path is on. Not the device number: folders on one Btrfs
/// drive can have different ones.
fn mount_id(path: &Path) -> io::Result<u64> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    let mut about = MaybeUninit::<libc::statx>::zeroed();
    // SAFETY: the path ends in a NUL, and `about` has room for the answer.
    let answer = unsafe {
        libc::statx(
            libc::AT_FDCWD,
            path.as_ptr(),
            0,
            libc::STATX_MNT_ID,
            about.as_mut_ptr(),
        )
    };
    if answer != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: it is plain numbers, zeroed before the kernel filled it in.
    let about = unsafe { about.assume_init() };
    if about.stx_mask & libc::STATX_MNT_ID == 0 {
        return Err(io::Error::other(
            "the kernel does not say which drive it is on",
        ));
    }
    Ok(about.stx_mnt_id)
}

#[cfg(test)]
mod tests;
