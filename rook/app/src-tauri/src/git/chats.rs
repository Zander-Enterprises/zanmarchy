//! Between the Git page and the chats: a chat's repository, the chat of a
//! repository, and whether a model works where a Git action would. These only
//! look. No engine gets a Git tool.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use tauri::State;

use super::screen::{Desk, Problem, ProblemKind, id_of, off_main};
use crate::chat::Chats;
use crate::chat::folders::{FolderPick, WORKTREES, Worktree, worktree_of};
use crate::chat::view::ChatError;

/// Where to chat about a repository.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct RepositoryChat {
    /// The chat used last in its folder; none if there is none yet.
    pub session: Option<i64>,
    /// What to start one with.
    pub pick: FolderPick,
}

fn told(error: ChatError) -> Problem {
    Problem::other(error.message)
}

/// The ID of the repository that is the folder of this chat.
pub(crate) fn of_chat(
    repositories: &[PathBuf],
    chats: &Chats,
    session: i64,
) -> Result<String, Problem> {
    let folder = chats.project_folder(session).map_err(told)?;
    if !repositories.contains(&folder) {
        let message = format!(
            "{} is not a Git repository that Rook lists, so there is nothing to show on the Git page",
            folder.display()
        );
        return Err(Problem::new(ProblemKind::NoRepository, message));
    }
    Ok(id_of(&folder))
}

/// What starts a chat in this folder: a project directly in the projects folder
/// at `projects`, or one of the chats' worktrees.
fn pick_of(projects: &Path, repository: &Path) -> Option<FolderPick> {
    if repository.parent() == Some(projects) {
        let name = repository.file_name()?.to_str()?.to_string();
        return Some(FolderPick::Project { name });
    }
    let Worktree { project, name } = worktree_of(repository)?;
    let kept = projects.join(WORKTREES).join(&project).join(&name);
    (kept == repository).then_some(FolderPick::Worktree { project, name })
}

/// The chat for the repository at this real path.
pub(crate) fn of_repository(chats: &Chats, repository: &Path) -> Result<RepositoryChat, Problem> {
    let projects = chats.projects().map_err(told)?;
    let Some(pick) = pick_of(Path::new(&projects.real), repository) else {
        let message = "This repository is not directly in ~/Documents/Projects, \
                       so no chat can work in it";
        return Err(Problem::new(ProblemKind::Refused, message));
    };
    Ok(RepositoryChat {
        session: chats.newest_in(repository).map_err(told)?,
        pick,
    })
}

/// `of_chat`.
#[tauri::command]
pub async fn git_chat_repository(
    desk: State<'_, Arc<Desk>>,
    chats: State<'_, Arc<Chats>>,
    session: i64,
) -> Result<String, Problem> {
    let chats = Arc::clone(&chats);
    off_main(desk, move |tools| {
        of_chat(&tools.repositories()?, &chats, session)
    })
    .await
}

/// `of_repository`.
#[tauri::command]
pub async fn git_repository_chat(
    desk: State<'_, Arc<Desk>>,
    chats: State<'_, Arc<Chats>>,
    repository: String,
) -> Result<RepositoryChat, Problem> {
    let chats = Arc::clone(&chats);
    off_main(desk, move |tools| {
        of_repository(&chats, &tools.repository(&repository)?)
    })
    .await
}

/// `Chats::works_in`, for the warning before a Git action.
#[tauri::command]
pub async fn git_model_works(
    desk: State<'_, Arc<Desk>>,
    chats: State<'_, Arc<Chats>>,
    repository: String,
) -> Result<bool, Problem> {
    let chats = Arc::clone(&chats);
    off_main(desk, move |tools| {
        Ok(chats.works_in(&tools.repository(&repository)?))
    })
    .await
}

#[cfg(test)]
mod tests {
    use crate::engines::opencode;
    use crate::policy::Action;

    /// The real engine's tools read and write files. A Git action is none of
    /// them, so no engine can ask for one, with or without a card.
    #[test]
    fn no_engine_has_a_git_tool() {
        let offered: Vec<_> = opencode::TOOLS
            .iter()
            .map(|tool| (tool.name, tool.action))
            .collect();
        assert_eq!(offered, [("read", Action::Read), ("write", Action::Write)]);
    }
}
