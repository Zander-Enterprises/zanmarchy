//! A worktree of its own for a chat: a branch named after the task, checked out
//! below `~/Documents/Projects/.rook-worktrees`. See docs/rook-chat.md.

use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::branch::{commit_at, title_of};
use super::copies::change;
use super::read::{Name, Reader};
use super::repos::{common_dir, noted_default, reaches_dotfiles};
use super::run::{Args, Git, GitError};
use crate::chat::folders::WORKTREES;

pub mod remove;
#[cfg(test)]
mod tests;

/// The longest name made from the owner's words.
const MAX_NAME: usize = 40;
/// The last number tried after a name that is taken.
const LAST_NUMBER: u32 = 99;

/// What a new worktree starts from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Start {
    pub branch: String,
    /// The last commit's title, safe to show.
    pub title: String,
    #[serde(skip)]
    pub commit: String,
}

/// A worktree and branch that `make` made.
#[derive(Debug)]
pub struct Made {
    pub name: String,
    repo: PathBuf,
    folder: PathBuf,
    branch: String,
    commit: String,
}

impl Made {
    /// Removes the worktree and its branch again, as long as nothing was done
    /// with them. Git's plain remove refuses a folder with changes.
    pub fn undo(&self, git: &Git) -> Result<(), String> {
        let kept = |why: String| {
            let folder = self.folder.display();
            format!("{folder} and its branch {} were kept: {why}", self.branch)
        };
        let reader = Reader::new(git, &self.repo);
        let branch = branch_ref(&self.branch);
        let now = commit_at(&reader, &Name::new(branch.as_bytes()));
        let now = now.map_err(|error| kept(error.to_string()))?;
        if now.is_some_and(|now| now != self.commit) {
            return Err(kept("the branch has moved on".into()));
        }
        if self.folder.join(".git").exists() {
            let remove = Args::new("worktree").opt("remove").path(&self.folder);
            change(git, &self.repo, remove).map_err(|error| kept(error.to_string()))?;
        }
        // Only an empty one: what Git left of a checkout stays.
        match fs::remove_dir(&self.folder) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                return Err(kept(error.to_string()));
            }
            _ => {}
        }
        // Only while it is at the commit it began at.
        let delete = Args::new("update-ref")
            .opt("-d")
            .name(branch)
            .name(&self.commit);
        change(git, &self.repo, delete).map_err(|error| kept(error.to_string()))?;
        Ok(())
    }
}

fn branch_ref(branch: &str) -> String {
    format!("refs/heads/{branch}")
}

/// The name of a worktree and its branch, from the owner's words: ASCII letters
/// and digits, with one `-` for everything between them.
fn slug(task: &str) -> String {
    let words = task.split(|c: char| !c.is_ascii_alphanumeric());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    let mut name = words.join("-").to_ascii_lowercase();
    if name.len() > MAX_NAME {
        // At the last `-` that fits, or else in the middle of a long word.
        let end = name[..=MAX_NAME].rfind('-').unwrap_or(MAX_NAME);
        name.truncate(end);
    }
    if name.is_empty() {
        return "task".into();
    }
    name
}

/// The `number`th name to try for `base`. A team job's branch is
/// `rook/job-<number>`, so no name has that form.
fn numbered(base: &str, number: u32) -> String {
    let name = match number {
        1 => base.to_string(),
        _ => format!("{base}-{number}"),
    };
    let is_a_jobs = name
        .strip_prefix("job-")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()));
    match is_a_jobs {
        true => format!("task-{name}"),
        false => name,
    }
}

/// The local default branch of the repository `repo`, which a new worktree
/// starts from. It asks no server.
pub fn start(git: &Git, home: &Path, repo: &Path) -> Result<Start, String> {
    let shared = common_dir(repo)
        .ok_or("this project is not a Git repository, so it can have no worktree")?;
    if reaches_dotfiles(home, repo, &shared) {
        return Err(
            "Rook makes no worktree of a repository that reaches ~/dotfiles, as the desktop is \
             linked to it"
                .into(),
        );
    }
    let name = repo.file_name().unwrap_or_default();
    if name.as_encoded_bytes().contains(&b':') {
        return Err(
            "this project has a `:` in its name, and Rook can't work with Git in a folder below \
             one, so it makes no worktree of it"
                .into(),
        );
    }
    let reader = Reader::new(git, repo);
    let told = |error: GitError| error.to_string();
    // Git would fetch the missing files while it checks them out.
    let partial = reader.settings(r"^(extensions\.partialclone|remote\..*\.promisor)$");
    if !partial.map_err(told)?.is_empty() {
        return Err(
            "this project holds only part of its repository (a partial clone), so Rook makes no \
             worktree of it: it would have to download files"
                .into(),
        );
    }
    let noted = noted_default(git, repo, "origin");
    let names = match &noted {
        Some(noted) => vec![noted.as_str()],
        None => vec!["main", "master"],
    };
    for branch in &names {
        let whole = Name::new(branch_ref(branch).as_bytes());
        let Some(commit) = commit_at(&reader, &whole).map_err(told)? else {
            continue;
        };
        let title = Args::new("log")
            .opt("-1")
            .opt("--no-show-signature")
            .opt("--format=%s")
            .name(&commit);
        return Ok(Start {
            branch: branch.to_string(),
            title: title_of(&reader.read_line(&title).map_err(told)?),
            commit,
        });
    }
    if reader.head().map_err(told)?.is_none() {
        return Err("this project has no commit yet, so there is nothing to start from".into());
    }
    let names = names.join(" or ");
    Err(format!(
        "this project has no local branch {names}, so there is nothing to start from"
    ))
}

/// Makes a worktree of `project` below `projects`, the real path of the projects
/// folder, on a new branch named after `task`. No hook runs, and the owner's own
/// checkout stays as it is.
pub fn make(
    git: &Git,
    home: &Path,
    projects: &Path,
    project: &str,
    task: &str,
) -> Result<Made, String> {
    let repo = projects.join(project);
    let start = start(git, home, &repo)?;
    let kept = projects.join(WORKTREES);
    private_dir(&kept)?;
    let kept = kept.join(project);
    private_dir(&kept)?;
    let base = slug(task);
    for number in 1..=LAST_NUMBER {
        let name = numbered(&base, number);
        if let Some(made) = try_name(git, &repo, &kept, name, &start)? {
            return Ok(made);
        }
    }
    Err(format!(
        "the names {base} to {base}-{LAST_NUMBER} are all taken, so say the task in other words"
    ))
}

/// Makes the worktree `name` in `kept`, or nothing if the name is taken.
fn try_name(
    git: &Git,
    repo: &Path,
    kept: &Path,
    name: String,
    start: &Start,
) -> Result<Option<Made>, String> {
    let branch = format!("rook/{name}");
    check_branch(git, repo, &branch)?;
    if is_taken(git, repo, &branch)? {
        return Ok(None);
    }
    // Making the folder claims the name: of two starts, one gets it.
    let folder = kept.join(&name);
    match fs::DirBuilder::new().mode(0o700).create(&folder) {
        Err(error) if error.kind() == ErrorKind::AlreadyExists => return Ok(None),
        Err(error) => return Err(cant_make(&folder, &error)),
        Ok(()) => {}
    }
    // Only if there is no such branch, so that an undo never takes another's.
    let none = "0".repeat(start.commit.len());
    let create = Args::new("update-ref")
        .name(branch_ref(&branch))
        .name(&start.commit)
        .name(none);
    if let Err(error) = change(git, repo, create) {
        drop(fs::remove_dir(&folder));
        return match is_taken(git, repo, &branch)? {
            true => Ok(None),
            false => Err(error.to_string()),
        };
    }
    let made = Made {
        name,
        repo: repo.into(),
        folder,
        branch,
        commit: start.commit.clone(),
    };
    let add = Args::new("worktree")
        .opt("add")
        .opt("--quiet")
        .path(&made.folder)
        .path(&made.branch);
    let Err(error) = change(git, repo, add) else {
        return Ok(Some(made));
    };
    Err(match made.undo(git) {
        Ok(()) => error.to_string(),
        Err(kept) => format!("{error} {kept}"),
    })
}

/// Git's own check of a branch's name.
fn check_branch(git: &Git, repo: &Path, branch: &str) -> Result<(), String> {
    let check = Args::new("check-ref-format").opt("--branch").name(branch);
    let taken = Reader::new(git, repo).read_line(&check);
    match taken.map_err(|error| error.to_string())? == branch.as_bytes() {
        true => Ok(()),
        false => Err(format!("Git doesn't take {branch:?} as a branch's name")),
    }
}

/// Whether there is such a branch, or one in a folder of that name.
fn is_taken(git: &Git, repo: &Path, branch: &str) -> Result<bool, String> {
    let list = Args::new("for-each-ref")
        .opt("--format=%(refname)")
        .name(branch_ref(branch));
    let found = Reader::new(git, repo).read(&list);
    Ok(!found.map_err(|error| error.to_string())?.is_empty())
}

/// Makes a folder for the worktrees. A link or a file in its place is never
/// followed or replaced.
fn private_dir(folder: &Path) -> Result<(), String> {
    match fs::DirBuilder::new().mode(0o700).create(folder) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() != ErrorKind::AlreadyExists => Err(cant_make(folder, &error)),
        Err(_) if folder.symlink_metadata().is_ok_and(|meta| meta.is_dir()) => Ok(()),
        Err(_) => Err(format!(
            "{} is a link or a file and no folder, so Rook makes no worktree there",
            folder.display()
        )),
    }
}

fn cant_make(folder: &Path, error: &std::io::Error) -> String {
    format!("Rook can't make {}: {error}", folder.display())
}
