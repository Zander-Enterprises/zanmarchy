//! Clones a repository from a host into a new folder of ~/Documents/Projects,
//! and runs nothing of what it brings. See docs/rook-git.md.

pub mod commands;

use std::ffi::OsStr;
use std::fmt;
use std::fs::{self, DirBuilder, File};
use std::io::{self, ErrorKind};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::forge::{is_on, is_plain};
use super::host_api::host_name;
use super::hosts::{literal_host, path_on_server};
use super::read::plain;
use super::repos;
use super::rule::Side;
use super::run::{Args, Cancel, Git, GitError, Kind, Options};
use super::sync::{SyncError, explain};
use crate::random::random_hex;
use crate::replacer::{Folder, rename};

/// How long a clone may take. The owner can stop it at any time.
const TIME_LIMIT: Duration = Duration::from_secs(60 * 60);

/// How much of Git's own line about a failure is shown.
const WHY: usize = 300;

/// Folder names that tools look for in the folders above the one they work in.
/// A repository of such a name would act on every project beside it.
const READ_FROM_ABOVE: [&str; 7] = [
    ".cargo",
    ".claude",
    ".hg",
    ".mise",
    ".mvn",
    ".venv",
    "node_modules",
];

/// What a clone is of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub side: Side,
    /// The folder it gets: the repository's name, without the owner.
    pub name: String,
    pub url: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Cloned {
    pub path: PathBuf,
    /// It names repositories inside it, which Rook does not fetch.
    pub has_submodules: bool,
}

/// Why there is no clone, for the owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloneError {
    BadName(String),
    ReadFromAbove(String),
    BadAddress,
    Taken(String),
    Folder(String),
    Stopped,
    Failed(String),
    /// And the folder it was cloned in is still there.
    Left {
        why: Box<CloneError>,
        folder: String,
    },
    /// And the folder it was cloned in is not where Rook made it.
    Lost {
        why: Box<CloneError>,
        folder: String,
    },
}

impl fmt::Display for CloneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CloneError::BadName(name) => write!(
                f,
                "Rook won't give a folder the name {name:?}, so nothing was cloned."
            ),
            CloneError::ReadFromAbove(name) => write!(
                f,
                "Rook won't make a folder called {name} in ~/Documents/Projects, so nothing was cloned. Some tools would treat it as settings for every project in there. To get this repository anyway, open a terminal in that folder and run “git clone <its address> another-name”."
            ),
            CloneError::BadAddress => write!(
                f,
                "The address of this repository is not one that Rook clones from, so nothing was cloned."
            ),
            CloneError::Taken(name) => write!(
                f,
                "{} is there already, so nothing was cloned. Rook never writes into what exists.",
                shown_folder(name)
            ),
            CloneError::Folder(why) => write!(
                f,
                "Rook can't use the folder ~/Documents/Projects, so nothing was cloned: {why}."
            ),
            CloneError::Stopped => write!(f, "Stopped. Nothing was cloned."),
            CloneError::Failed(why) => f.write_str(why),
            CloneError::Left { why, folder } => write!(
                f,
                "{why} The folder {} is still there, because Rook could not remove it safely: look at it, and remove it yourself.",
                shown_folder(folder)
            ),
            CloneError::Lost { why, folder } => {
                // Not `why`'s own words, which may say that nothing was cloned.
                let start = match &**why {
                    CloneError::Failed(said) => said.as_str(),
                    CloneError::Stopped => "Stopped.",
                    _ => "The clone did not finish.",
                };
                write!(
                    f,
                    "{start} Rook can't find its unfinished folder {} any more, so it could not remove it. If something moved it, what was cloned so far is still in it.",
                    shown_folder(folder)
                )
            }
        }
    }
}

/// A folder of the projects folder, as the owner knows it.
pub(super) fn shown_folder(name: &str) -> String {
    format!("~/Documents/Projects/{name}")
}

/// Why this can't be cloned now. `into_projects` asks it too.
pub fn check(home: &Path, from: &Source) -> Result<(), CloneError> {
    if !is_folder_name(&from.name) {
        return Err(CloneError::BadName(plain(&from.name, false)));
    }
    if is_read_from_above(&from.name) {
        return Err(CloneError::ReadFromAbove(from.name.clone()));
    }
    if !is_clone_address(from.side, &from.url) {
        return Err(CloneError::BadAddress);
    }
    if is_taken(&repos::projects(home).join(&from.name)) {
        return Err(CloneError::Taken(from.name.clone()));
    }
    Ok(())
}

/// Whether a server's name for a repository may be a folder's: it stays inside
/// the projects folder, and can't pass for an option or for Git's own folder.
fn is_folder_name(name: &str) -> bool {
    is_plain(name) && !name.starts_with('-') && !name.eq_ignore_ascii_case(".git")
}

fn is_read_from_above(name: &str) -> bool {
    let mut names = READ_FROM_ABOVE.iter();
    names.any(|read| name.eq_ignore_ascii_case(read))
}

/// Whether `url`, which a server chose, is an address of `side` that Rook
/// clones from: SSH, or for GitHub also HTTPS without a sign-in in it.
fn is_clone_address(side: Side, url: &str) -> bool {
    let is_side = is_on(side, &literal_host(url));
    let is_ssh = url.starts_with("ssh://") || !url.contains("://");
    let is_https = side == Side::GitHub && url.starts_with("https://") && !url.contains('@');
    // A part that starts with `-` could reach ssh or the server as an option.
    let may_be_option =
        path_on_server(url).is_none_or(|path| path.split('/').any(|part| part.starts_with('-')));
    let is_one_word = url.bytes().all(|b| b.is_ascii_graphic());
    is_one_word && is_side && (is_ssh || is_https) && !may_be_option
}

/// Whether anything has the name, also a link that leads nowhere. Not being
/// able to tell counts too.
fn is_taken(path: &Path) -> bool {
    !matches!(fs::symlink_metadata(path), Err(e) if e.kind() == ErrorKind::NotFound)
}

/// Clones into `~/Documents/Projects/<name>`, which must not exist. It is cloned
/// in a folder of its own first and then moved to its name, so that nothing is
/// written into, or removed from, what somebody else put there.
pub fn into_projects(
    git: &Git,
    home: &Path,
    from: &Source,
    cancel: &Cancel,
    progress: &mut dyn FnMut(&str),
) -> Result<Cloned, CloneError> {
    check(home, from)?;
    let folder = |e: io::Error| CloneError::Folder(e.to_string());
    let projects = repos::projects(home);
    fs::create_dir_all(&projects).map_err(folder)?;
    let projects = projects.canonicalize().map_err(folder)?;
    let own = OwnFolder::make(&projects).map_err(folder)?;
    let target = projects.join(&from.name);
    let cloned = clone_in(git, &own.path, from, cancel, progress)
        .and_then(|()| move_to(&own.path, &projects, &from.name, cancel));
    match cloned {
        Ok(()) => {
            // Empty now, and `rmdir` removes nothing else.
            let _ = fs::remove_dir(&own.path);
            let modules = fs::symlink_metadata(target.join(".gitmodules"));
            Ok(Cloned {
                has_submodules: modules.is_ok_and(|found| found.is_file()),
                path: target,
            })
        }
        Err(why) => Err(match own.remove() {
            Removal::Done => why,
            Removal::Left => CloneError::Left {
                why: Box::new(why),
                folder: own.name,
            },
            Removal::NotThere => CloneError::Lost {
                why: Box::new(why),
                folder: own.name,
            },
        }),
    }
}

/// What became of the folder of a clone that did not finish.
enum Removal {
    Done,
    Left,
    NotThere,
}

/// The folder that one clone makes for itself, under a name nobody can guess.
struct OwnFolder {
    name: String,
    path: PathBuf,
    /// Open for as long as the clone runs, so no other folder gets its number.
    made: File,
}

impl OwnFolder {
    fn make(projects: &Path) -> io::Result<OwnFolder> {
        let name = format!(".rook-clone-{}", random_hex::<16>()?);
        let path = projects.join(&name);
        DirBuilder::new().mode(0o700).create(&path)?;
        let made = File::open(&path)?;
        Ok(OwnFolder { name, path, made })
    }

    /// Removes the folder with all in it, only if its name still leads to the
    /// very folder that was made.
    fn remove(&self) -> Removal {
        let now = match fs::symlink_metadata(&self.path) {
            Ok(now) => now,
            Err(e) if e.kind() == ErrorKind::NotFound => return Removal::NotThere,
            Err(_) => return Removal::Left,
        };
        let is_it = self
            .made
            .metadata()
            .is_ok_and(|made| now.is_dir() && (now.dev(), now.ino()) == (made.dev(), made.ino()));
        if is_it && fs::remove_dir_all(&self.path).is_ok() {
            Removal::Done
        } else {
            Removal::Left
        }
    }
}

fn clone_in(
    git: &Git,
    folder: &Path,
    from: &Source,
    cancel: &Cancel,
    progress: &mut dyn FnMut(&str),
) -> Result<(), CloneError> {
    let options = Options {
        time_limit: TIME_LIMIT,
        cancel: Some(cancel.clone()),
        progress: Some(progress),
        ..Options::default()
    };
    let args = Args::clone_into(&from.url, &from.name);
    let done = git.run(folder, Kind::Change, &args, options);
    done.map(drop)
        .map_err(|error| failed(from.side, error, folder))
}

/// Moves the finished clone out of `own` to its name in `projects`, unless
/// something has taken that.
fn move_to(own: &Path, projects: &Path, name: &str, cancel: &Cancel) -> Result<(), CloneError> {
    // A stop can come after Git has ended.
    if cancel.is_cancelled() {
        return Err(CloneError::Stopped);
    }
    let open = |folder| Folder::open(folder, Path::new(""));
    // A plain rename would replace an empty folder.
    let moved = open(own).and_then(|from| {
        let name = OsStr::new(name);
        rename(&from, name, &open(projects)?, name, libc::RENAME_NOREPLACE)
    });
    moved.map_err(|e| match e.kind() {
        ErrorKind::AlreadyExists => CloneError::Taken(name.into()),
        _ => CloneError::Folder(e.to_string()),
    })
}

/// Git's failure in plain words, with no path of this PC.
fn failed(side: Side, error: GitError, folder: &Path) -> CloneError {
    let host = host_name(side);
    let why = match &error {
        GitError::Cancelled => return CloneError::Stopped,
        GitError::BadName(_) => return CloneError::BadAddress,
        GitError::BadPath(_) => {
            let why = "a `:` in the path above it stops Git's search from being fenced in";
            return CloneError::Folder(why.into());
        }
        GitError::TimedOut => "The clone took more than an hour, so Rook stopped it.".into(),
        GitError::SignInNeeded => format!(
            "{host} wants a sign-in, which Rook never asks for, so nothing was cloned. For GitHub over HTTPS, run `gh auth setup-git` in a terminal, then try again."
        ),
        GitError::Failed { message, .. } => {
            let message = message.clone();
            match explain(error) {
                SyncError::Offline(_) => {
                    format!("{host} can't be reached. Check the connection, then try again.")
                }
                SyncError::NoAccess(_) => {
                    // Forgejo is cloned over SSH only, and `gh` is GitHub's.
                    let https = if side == Side::GitHub {
                        "; over HTTPS, check `gh auth status`"
                    } else {
                        ""
                    };
                    format!(
                        "{host} did not give this repository to this PC. Over SSH, check `ssh-add -l` and the key on {host}{https}."
                    )
                }
                _ => format!("Git could not clone it: {}", reason(&message, folder)),
            }
        }
        other => other.to_string(),
    };
    CloneError::Failed(why)
}

/// The line of Git's that says what went wrong.
fn reason(message: &str, folder: &Path) -> String {
    if message.contains("No space left on device") {
        return "the disk is full.".into();
    }
    let line = message.lines().find_map(|line| {
        line.strip_prefix("fatal: ")
            .or_else(|| line.strip_prefix("error: "))
    });
    let Some(line) = line else {
        return "it gave no reason.".into();
    };
    let line = line.replace(&*folder.to_string_lossy(), "the new folder");
    plain(&line, false).chars().take(WHY).collect()
}

#[cfg(test)]
mod tests;
