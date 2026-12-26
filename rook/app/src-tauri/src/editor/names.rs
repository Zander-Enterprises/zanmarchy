//! Every file of a project by name, for opening one without the tree. Folders
//! are judged by the rules that listing one uses.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;

use super::{Editor, owner};
use crate::git::run::{Args, Git, Kind, Options};
use crate::policy::{DenyList, Policy};
use crate::store::SessionId;

/// How far one walk goes before it stops and says that the list was cut.
#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub(super) files: usize,
    /// Folders below the project; its own files are at depth 0.
    pub(super) depth: usize,
    pub(super) time: Duration,
}

const LIMITS: Limits = Limits {
    files: 20_000,
    depth: 32,
    time: Duration::from_secs(5),
};

/// The longest Git may take to say what it ignores.
const GIT_TIME: Duration = Duration::from_secs(3);

/// Left out where Git can't say what it ignores: built and downloaded files.
const BUILT: [&str; 2] = ["node_modules", "target"];

/// Paths from the project's folder, the shallow ones first.
#[derive(Debug, Default, Serialize)]
pub struct Names {
    pub files: Vec<String>,
    /// A limit was reached or a folder couldn't be read, so files are missing.
    pub cut: bool,
}

impl Editor {
    /// The files of the session's project that `list` would show as openable.
    pub fn files(&self, session: i64) -> Result<Names, String> {
        self.files_within(session, LIMITS)
    }

    pub(super) fn files_within(&self, session: i64, limits: Limits) -> Result<Names, String> {
        let session = self.session(SessionId(session))?;
        let policy = Policy::new(&self.desk.var).map_err(owner)?;
        let project = self.project_folder(&policy, &session.folder)?;
        let ignored = ignored_by_git(&project);
        walk(&policy, &project, ignored.as_ref(), limits)
    }
}

/// What Git ignores below `project`, a folder as `name/`. None if Git can't
/// say: no repository, settings Rook won't run Git with, or too much to tell.
fn ignored_by_git(project: &Path) -> Option<HashSet<String>> {
    let args = Args::new("ls-files")
        .opt("-z")
        .opt("--others")
        .opt("--ignored")
        .opt("--exclude-standard")
        .opt("--directory");
    let mut options = Options::default();
    options.time_limit = GIT_TIME;
    let answer = Git::find()
        .ok()?
        .run(project, Kind::Read, &args, options)
        .ok()?;
    let ignored: HashSet<String> = answer
        .stdout
        .split(|byte| *byte == 0)
        .filter_map(|name| std::str::from_utf8(name).ok())
        .map(str::to_owned)
        .collect();
    // `./` is a project that a repository around it ignores as a whole.
    (!ignored.contains("./")).then_some(ignored)
}

/// Walks the project breadth first. A folder that a link leads to is not
/// entered: what is inside the project is met where it really is.
fn walk(
    policy: &Policy,
    project: &Path,
    ignored: Option<&HashSet<String>>,
    limits: Limits,
) -> Result<Names, String> {
    let started = Instant::now();
    let mut found = Names::default();
    let mut deny_list = DenyList::default();
    let mut waiting = VecDeque::from([(PathBuf::new(), 0)]);
    while let Some((folder, depth)) = waiting.pop_front() {
        if started.elapsed() >= limits.time {
            found.cut = true;
            break;
        }
        let judged = match policy.editor_folder_in_walk(project, &folder, &mut deny_list) {
            Ok(judged) => judged,
            Err(refusal) if folder.as_os_str().is_empty() => return Err(owner(refusal)),
            Err(_) => {
                found.cut = true;
                continue;
            }
        };
        let Ok(entries) = judged.read() else {
            found.cut = true;
            continue;
        };
        let mut files = Vec::new();
        let mut folders = Vec::new();
        for entry in entries {
            if started.elapsed() >= limits.time || files.len() > limits.files {
                found.cut = true;
                break;
            }
            let Ok(entry) = entry else {
                found.cut = true;
                continue;
            };
            let name = entry.file_name();
            if name == ".git" {
                continue;
            }
            let checked = judged.check(&name);
            let Some(name) = name.to_str().filter(|_| !checked.refused) else {
                continue;
            };
            let path = folder.join(name);
            let Some(shown) = path.to_str() else {
                continue;
            };
            let is_link = entry.file_type().is_ok_and(|kind| kind.is_symlink());
            if is_left_out(ignored, shown, name, checked.is_folder) {
                continue;
            }
            if !checked.is_folder {
                files.push(shown.to_owned());
            } else if !is_link {
                folders.push(path);
            }
        }
        files.sort();
        folders.sort();
        let room = limits.files - found.files.len();
        found.cut |= files.len() > room;
        found.files.extend(files.into_iter().take(room));
        if depth >= limits.depth {
            found.cut |= !folders.is_empty();
            continue;
        }
        waiting.extend(folders.into_iter().map(|path| (path, depth + 1)));
    }
    Ok(found)
}

/// Whether an entry is one Git ignores or, without Git's word, a built one.
fn is_left_out(ignored: Option<&HashSet<String>>, path: &str, name: &str, is_folder: bool) -> bool {
    let Some(ignored) = ignored else {
        return is_folder && BUILT.contains(&name);
    };
    if is_folder {
        return ignored.contains(&format!("{path}/"));
    }
    ignored.contains(path)
}
