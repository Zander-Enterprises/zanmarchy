//! The answers as typed data, and the rules of docs/hub-api.md that the schema
//! can't say. An answer that breaks either is refused whole.

use std::collections::HashSet;

use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::ApiError;
use super::values::{Celsius, Confirmation, Id, Percent, Text, Time, TimeOfDay, Wear};

/// The only `schema_version` this Rook reads.
const VERSION: u64 = 1;
const MAX_APPS: usize = 64;
const MAX_BACKUPS: usize = 16;
/// How old the last good copy may be before a drive is overdue.
const OVERDUE_AFTER: i64 = 36 * 60 * 60;

/// What a read can answer with.
pub(super) trait Answer: DeserializeOwned + Serialize {
    /// Whether it keeps the contract's rules between its fields.
    fn is_sound(&self) -> bool {
        true
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Space {
    pub used_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gpu {
    pub name: Text,
    pub used_percent: Option<Percent>,
    pub memory: Option<Space>,
}

/// `GET /api/v1/server`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerFacts {
    pub checked_at: Time,
    pub uptime_seconds: Option<u64>,
    pub cpu_percent: Option<Percent>,
    pub memory: Option<Space>,
    pub disk: Option<Space>,
    pub gpu: Option<Gpu>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppState {
    Healthy,
    Restarting,
    Stopped,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct App {
    pub id: Id,
    pub name: Text,
    pub state: AppState,
}

/// `GET /api/v1/apps`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Apps {
    pub checked_at: Time,
    pub apps: Vec<App>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Health {
    Passed,
    Failing,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hardware {
    pub model: Option<Text>,
    pub health: Health,
    pub temperature_c: Option<Celsius>,
    pub hours_on: Option<u64>,
    pub wear_percent: Option<Wear>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MainDrive {
    pub name: Text,
    pub hardware: Hardware,
    pub space: Option<Space>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    NotSetUp,
    NotConnected,
    Failing,
    ReadErrors,
    Copying,
    Failed,
    Overdue,
    Incomplete,
    Unknown,
    Healthy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DriveConnection {
    Connected,
    NotConnected,
    NotSetUp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunResult {
    Completed,
    CompletedWithWarnings,
    Failed,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    SomeFilesUnreadable,
    NoSpace,
    DriveTooSmall,
    DriveUnavailable,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub result: RunResult,
    pub reason: Option<Reason>,
    pub started_at: Option<Time>,
    pub finished_at: Option<Time>,
}

/// The copy running on a drive now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Copying {
    pub started_at: Option<Time>,
    pub progress_percent: Option<Percent>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptCopies {
    pub count: u64,
    pub oldest_at: Option<Time>,
    pub newest_at: Option<Time>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckResult {
    Passed,
    ErrorsFound,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadCheck {
    pub result: CheckResult,
    pub finished_at: Option<Time>,
}

/// Why Back up now would be refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Blocked {
    NotSetUp,
    NotConnected,
    Failing,
    CopyRunning,
    ReadCheckRunning,
    NoSpace,
    TooSoon,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupDrive {
    pub id: Id,
    pub name: Text,
    pub daily_at: Option<TimeOfDay>,
    pub state: State,
    pub connection: DriveConnection,
    pub hardware: Hardware,
    pub space: Option<Space>,
    pub last_good_at: Option<Time>,
    pub last_run: Option<Run>,
    pub copy: Option<Copying>,
    pub kept_copies: Option<KeptCopies>,
    pub read_check: Option<ReadCheck>,
    pub backup_blocked: Option<Blocked>,
}

/// `GET /api/v1/drives`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drives {
    pub checked_at: Time,
    pub main: MainDrive,
    pub backups: Vec<BackupDrive>,
}

impl Answer for ServerFacts {}

impl Answer for Apps {
    fn is_sound(&self) -> bool {
        self.apps.len() <= MAX_APPS && are_unique(self.apps.iter().map(|app| &app.id))
    }
}

impl Answer for Drives {
    fn is_sound(&self) -> bool {
        let is_copying = self.backups.iter().any(|drive| drive.copy.is_some());
        self.backups.len() <= MAX_BACKUPS
            && are_unique(self.backups.iter().map(|drive| &drive.id))
            && self.backups.iter().all(|drive| {
                drive.state == drive.state_by_facts(&self.checked_at)
                    && drive.last_run_fits()
                    && drive.backup_block_fits(is_copying)
            })
    }
}

fn are_unique<'a>(mut ids: impl Iterator<Item = &'a Id>) -> bool {
    let mut seen = HashSet::new();
    ids.all(|id| seen.insert(id.as_str()))
}

impl BackupDrive {
    /// The state that the other fields give: the first that applies.
    fn state_by_facts(&self, checked_at: &Time) -> State {
        let run = self.last_run.as_ref().map(|run| run.result);
        let check = self.read_check.as_ref().map(|check| check.result);
        let is_unknown = self.hardware.health == Health::Unknown
            || run == Some(RunResult::Unknown)
            || check == Some(CheckResult::Unknown);
        let in_order = [
            (
                self.connection == DriveConnection::NotSetUp,
                State::NotSetUp,
            ),
            (
                self.connection == DriveConnection::NotConnected,
                State::NotConnected,
            ),
            (self.hardware.health == Health::Failing, State::Failing),
            (check == Some(CheckResult::ErrorsFound), State::ReadErrors),
            (self.copy.is_some(), State::Copying),
            (run == Some(RunResult::Failed), State::Failed),
            (!self.is_recent(checked_at), State::Overdue),
            (
                run == Some(RunResult::CompletedWithWarnings),
                State::Incomplete,
            ),
            (is_unknown, State::Unknown),
        ];
        let first = in_order.into_iter().find(|(applies, _)| *applies);
        first.map_or(State::Healthy, |(_, state)| state)
    }

    /// Whether the last good copy is at most 36 hours old, and not in the future.
    fn is_recent(&self, checked_at: &Time) -> bool {
        self.last_good_at.as_ref().is_some_and(|good| {
            (0..=OVERDUE_AFTER).contains(&(checked_at.seconds() - good.seconds()))
        })
    }

    /// A run has a reason exactly when something went wrong, and one that made
    /// a copy is the last good one.
    fn last_run_fits(&self) -> bool {
        let Some(run) = &self.last_run else {
            return true;
        };
        let has_no_reason = matches!(run.result, RunResult::Completed | RunResult::Unknown);
        let made_a_copy = matches!(
            run.result,
            RunResult::Completed | RunResult::CompletedWithWarnings
        );
        run.reason.is_none() == has_no_reason
            && (!made_a_copy || run.finished_at == self.last_good_at)
    }

    /// Whether `backup_blocked` is one the other fields allow: the first reason
    /// they show, or one they can't show. As in tests/hub-api-contract.
    fn backup_block_fits(&self, is_copying: bool) -> bool {
        let blocked = self.backup_blocked;
        match self.connection {
            DriveConnection::NotSetUp => return blocked == Some(Blocked::NotSetUp),
            DriveConnection::NotConnected => return blocked == Some(Blocked::NotConnected),
            DriveConnection::Connected => {}
        }
        if self.hardware.health == Health::Failing {
            return blocked == Some(Blocked::Failing);
        }
        if is_copying {
            return blocked == Some(Blocked::CopyRunning);
        }
        // A waiting request or a running read check shows in no other field.
        match blocked {
            Some(Blocked::CopyRunning | Blocked::ReadCheckRunning) => true,
            Some(Blocked::NoSpace) => self.is_full(),
            Some(Blocked::TooSoon) | None => !self.is_full(),
            Some(Blocked::NotSetUp | Blocked::NotConnected | Blocked::Failing) => false,
        }
    }

    /// Whether under 1% of the drive is free. Unread space doesn't show it.
    fn is_full(&self) -> bool {
        self.space.as_ref().is_some_and(|space| {
            // Wide and signed: nothing overflows, and more used than there is counts.
            let total = i128::from(space.total_bytes);
            (total - i128::from(space.used_bytes)) * 100 < total
        })
    }
}

/// An error answer. It has no words of its own.
#[derive(Serialize, Deserialize)]
struct Refusal {
    error: RefusalError,
}

#[derive(Serialize, Deserialize)]
struct RefusalError {
    code: Code,
    blocked: Option<Blocked>,
}

/// Fails on a second `schema_version`, of which a parsed `Value` keeps only the
/// last.
#[derive(Deserialize)]
struct OneVersion {
    #[serde(rename = "schema_version")]
    _schema_version: IgnoredAny,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Code {
    BadRequest,
    Unauthorized,
    NotFound,
    MethodNotAllowed,
    BackupBlocked,
    ConfirmationInvalid,
    Unavailable,
}

/// The drive a confirmation is for, as the server names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskedDrive {
    pub id: Id,
    pub name: Text,
    pub last_good_at: Option<Time>,
}

/// Step one of Back up now: nothing has started.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfirmAnswer {
    pub confirmation: Confirmation,
    pub expires_at: Time,
    pub drive: AskedDrive,
}

/// Step two: the request was handed over, not that the copy has begun.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartedAnswer {
    pub drive_id: Id,
    pub requested_at: Time,
}

impl Answer for ConfirmAnswer {}
impl Answer for StartedAnswer {}

/// What a step of Back up now got back.
#[derive(Debug, PartialEq, Eq)]
pub enum Step<T> {
    Took(T),
    Blocked(Blocked),
    ConfirmationInvalid,
}

/// What one answer to a read means.
pub(super) fn read<T: Answer>(status: u16, body: &[u8]) -> Result<T, ApiError> {
    let sent = versioned(body)?;
    if status != 200 {
        return Err(refused(status, exactly(body, &sent)?));
    }
    sound(body, &sent)
}

/// What one answer to a step of Back up now means, `success` being its status.
pub(super) fn step<T: Answer>(success: u16, status: u16, body: &[u8]) -> Result<Step<T>, ApiError> {
    let sent = versioned(body)?;
    if status == success {
        return sound(body, &sent).map(Step::Took);
    }
    let refusal: Refusal = exactly(body, &sent)?;
    match (status, refusal.error.code, refusal.error.blocked) {
        (409, Code::BackupBlocked, Some(why)) => Ok(Step::Blocked(why)),
        (409, Code::ConfirmationInvalid, None) => Ok(Step::ConfirmationInvalid),
        _ => Err(refused(status, refusal)),
    }
}

fn sound<T: Answer>(body: &[u8], sent: &Value) -> Result<T, ApiError> {
    let answer: T = exactly(body, sent)?;
    answer
        .is_sound()
        .then_some(answer)
        .ok_or(ApiError::Unexpected)
}

/// The answer without its version, which is judged first: another one may differ
/// in everything else.
fn versioned(body: &[u8]) -> Result<Value, ApiError> {
    let mut sent: Value = serde_json::from_slice(body).map_err(|_| ApiError::Unexpected)?;
    let version = sent
        .as_object_mut()
        .and_then(|fields| fields.remove("schema_version"))
        .ok_or(ApiError::Unexpected)?;
    serde_json::from_slice::<OneVersion>(body).map_err(|_| ApiError::Unexpected)?;
    if version.as_u64() != Some(VERSION) {
        return Err(ApiError::NeedsUpdate);
    }
    Ok(sent)
}

/// `body` as `T`, only if `T` written out again is what was `sent`. So no field
/// is missing or extra, and none is in another shape than its own, which the
/// parser alone would let pass: a list for an object, say.
fn exactly<T: DeserializeOwned + Serialize>(body: &[u8], sent: &Value) -> Result<T, ApiError> {
    // From the text, as a parsed `Value` no longer shows a field sent twice.
    let typed: T = serde_json::from_slice(body).map_err(|_| ApiError::Unexpected)?;
    let written = serde_json::to_value(&typed).map_err(|_| ApiError::Unexpected)?;
    (written == *sent)
        .then_some(typed)
        .ok_or(ApiError::Unexpected)
}

/// The errors any request can get, each with its own status.
fn refused(status: u16, refusal: Refusal) -> ApiError {
    match (status, refusal.error.code, refusal.error.blocked) {
        (401, Code::Unauthorized, None) => ApiError::TokenRefused,
        (404, Code::NotFound, None) => ApiError::NotFound,
        (503, Code::Unavailable, None) => ApiError::Unavailable,
        _ => ApiError::Unexpected,
    }
}
