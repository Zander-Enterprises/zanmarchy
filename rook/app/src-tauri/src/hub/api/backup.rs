//! The two steps of Back up now (docs/hub-api.md), the only requests of Rook's
//! that change the server. Neither is ever sent twice.

use serde_json::json;
use tauri::Url;

use super::answers::{self, Blocked, ConfirmAnswer, StartedAnswer, Step};
use super::values::{Confirmation, Id, Time};
use super::{Api, ApiError};

/// What became of a yes.
#[derive(Debug, PartialEq, Eq)]
pub enum Confirmed {
    /// The server took the request at this time, by its clock.
    Started(Time),
    Blocked(Blocked),
    /// The server no longer counted the confirmation: nothing started.
    NotCounted,
    /// The request may have arrived, and no answer says what came of it.
    Unknown,
}

impl Api<'_> {
    pub fn server_url(&self) -> &Url {
        &self.server
    }

    /// Step one, which starts nothing. The inner error is why the drive is
    /// blocked.
    pub fn ask_backup(&self, drive: &Id) -> Result<Result<ConfirmAnswer, Blocked>, ApiError> {
        let (status, body) = self.post(drive, &json!({}).to_string())??;
        self.still_saved()?;
        match answers::step::<ConfirmAnswer>(200, status, &body)? {
            // Never a card for another drive than the one asked about.
            Step::Took(answer) if answer.drive.id == *drive => Ok(Ok(answer)),
            Step::Blocked(why) => Ok(Err(why)),
            _ => Err(ApiError::Unexpected),
        }
    }

    /// Step two, only after the owner's yes. An error means that nothing
    /// started; whatever leaves that open is `Unknown`.
    pub fn confirm_backup(
        &self,
        drive: &Id,
        confirmation: &Confirmation,
    ) -> Result<Confirmed, ApiError> {
        let body = json!({ "confirmation": confirmation }).to_string();
        let answered = self.post(drive, &body)?.and_then(|(status, body)| {
            self.still_saved()?;
            answers::step::<StartedAnswer>(202, status, &body)
        });
        Ok(match answered {
            Ok(Step::Took(started)) if started.drive_id == *drive => {
                Confirmed::Started(started.requested_at)
            }
            Ok(Step::Took(_)) => Confirmed::Unknown,
            Ok(Step::Blocked(why)) => Confirmed::Blocked(why),
            Ok(Step::ConfirmationInvalid) => Confirmed::NotCounted,
            // Turned away at the door, or never sent.
            Err(
                error @ (ApiError::TokenRefused
                | ApiError::NotFound
                | ApiError::NoCurl
                | ApiError::Certificate),
            ) => return Err(error),
            Err(_) => Confirmed::Unknown,
        })
    }

    /// The outer error: nothing was sent. The inner one: it may have arrived.
    fn post(&self, drive: &Id, body: &str) -> Result<Result<(u16, Vec<u8>), ApiError>, ApiError> {
        let path = format!("/api/v1/drives/{}/backup", drive.as_str());
        let url = self.server.join(&path).map_err(|_| ApiError::Unexpected)?;
        // A connection that is gone gets no token.
        self.still_saved()?;
        Ok(self.curl.post(url.as_str(), &self.token, body))
    }
}
