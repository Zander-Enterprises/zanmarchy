//! The team's jobs in the app: the commands for the window, and what jobs get
//! from the chats, the Git screen and the runtime. The commands only pass on,
//! off the main thread.

use std::sync::Arc;

use serde::Serialize;
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};

use super::agent;
use super::jobs::{Desk, JobView, Jobs, Models, Order};
use crate::chat::Chats;
use crate::engines::chosen;
use crate::git::screen;
use crate::runtime::Runtime;

/// Every change of the job is sent to the window under this name.
pub const JOB_EVENT: &str = "rook://job";

/// Holds the one job, and stops it when Rook exits.
pub fn plugin<R: tauri::Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new("rook-team")
        .setup(|app, _| {
            app.manage(Arc::new(Jobs::new(desk(app))));
            Ok(())
        })
        .on_event(|app, event| {
            if let RunEvent::Exit = event {
                app.state::<Arc<Jobs>>().stop();
            }
        })
        .build()
}

fn desk<R: tauri::Runtime>(app: &AppHandle<R>) -> Desk {
    let (engine, chats, git, words, tell) = (
        app.clone(),
        app.clone(),
        app.clone(),
        app.clone(),
        app.clone(),
    );
    let agents = agent::Desk::new(
        move |model| {
            chosen::for_chat(&engine.state::<Arc<Runtime>>(), Some(model))
                .map_err(|error| error.to_string())
        },
        |name| std::env::var_os(name),
        move || chats.state::<Arc<Chats>>().is_answering(),
    );
    Desk {
        agents,
        git: Box::new(move || {
            let tools = git.state::<Arc<screen::Desk>>().tools();
            tools
                .map(|tools| Arc::clone(&tools.git))
                .map_err(|problem| problem.message)
        }),
        words: Box::new(move || {
            let words = words.state::<Arc<Chats>>().own_words();
            words.map_err(|error| error.message)
        }),
        // Fails only while the window closes, when nobody looks.
        tell: Box::new(move |view| drop(tell.emit(JOB_EVENT, view))),
    }
}

/// Why a command did not do it, in words for the owner.
#[derive(Debug, Serialize)]
pub struct Problem {
    message: String,
}

impl<T: Into<String>> From<T> for Problem {
    fn from(message: T) -> Problem {
        Problem {
            message: message.into(),
        }
    }
}

/// The job, and the models of the last one.
#[derive(Serialize)]
pub struct TeamView {
    job: Option<JobView>,
    models: Option<Models>,
}

pub(crate) async fn off_main<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Problem> + Send + 'static,
) -> Result<T, Problem> {
    let done = tauri::async_runtime::spawn_blocking(work).await;
    done.unwrap_or_else(|_| Err("Rook made a mistake; try it again".into()))
}

#[tauri::command]
pub async fn job_look(
    jobs: State<'_, Arc<Jobs>>,
    chats: State<'_, Arc<Chats>>,
) -> Result<TeamView, Problem> {
    let (jobs, chats) = (Arc::clone(&jobs), Arc::clone(&chats));
    off_main(move || {
        let models = chats.team_models().map_err(|error| error.message)?;
        let job = jobs.look();
        Ok(TeamView { job, models })
    })
    .await
}

/// Begins a job in the project of this name, and remembers its models.
#[tauri::command]
pub async fn job_start(
    jobs: State<'_, Arc<Jobs>>,
    chats: State<'_, Arc<Chats>>,
    git: State<'_, Arc<screen::Desk>>,
    project: String,
    asked: String,
    models: Models,
) -> Result<Option<JobView>, Problem> {
    let (jobs, chats, git) = (Arc::clone(&jobs), Arc::clone(&chats), Arc::clone(&git));
    off_main(move || {
        let folder = chats.folder_of_project(&project);
        let folder = folder.map_err(|error| error.message)?;
        let tools = git.tools().map_err(|problem| problem.message)?;
        let repo = tools.repository_at(&folder);
        let repo = repo.map_err(|problem| problem.message)?;
        let order = Order {
            project,
            repo,
            asked,
            models: models.clone(),
        };
        jobs.start(order)?;
        // The job runs already, so a choice that isn't remembered stops nothing.
        drop(chats.set_team_models(&models));
        Ok(jobs.look())
    })
    .await
}

#[tauri::command]
pub async fn job_pause(jobs: State<'_, Arc<Jobs>>, paused: bool) -> Result<(), Problem> {
    let jobs = Arc::clone(&jobs);
    off_main(move || {
        jobs.pause(paused);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn job_stop(jobs: State<'_, Arc<Jobs>>) -> Result<(), Problem> {
    let jobs = Arc::clone(&jobs);
    off_main(move || {
        jobs.stop();
        Ok(())
    })
    .await
}
