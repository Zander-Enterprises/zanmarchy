//! Between the Git page and the chats: a chat's repository, the chat of a
//! repository, and whether a model works where a Git action would. These only
//! look. No engine gets a Git tool.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use tauri::State;

use super::screen::{Desk, Problem, ProblemKind, id_of, off_main};
use crate::chat::Chats;
use crate::chat::view::ChatError;

/// Where to chat about a repository.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct RepositoryChat {
    /// The chat used last in its folder; none if there is none yet.
    pub session: Option<i64>,
    /// The folder's name among the projects, to start one.
    pub project: String,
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

/// The chat for the repository at this real path. A chat works only in a folder
/// directly in the projects folder.
pub(crate) fn of_repository(chats: &Chats, repository: &Path) -> Result<RepositoryChat, Problem> {
    let projects = chats.projects().map_err(told)?;
    let name = repository.file_name().and_then(|name| name.to_str());
    let is_project = repository.parent() == Some(Path::new(&projects.real));
    let Some(project) = name.filter(|_| is_project) else {
        let message = "This repository is not directly in ~/Documents/Projects, \
                       so no chat can work in it";
        return Err(Problem::new(ProblemKind::Refused, message));
    };
    Ok(RepositoryChat {
        session: chats.newest_in(repository).map_err(told)?,
        project: project.to_string(),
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
