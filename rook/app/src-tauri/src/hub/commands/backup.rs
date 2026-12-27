//! Back up now for the window: a question, and the owner's yes to it. Only the
//! main window may call these, and nothing else in Rook does.

use std::sync::PoisonError;

use serde::Serialize;
use tauri::{State, Url};

use super::super::api::answers::Blocked;
use super::super::api::backup::Confirmed;
use super::super::api::values::{Confirmation, Id, Time};
use super::super::api::{Api, ApiError};
use super::{Hub, refusal};
use crate::confirm::{Action, Dangerous, Refused, State as Seen};

const BACKING_UP: &str = "Back up now starts your server's backup to one drive.";

const REPLACED: &str = "A newer question replaced that one; please ask again.";

/// The newest question: Rook's token for the yes, and what that yes sends where.
pub(super) struct Asked {
    token: String,
    server: Url,
    confirmation: Confirmation,
}

/// What the window gets when it asks.
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Question {
    /// `token` goes back to `hub_back_up`, once.
    Question {
        token: String,
        name: String,
        last_good_at: Option<Time>,
    },
    Blocked {
        blocked: Blocked,
    },
}

/// What the window gets for a yes. A rejection instead means nothing started.
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Answered {
    Started {
        requested_at: Time,
    },
    Blocked {
        blocked: Blocked,
    },
    /// The yes came after Rook's time to answer: nothing was sent.
    TooLate,
    /// The server no longer counted the yes, for a reason it doesn't give.
    NotCounted,
    Unknown,
}

/// What a yes is for. After another connect it no longer counts.
fn backing_up(connects: u64, drive: &Id) -> (Action, Seen) {
    let action = Action {
        kind: Dangerous::BackUpNow,
        target: drive.as_str().to_string(),
    };
    (action, Seen::new(&[("connects", &connects.to_string())]))
}

/// Asks the server, which starts nothing yet, and returns Rook's own question.
#[tauri::command(async)]
pub async fn hub_ask_backup(hub: State<'_, Hub>, drive: Id) -> Result<Question, String> {
    let (connects, files) = {
        let (connects, files) = hub.files()?;
        (*connects, files.clone())
    };
    let (curl, wanted) = (hub.curl, drive.clone());
    let asked = tauri::async_runtime::spawn_blocking(move || {
        let api = Api::over(&files, curl())?;
        let answer = api.ask_backup(&wanted)?;
        Ok::<_, ApiError>((api.server_url().clone(), answer))
    })
    .await;
    let (server, answer) = asked
        .map_err(|_| "Rook made a mistake; try it again".to_string())?
        .map_err(|error| error.to_string())?;
    let answer = match answer {
        Ok(answer) => answer,
        Err(blocked) => return Ok(Question::Blocked { blocked }),
    };
    let (action, seen) = backing_up(connects, &drive);
    let (_turn, files) = hub.files()?;
    let question = hub
        .confirmations
        .ask(files.switch(), action, seen, BACKING_UP.to_string())
        .map_err(|error| error.to_string())?;
    *hub.backup.lock().unwrap_or_else(PoisonError::into_inner) = Some(Asked {
        token: question.token.clone(),
        server,
        confirmation: answer.confirmation,
    });
    Ok(Question::Question {
        token: question.token,
        name: answer.drive.name.as_str().to_string(),
        last_good_at: answer.drive.last_good_at,
    })
}

/// The owner's yes: sends the server's confirmation back, once.
#[tauri::command(async)]
pub async fn hub_back_up(
    hub: State<'_, Hub>,
    drive: Id,
    confirmation: String,
) -> Result<Answered, String> {
    let (asked, files) = {
        let (connects, files) = hub.files()?;
        let (action, seen) = backing_up(*connects, &drive);
        let checked = hub
            .confirmations
            .check(Some(&confirmation), files.switch(), &action, &seen);
        if checked == Err(Refused::Expired) {
            return Ok(Answered::TooLate);
        }
        checked.map_err(refusal)?;
        // Only the newest question holds what a yes sends.
        let asked = hub
            .backup
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take_if(|asked| asked.token == confirmation)
            .ok_or(REPLACED)?;
        (asked, files.clone())
    };
    let curl = hub.curl;
    let sent = tauri::async_runtime::spawn_blocking(move || {
        let api = Api::over(&files, curl())?;
        // A hand edit of the saved connection isn't counted as a connect.
        if *api.server_url() != asked.server {
            return Err(ApiError::Changed);
        }
        api.confirm_backup(&drive, &asked.confirmation)
    })
    .await;
    // A thread that died may have sent it.
    let confirmed = sent
        .unwrap_or(Ok(Confirmed::Unknown))
        .map_err(|error| error.to_string())?;
    Ok(match confirmed {
        Confirmed::Started(requested_at) => Answered::Started { requested_at },
        Confirmed::Blocked(blocked) => Answered::Blocked { blocked },
        Confirmed::NotCounted => Answered::NotCounted,
        Confirmed::Unknown => Answered::Unknown,
    })
}

#[cfg(test)]
mod tests;
