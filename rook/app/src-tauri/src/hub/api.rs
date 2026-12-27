//! Rook's one way to the server API (docs/hub-api.md). It reads, and writes only
//! for Back up now. It trusts nothing in an answer. See docs/rook-hub.md.

pub mod answers;
pub mod backup;
pub(crate) mod curl;
pub mod values;

use std::fmt;
use std::time::Duration;

use tauri::Url;

use self::answers::{Answer, Apps, Drives, ServerFacts};
use self::curl::Curl;
use super::config::Files;
use super::error::HubError;

/// Why there are no figures. No kind holds text from outside, so no message can
/// repeat the server's words, its address or the token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApiError {
    /// Not connected, or the saved connection can't be used.
    Hub(HubError),
    NotHttps,
    NoToken,
    /// The saved server or token changed while the server was being read.
    Changed,
    NoCurl,
    TimedOut,
    Unreachable,
    Certificate,
    NeedsUpdate,
    TokenRefused,
    NotFound,
    Unavailable,
    /// Anything else: an answer that doesn't fit the contract.
    Unexpected,
}

/// One answer, and when it came.
#[derive(Clone, Debug)]
pub struct Reading<T> {
    pub data: T,
    /// By [`since_boot`].
    received: Duration,
}

/// One read of the connected server. The connection is read when this is made,
/// right before curl starts and once it has ended: a disconnect doesn't stop a
/// request on its way, but its answer is refused. No `Debug`: it holds the token.
pub struct Api<'a> {
    files: &'a Files,
    server: Url,
    token: String,
    curl: Curl,
}

impl<'a> Api<'a> {
    /// Reads the saved connection. Refuses here, before anything is started,
    /// what must not be asked at all.
    pub fn new(files: &'a Files) -> Result<Self, ApiError> {
        Api::over(files, curl::SHIPPED)
    }

    pub(crate) fn over(files: &'a Files, curl: Curl) -> Result<Self, ApiError> {
        let saved = files.connection().map_err(ApiError::Hub)?;
        // The token is never sent unencrypted.
        if saved.server.scheme() != curl.scheme() {
            return Err(ApiError::NotHttps);
        }
        Ok(Api {
            files,
            token: saved.token.ok_or(ApiError::NoToken)?,
            server: saved.server,
            curl,
        })
    }

    pub fn server(self) -> Result<Reading<ServerFacts>, ApiError> {
        self.get("/api/v1/server")
    }

    pub fn apps(self) -> Result<Reading<Apps>, ApiError> {
        self.get("/api/v1/apps")
    }

    /// Both server answers, from the same saved connection.
    pub fn server_and_apps(self) -> Result<(Reading<ServerFacts>, Reading<Apps>), ApiError> {
        let server = self.get("/api/v1/server")?;
        let apps = self.get("/api/v1/apps")?;
        Ok((server, apps))
    }

    pub fn drives(self) -> Result<Reading<Drives>, ApiError> {
        self.get("/api/v1/drives")
    }

    fn get<T: Answer>(&self, path: &str) -> Result<Reading<T>, ApiError> {
        let url = self.server.join(path).map_err(|_| ApiError::Unexpected)?;
        // A connection that is gone gets no token.
        self.still_saved()?;
        let answered = self.curl.get(url.as_str(), &self.token);
        // Before how it went: nothing of an old connection is worth telling.
        self.still_saved()?;
        let (status, body) = answered?;
        Ok(Reading {
            data: answers::read(status, &body)?,
            received: since_boot(),
        })
    }

    /// Refuses a connection that isn't the saved one any more.
    fn still_saved(&self) -> Result<(), ApiError> {
        let saved = self.files.connection().map_err(ApiError::Hub)?;
        let is_same =
            saved.server == self.server && saved.token.as_deref() == Some(self.token.as_str());
        is_same.then_some(()).ok_or(ApiError::Changed)
    }
}

impl<T> Reading<T> {
    /// How long ago it came, for clearing old figures.
    pub fn age(&self) -> Duration {
        since_boot().saturating_sub(self.received)
    }
}

/// The time since the PC started. Unlike `Instant` it counts sleep, and unlike
/// the wall clock it can't be set back.
fn since_boot() -> Duration {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: the kernel writes into `now` alone. Linux always has this clock.
    unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now) };
    Duration::new(now.tv_sec as u64, now.tv_nsec as u32)
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let words = match self {
            ApiError::Hub(error) => return error.fmt(f),
            ApiError::NotHttps => {
                "The Drives and Server screens need an https:// address for the server, \
                 so that the API token is never sent unencrypted."
            }
            ApiError::NoToken => "No API token is saved. Change the connection and enter it.",
            ApiError::Changed => "The connection changed while the server was read. Try again.",
            ApiError::NoCurl => "Rook can't run /usr/bin/curl, which it reads the server with.",
            ApiError::TimedOut => "The server didn't answer in time.",
            ApiError::Unreachable => {
                "Rook can't reach the server. Check that this PC is on its network."
            }
            ApiError::Certificate => "The server's certificate isn't trusted.",
            ApiError::NeedsUpdate => "Rook needs an update for this server",
            ApiError::TokenRefused => "The server refused the API token.",
            ApiError::NotFound => {
                "The server has no such page. Check the address in the connection."
            }
            ApiError::Unavailable => "The server can't read its facts right now.",
            ApiError::Unexpected => "Rook can't read the server's answer.",
        };
        f.write_str(words)
    }
}

impl std::error::Error for ApiError {}

#[cfg(test)]
pub(crate) mod tests;
