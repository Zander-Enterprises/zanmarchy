//! Reads the read-only reports of the `zanmarchy` command for Rook's pages.
//! The arguments in this file are the only ones Rook ever passes to it.

use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::runtime::proc::{MOST_OUTPUT, run_with_limit};

/// Far past what the reports take, so a hung one still ends.
const LIMIT: Duration = Duration::from_secs(20);

/// The only version of the `--json` envelope (docs/apply.md) Rook reads.
const SCHEMA_VERSION: u64 = 1;

/// The `data` of one report, and how it is asked for.
trait Report: DeserializeOwned + Send + 'static {
    /// The envelope's `command`.
    const COMMAND: &'static str;
    const ARGUMENTS: [&'static str; 3];
}

/// `data` of `zanmarchy models status --json`, as far as the page shows it.
#[derive(Debug, Deserialize, Serialize)]
pub struct Models {
    pub models: Vec<Model>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Model {
    pub name: String,
    pub purpose: String,
    pub runner: String,
    pub download_gib: f64,
    pub memory_gib: f64,
    pub fit: String,
    pub state: String,
}

impl Report for Models {
    const COMMAND: &'static str = "models";
    const ARGUMENTS: [&'static str; 3] = ["models", "status", "--json"];
}

/// `data` of `zanmarchy apps plan --json`, as far as the page shows it.
#[derive(Debug, Deserialize, Serialize)]
pub struct Apps {
    pub profile: String,
    pub apps: Vec<App>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct App {
    pub package: String,
    pub class: Class,
    pub status: Status,
    /// Why the list leaves it out.
    pub reason: Option<String>,
}

/// The page groups by these two, so a word it doesn't know is broken output
/// rather than an app that drops off the page.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    User,
    System,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Present,
    Missing,
    Excluded,
}

impl Report for Apps {
    const COMMAND: &'static str = "apps";
    const ARGUMENTS: [&'static str; 3] = ["apps", "plan", "--json"];
}

/// One entry of the envelope's `errors`.
#[derive(Debug, Deserialize, Serialize)]
pub struct Problem {
    pub id: String,
    pub message: String,
}

/// What a page gets for one question.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Answer<Data> {
    /// `problems` is empty unless a check failed; the data is whole even then.
    Report {
        data: Data,
        problems: Vec<Problem>,
    },
    /// No `zanmarchy` command was found.
    Missing,
    UnknownSchema {
        version: u64,
    },
    Failed {
        why: String,
    },
}

fn failed<Data>(why: impl Into<String>) -> Answer<Data> {
    Answer::Failed { why: why.into() }
}

#[derive(Deserialize)]
struct Envelope<Data> {
    command: String,
    ok: bool,
    data: Option<Data>,
    errors: Vec<Problem>,
}

/// The `zanmarchy` on PATH, or else the installed one: a desktop launcher's
/// PATH may lack `~/.local/bin`.
fn find(path: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let on_path = path.iter().flat_map(std::env::split_paths);
    let installed = home.map(|home| PathBuf::from(home).join(".local/bin"));
    on_path
        .chain(installed)
        // An empty or relative entry would run whatever the current folder holds.
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join("zanmarchy"))
        .find(|file| is_program(file))
}

fn is_program(file: &Path) -> bool {
    file.metadata()
        .is_ok_and(|about| about.is_file() && about.permissions().mode() & 0o111 != 0)
}

/// Runs `program` for one report, within `limit`.
fn ask<Data: Report>(program: Option<&Path>, limit: Duration) -> Answer<Data> {
    let Some(program) = program else {
        return Answer::Missing;
    };
    let mut command = Command::new(program);
    command.args(Data::ARGUMENTS);
    match run_with_limit(command, limit) {
        Err(error) => failed(format!("zanmarchy could not be run: {error}")),
        Ok(None) => failed(format!(
            "zanmarchy did not answer within {} seconds",
            limit.as_secs()
        )),
        Ok(Some((_, output))) if output.len() >= MOST_OUTPUT => {
            failed("zanmarchy wrote more than Rook reads")
        }
        Ok(Some((status, output))) if status.success() => read(true, &output),
        Ok(Some((status, output))) => match read(false, &output) {
            Answer::Failed { why } => failed(format!("{why} ({status})")),
            answer => answer,
        },
    }
}

/// Checks the schema version before anything else in `output` is used.
fn read<Data: Report>(succeeded: bool, output: &[u8]) -> Answer<Data> {
    const UNREADABLE: &str = "zanmarchy gave no report Rook can read";
    let Ok(value) = serde_json::from_slice::<Value>(output) else {
        return failed(UNREADABLE);
    };
    match value.get("schema_version").and_then(Value::as_u64) {
        Some(SCHEMA_VERSION) => {}
        Some(version) => return Answer::UnknownSchema { version },
        None => return failed(UNREADABLE),
    }
    let Ok(envelope) = serde_json::from_value::<Envelope<Data>>(value) else {
        return failed(UNREADABLE);
    };
    if envelope.command != Data::COMMAND || (envelope.ok && !succeeded) {
        return failed(UNREADABLE);
    }
    match envelope.data {
        Some(data) => Answer::Report {
            data,
            problems: envelope.errors,
        },
        None => {
            let messages: Vec<String> = envelope.errors.into_iter().map(|e| e.message).collect();
            if messages.is_empty() {
                return failed(UNREADABLE);
            }
            failed(messages.join("\n"))
        }
    }
}

/// Asks off the main thread. The thread stays until the command has ended.
async fn report<Data: Report>() -> Answer<Data> {
    let asked = tauri::async_runtime::spawn_blocking(|| {
        let program = find(std::env::var_os("PATH"), std::env::var_os("HOME"));
        ask(program.as_deref(), LIMIT)
    });
    asked
        .await
        .unwrap_or_else(|_| failed("Rook made a mistake; try it again"))
}

/// `zanmarchy models status`.
#[tauri::command]
pub async fn zanmarchy_models() -> Answer<Models> {
    report().await
}

/// `zanmarchy apps plan`.
#[tauri::command]
pub async fn zanmarchy_apps() -> Answer<Apps> {
    report().await
}

#[cfg(test)]
mod tests;
