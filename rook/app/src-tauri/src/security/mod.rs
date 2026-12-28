//! The Security page's backend: reads the redacted copy of the root audit, and
//! trusts it only after checking it. It runs, writes and logs nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::plugin::TauriPlugin;
use tauri::{Manager, Runtime};

#[cfg(test)]
mod tests;

/// Where rook/security/bin/security-publish writes it, as root, with this mode.
const COPY: &str = "/var/lib/zempire-public/status.json";
const ROOT: u32 = 0;
const MODE: u32 = 0o640;
/// A real copy is a few kilobytes.
const MOST_BYTES: u64 = 64 * 1024;
const VERSION: u64 = 1;
/// The audit runs daily, up to an hour late, and catches up after a start, so a
/// copy this old means a run is missing.
const OLD: i64 = 36 * 60 * 60;
/// How far ahead of this PC's clock a copy may be dated.
const AHEAD: i64 = 10 * 60;

/// What became of the copy. Only `Report` holds anything the file said.
#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(crate) enum State {
    None,
    Unreadable,
    Refused {
        why: Refusal,
    },
    UnknownVersion,
    Damaged,
    Report {
        age: Age,
        time: String,
        /// Worst first.
        results: Vec<Check>,
    },
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Refusal {
    Link,
    NotAFile,
    Owner,
    Mode,
    TooLarge,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Age {
    Fresh,
    Old,
    Ahead,
}

/// A check's result, the worst first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub(crate) enum Status {
    Fail,
    Warn,
    Skip,
    Info,
    Pass,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Check {
    id: String,
    status: Status,
    count: u64,
    summary: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Copy {
    #[serde(rename = "version")]
    _version: u64,
    time: String,
    counts: BTreeMap<Status, u64>,
    results: Vec<Check>,
}

/// Where the copy is and whose it must be. Managed, so a test can give its own
/// and never reads the real one.
pub(crate) struct Source {
    path: PathBuf,
    owner: u32,
}

impl Default for Source {
    fn default() -> Source {
        Source {
            path: COPY.into(),
            owner: ROOT,
        }
    }
}

pub(crate) fn plugin<R: Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new("rook-security")
        .setup(|app, _| {
            // Keeps one that is already there.
            app.manage(Source::default());
            Ok(())
        })
        .build()
}

/// The audit's redacted copy, or why there is nothing to show from it.
#[tauri::command]
pub(crate) async fn security_report(source: tauri::State<'_, Source>) -> Result<State, String> {
    let (path, owner) = (source.path.clone(), source.owner);
    tauri::async_runtime::spawn_blocking(move || report(&path, owner, now()))
        .await
        .map_err(|_| "Reading the audit copy stopped unexpectedly.".to_string())
}

/// Seconds since 1970. A clock before then makes every copy look ahead.
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_secs()).ok())
        .unwrap_or(0)
}

fn report(path: &Path, owner: u32, now: i64) -> State {
    match bytes(path, owner) {
        Ok(bytes) => parse(&bytes, now).unwrap_or_else(|state| state),
        Err(state) => state,
    }
}

/// The file's contents, once the file itself has passed every check.
fn bytes(path: &Path, owner: u32) -> Result<Vec<u8>, State> {
    let file = OpenOptions::new()
        .read(true)
        // Nonblocking, so that a pipe in its place can't hang the read.
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|error| unopened(&error))?;
    trusted(file.metadata(), owner)?;
    limited(file)
}

/// Whether what was opened is the publisher's file, going by what `stat` says.
fn trusted(about: io::Result<Metadata>, owner: u32) -> Result<(), State> {
    let about = about.map_err(|_| State::Unreadable)?;
    let refused = |why| Err(State::Refused { why });
    if !about.is_file() {
        return refused(Refusal::NotAFile);
    }
    if about.uid() != owner {
        return refused(Refusal::Owner);
    }
    if about.mode() & 0o7777 != MODE {
        return refused(Refusal::Mode);
    }
    Ok(())
}

fn unopened(error: &io::Error) -> State {
    if error.kind() == ErrorKind::NotFound {
        return State::None;
    }
    if error.raw_os_error() == Some(libc::ELOOP) {
        return State::Refused { why: Refusal::Link };
    }
    State::Unreadable
}

fn limited(file: impl Read) -> Result<Vec<u8>, State> {
    let mut bytes = Vec::new();
    file.take(MOST_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| State::Unreadable)?;
    if bytes.len() as u64 > MOST_BYTES {
        return Err(State::Refused {
            why: Refusal::TooLarge,
        });
    }
    Ok(bytes)
}

fn parse(bytes: &[u8], now: i64) -> Result<State, State> {
    let value: Value = serde_json::from_slice(bytes).map_err(|_| State::Damaged)?;
    // The version comes first: another one may have another shape.
    let version = value.get("version").and_then(Value::as_u64);
    if version.ok_or(State::Damaged)? != VERSION {
        return Err(State::UnknownVersion);
    }
    let mut copy: Copy = serde_json::from_value(value).map_err(|_| State::Damaged)?;
    let at = seconds_of(&copy.time).ok_or(State::Damaged)?;
    if !consistent(&copy) {
        return Err(State::Damaged);
    }
    copy.results.sort_by_key(|check| check.status);
    Ok(State::Report {
        age: age_of(at, now),
        time: copy.time,
        results: copy.results,
    })
}

/// Whether there are results, each says something once, and the totals are theirs.
fn consistent(copy: &Copy) -> bool {
    let mut seen = BTreeSet::new();
    let mut totals = BTreeMap::new();
    for check in &copy.results {
        if check.id.is_empty() || check.summary.is_empty() || check.count == 0 {
            return false;
        }
        if !seen.insert((&check.id, check.status)) {
            return false;
        }
        let total: &mut u64 = totals.entry(check.status).or_default();
        let Some(more) = total.checked_add(check.count) else {
            return false;
        };
        *total = more;
    }
    !copy.results.is_empty() && totals == copy.counts
}

fn age_of(at: i64, now: i64) -> Age {
    let age = now.saturating_sub(at);
    if age < -AHEAD {
        return Age::Ahead;
    }
    if age > OLD {
        return Age::Old;
    }
    Age::Fresh
}

/// Seconds since 1970 of a time as `date -Iseconds` writes it, such as
/// `2026-12-27T10:00:00+02:00`. `None` for any other text or an impossible date.
fn seconds_of(time: &str) -> Option<i64> {
    const SHAPE: &[u8] = b"0000-00-00T00:00:00+00:00";
    let fits = |(&byte, &shape): (&u8, &u8)| match shape {
        b'0' => byte.is_ascii_digit(),
        b'+' => byte == b'+' || byte == b'-',
        _ => byte == shape,
    };
    if time.len() != SHAPE.len() || !time.as_bytes().iter().zip(SHAPE).all(fits) {
        return None;
    }
    let number = |from: usize| time[from..from + 2].parse::<i32>().ok();
    let year = time[..4].parse::<i32>().ok()?;
    let given = [
        year - 1900,
        number(5)? - 1,
        number(8)?,
        number(11)?,
        number(14)?,
        number(17)?,
    ];
    // SAFETY: `tm` is plain numbers and a pointer that timegm sets itself.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    [
        tm.tm_year, tm.tm_mon, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec,
    ] = given;
    // SAFETY: timegm reads and writes only `tm`.
    let local = unsafe { libc::timegm(&mut tm) };
    // timegm carries an impossible part over into the next, so one has changed.
    if [
        tm.tm_year, tm.tm_mon, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec,
    ] != given
    {
        return None;
    }
    let (hours, minutes) = (number(20)?, number(23)?);
    if hours > 23 || minutes > 59 {
        return None;
    }
    let ahead = i64::from(hours * 60 + minutes) * 60;
    let ahead = if time.as_bytes()[19] == b'-' {
        -ahead
    } else {
        ahead
    };
    Some(local - ahead)
}
