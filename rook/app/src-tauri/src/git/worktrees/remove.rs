//! Removes a chat's worktree from the Git page, after a yes. The branch always
//! stays. The rules are in docs/rook-git.md.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::super::branch::title_of;
use super::super::read::{Marked, Name, Reader, failed, hex, plain};
use super::super::run::{Args, Git, GitError, Options};
use super::super::screen::{Problem, ProblemKind, id_of};
use crate::chat::Chats;
use crate::chat::folders::{Worktree, check_project, worktree_of};
use crate::chat::view::ChatError;
use crate::confirm::{Action, Confirmations, Dangerous, State};

/// How many ignored files and folders the question names.
const SHOWN_IGNORED: usize = 20;
/// Large ignored folders take long to delete, and a Git that is stopped leaves
/// them half gone.
const REMOVE_LIMIT: Duration = Duration::from_secs(10 * 60);

/// A chat's worktree.
#[derive(Debug)]
pub(crate) struct Tree {
    home: PathBuf,
    folder: PathBuf,
    /// The project's own checkout, which the removal runs from.
    project: PathBuf,
    names: Worktree,
}

/// What the owner is asked before a worktree goes.
#[derive(Debug, Serialize)]
pub struct Asked {
    pub token: String,
    pub project: String,
    pub name: String,
    pub branch: String,
    /// The last commit's title.
    pub title: String,
    /// The first ignored files and folders, which are deleted for good.
    pub ignored: Vec<String>,
    /// How many more there are.
    pub more: usize,
}

#[derive(Debug, Serialize)]
pub struct Removed {
    /// The ID of the project's own repository.
    pub repository: String,
    /// The branch, which stays.
    pub branch: String,
}

/// What a look at the worktree found.
struct Facts {
    branch: Name,
    commit: String,
    ignored: Vec<Name>,
}

/// The chat's worktree at `repository`, a real path, or why it is none.
pub(crate) fn tree_of(home: &Path, repository: &Path) -> Result<Tree, Problem> {
    let names = worktree_of(repository).ok_or_else(not_one)?;
    let projects = repository.ancestors().nth(3).ok_or_else(not_one)?;
    // A link elsewhere can lead to a real one.
    let real = repository.canonicalize().map_err(Problem::other)?;
    if real != repository {
        return Err(not_one());
    }
    check_project(home, repository, &real).map_err(told)?;
    Ok(Tree {
        home: home.into(),
        folder: repository.into(),
        project: projects.join(&names.project),
        names,
    })
}

fn not_one() -> Problem {
    refused("This is not a chat's worktree, so Rook does not remove it.")
}

fn refused(why: impl Into<String>) -> Problem {
    Problem::new(ProblemKind::Refused, why)
}

fn told(error: ChatError) -> Problem {
    refused(error.message)
}

/// Everything that must hold before the question, and again before the removal.
fn look(git: &Git, tree: &Tree) -> Result<Facts, Problem> {
    tree_of(&tree.home, &tree.folder)?;
    let reader = Reader::new(git, &tree.folder);
    if reader
        .git_folder()?
        .join("locked")
        .symlink_metadata()
        .is_ok()
    {
        return Err(refused(
            "This worktree is locked. Unlock it with `git worktree unlock` in a terminal first.",
        ));
    }
    let status = reader.status()?;
    if let Some(operation) = status.operation {
        return Err(refused(format!(
            "A {operation} is half finished here: finish or stop it first."
        )));
    }
    // Commits made on no branch would be left with nothing that names them.
    let Some(branch) = status.branch else {
        return Err(refused(
            "HEAD is on no branch here, so commits could be lost. Switch to a branch first.",
        ));
    };
    let Some(commit) = status.commit else {
        return Err(refused(
            "The branch here has no commit yet, so it would not stay. Commit first.",
        ));
    };
    if let Some(marked) = reader.marked()?.first() {
        return Err(refused(advice(&reader, marked)?));
    }
    if status.total > 0 {
        let files = match status.total {
            1 => "1 file has".to_string(),
            many => format!("{many} files have"),
        };
        return Err(refused(format!(
            "{files} changes that are not committed, or are not tracked. Commit, stash or remove \
             them first."
        )));
    }
    Ok(Facts {
        branch,
        commit,
        ignored: ignored(&reader)?,
    })
}

/// How to take the mark off a file, for Git to look at it again.
fn advice(reader: &Reader<'_>, marked: &Marked) -> Result<String, GitError> {
    // A sparse checkout marks what it leaves out. Without the mark, such a file
    // would count as deleted.
    let sparse = reader.settings("^core\\.sparsecheckout$")?;
    if marked.is_skipped && sparse.last().is_some_and(|(_, on)| on == "true") {
        return Ok(
            "Rook can't remove a sparse worktree. Run `git sparse-checkout disable` in it first, \
             which brings its files back."
                .into(),
        );
    }
    // `git update-index` takes one mark off at a time.
    let commands: Vec<&str> = [
        (
            marked.is_assumed,
            "`git update-index --no-assume-unchanged`",
        ),
        (marked.is_skipped, "`git update-index --no-skip-worktree`"),
    ]
    .into_iter()
    .filter_map(|(is_set, command)| is_set.then_some(command))
    .collect();
    Ok(format!(
        "Git was told not to look at {}, so changes in it could be lost without a word. Run {} \
         on it in a terminal first.",
        marked.name.shown(),
        commands.join(" and then ")
    ))
}

/// The ignored files, and the folders that hold nothing else.
fn ignored(reader: &Reader<'_>) -> Result<Vec<Name>, GitError> {
    let args = Args::new("status")
        .opt("--porcelain=v1")
        .opt("-z")
        .opt("--ignored=traditional")
        .opt("--untracked-files=normal");
    let answer = reader.read(&args)?;
    let entries = answer.split(|&byte| byte == 0);
    Ok(entries
        .filter_map(|entry| entry.strip_prefix(b"!! "))
        .map(Name::new)
        .collect())
}

fn action(tree: &Tree) -> Action {
    Action {
        kind: Dangerous::RemoveWorktree,
        target: hex(tree.folder.as_os_str().as_encoded_bytes()),
    }
}

/// The branch, its commit and every ignored name: with another one, the owner is
/// asked again.
fn state_of(facts: &Facts) -> State {
    let mut ignored = Sha256::new();
    for name in &facts.ignored {
        ignored.update(name.bytes());
        ignored.update([0]);
    }
    State::new(&[
        ("branch", &hex(facts.branch.bytes())),
        ("commit", &facts.commit),
        ("ignored", &hex(&ignored.finalize())),
    ])
}

/// The question for the owner. Changes nothing.
pub(crate) fn ask(
    git: &Git,
    confirmations: &Confirmations,
    chats: &Chats,
    tree: &Tree,
) -> Result<Asked, Problem> {
    chats.idle_in(&tree.folder).map_err(told)?;
    let facts = look(git, tree)?;
    let title = Args::new("log")
        .opt("-1")
        .opt("--no-show-signature")
        .opt("--format=%s")
        .name(&facts.commit);
    let title = title_of(&Reader::new(git, &tree.folder).read_line(&title)?);
    let question = confirmations
        .ask(&tree.project, action(tree), state_of(&facts), String::new())
        .map_err(Problem::other)?;
    let shown = facts.ignored.iter().take(SHOWN_IGNORED);
    Ok(Asked {
        token: question.token,
        project: tree.names.project.clone(),
        name: tree.names.name.clone(),
        branch: facts.branch.shown(),
        title: plain(&title, false),
        ignored: shown.map(Name::shown).collect(),
        more: facts.ignored.len().saturating_sub(SHOWN_IGNORED),
    })
}

/// What is there after a removal that failed. Git can forget a worktree that it
/// deleted only in part.
fn left_of(tree: &Tree) -> String {
    let folder = plain(&tree.folder.to_string_lossy(), false);
    if tree_of(&tree.home, &tree.folder).is_ok() {
        return format!("The folder {folder} is still there, with all that Git had not deleted");
    }
    format!(
        "What Git had not deleted is still in {folder}, which is no longer a worktree: look in it \
         and delete it yourself"
    )
}

/// Removes the worktree, at the owner's yes to the question with `token`. Git
/// removes it without `--force`, and Rook deletes nothing itself.
pub(crate) fn remove(
    git: &Git,
    confirmations: &Confirmations,
    chats: &Chats,
    tree: &Tree,
    token: &str,
) -> Result<Removed, Problem> {
    // Held until Git is done, so no chat starts work in the folder meanwhile.
    let _claim = chats.claim_folder(&tree.folder).map_err(told)?;
    let (mut no, mut branch) = (None, String::new());
    // As `copies::change` does it: no hook runs.
    let args = Args::new("worktree")
        .opt("remove")
        .path(&tree.folder)
        .in_a_jobs_copy()
        .sees_untracked();
    let options = Options {
        time_limit: REMOVE_LIMIT,
        ..Options::default()
    };
    let removed = git.change_confirmed(
        &tree.project,
        confirmations,
        Some(token),
        &action(tree),
        |git| match look(git, tree) {
            Ok(facts) => {
                branch = facts.branch.shown();
                Ok(state_of(&facts))
            }
            Err(problem) => {
                no = Some(problem);
                Err(failed("refused"))
            }
        },
        &args,
        options,
    );
    if let Some(problem) = no {
        return Err(problem);
    }
    match removed {
        Ok(_) => {}
        Err(error @ (GitError::Refused(_) | GitError::Busy)) => return Err(error.into()),
        // Git can fail after the folder is gone, which is a removal all the same.
        Err(error) if tree.folder.symlink_metadata().is_ok() => {
            return Err(Problem::other(format!(
                "{error} {}, and the branch {branch} stays.",
                left_of(tree)
            )));
        }
        Err(_) => {}
    }
    Ok(Removed {
        repository: id_of(&tree.project),
        branch,
    })
}
