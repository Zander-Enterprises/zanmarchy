//! Finds a model the owner runs through Omarchy's own runner, omarchy-models,
//! so Rook can say so. Rook never stops it.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::proc::run_with_limit;

const LIMIT: Duration = Duration::from_secs(5);

/// What `omarchy models status --json` said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum OmarchyModels {
    /// It runs no model.
    Idle,
    /// It runs these models; Rook tells the owner and leaves them be.
    Running { models: Vec<String> },
    /// It is not installed, did not answer, or answered in a shape Rook
    /// doesn't know.
    Unavailable { reason: String },
}

/// The answer Rook expects, from omarchy-local-ai 0.22.0's source, not
/// recorded (see docs/rook-runtime.md). Anything else, including an unknown
/// unit state, is refused rather than guessed at.
#[derive(Deserialize)]
struct Report {
    /// By recipe.
    models: BTreeMap<String, Entry>,
}

#[derive(Deserialize)]
struct Entry {
    name: String,
    unit: Unit,
}

/// The state of the systemd unit a model runs in, or of its setup.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Unit {
    Active,
    Activating,
    Inactive,
    Failed,
    Deactivating,
    Removing,
    Installing,
}

impl Unit {
    /// Whether the model may still hold memory. omarchy-local-ai counts these
    /// four as loaded: it can be loading, stopping or being removed.
    fn is_running(&self) -> bool {
        matches!(
            self,
            Unit::Active | Unit::Activating | Unit::Deactivating | Unit::Removing
        )
    }
}

/// Runs `<command> models status --json` (the command is `omarchy`, with any
/// leading arguments) and reads its answer. The one place Rook asks.
pub fn detect(command: &[OsString]) -> OmarchyModels {
    let unavailable = |reason: String| OmarchyModels::Unavailable { reason };
    let Some((program, leading)) = command.split_first() else {
        return unavailable("no command".into());
    };
    let mut run = Command::new(program);
    run.args(leading).args(["models", "status", "--json"]);
    let (status, stdout) = match run_with_limit(run, LIMIT) {
        Ok(Some(done)) => done,
        Ok(None) => return unavailable("omarchy models did not answer in time".into()),
        Err(e) => return unavailable(format!("omarchy could not be run: {e}")),
    };
    if !status.success() {
        return unavailable("omarchy models status is not available".into());
    }
    match parse_status(&String::from_utf8_lossy(&stdout)) {
        Ok(models) if models.is_empty() => OmarchyModels::Idle,
        Ok(models) => OmarchyModels::Running { models },
        Err(reason) => unavailable(reason),
    }
}

/// The names of the running models in `omarchy models status --json`.
pub fn parse_status(json: &str) -> Result<Vec<String>, String> {
    let report: Report = serde_json::from_str(json)
        .map_err(|e| format!("omarchy models answered in an unknown shape: {e}"))?;
    Ok(report
        .models
        .into_values()
        .filter(|entry| entry.unit.is_running())
        .map(|entry| entry.name)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::testing::{temp_file, wait_gone};

    const FIXTURE: &str = include_str!("fixtures/omarchy-models-status.json");

    #[test]
    fn the_fixture_names_only_the_running_model() {
        assert_eq!(
            parse_status(FIXTURE),
            Ok(vec!["Inkling 2 Mini".to_string()])
        );
        assert_eq!(parse_status(r#"{"models": {}}"#), Ok(vec![]));
    }

    #[test]
    fn a_model_that_may_hold_memory_counts_as_running() {
        for (unit, running) in [
            ("active", true),
            ("activating", true),
            ("deactivating", true),
            ("inactive", false),
            ("failed", false),
            ("removing", true),
            ("installing", false),
        ] {
            let answer = format!(r#"{{"models": {{"a": {{"name": "A", "unit": "{unit}"}}}}}}"#);
            let expected = if running { vec!["A".into()] } else { vec![] };
            assert_eq!(parse_status(&answer), Ok(expected), "{unit}");
        }
    }

    #[test]
    fn any_other_shape_is_refused() {
        for answer in [
            "omarchy: unknown command",
            "[]",
            r#"{"running": ["a"]}"#,
            r#"{"models": [{"name": "a", "unit": "active"}]}"#,
            r#"{"models": {"a": {"unit": "active"}}}"#,
            r#"{"models": {"a": {"name": "a", "status": "running"}}}"#,
            r#"{"models": {"a": {"name": "a", "unit": "Up 3 minutes"}}}"#,
        ] {
            assert!(parse_status(answer).is_err(), "{answer}");
        }
    }

    fn stand_in(name: &str, body: &str) -> std::path::PathBuf {
        let path = temp_file(name);
        std::fs::write(&path, body).unwrap();
        path
    }

    #[test]
    fn detect_runs_the_status_command_and_reads_it() {
        crate::test_wall::require();
        let fixture = stand_in("fixture", FIXTURE);
        let script = stand_in(
            "ok",
            &format!(
                "[ \"$*\" = 'models status --json' ] || exit 9\ncat '{}'\n",
                fixture.display()
            ),
        );
        let command = ["/bin/sh".into(), script.clone().into()];
        assert_eq!(
            detect(&command),
            OmarchyModels::Running {
                models: vec!["Inkling 2 Mini".into()]
            }
        );
        for path in [fixture, script] {
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn a_missing_failing_or_hanging_omarchy_is_unavailable() {
        crate::test_wall::require();
        assert!(matches!(
            detect(&["/nonexistent/omarchy".into()]),
            OmarchyModels::Unavailable { .. }
        ));
        let failing = stand_in("failing", "echo 'unknown command' >&2\nexit 1\n");
        assert!(matches!(
            detect(&["/bin/sh".into(), failing.clone().into()]),
            OmarchyModels::Unavailable { .. }
        ));
        let pid_file = temp_file("hanging-pid");
        let hanging = stand_in(
            "hanging",
            &format!("echo $$ > '{}'\nexec sleep 30\n", pid_file.display()),
        );
        let start = std::time::Instant::now();
        assert!(matches!(
            detect(&["/bin/sh".into(), hanging.clone().into()]),
            OmarchyModels::Unavailable { .. }
        ));
        assert!(start.elapsed() < Duration::from_secs(10));
        let pid: u32 = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(wait_gone(pid), "the hanging stand-in still runs");
        for path in [failing, hanging, pid_file] {
            let _ = std::fs::remove_file(path);
        }
    }
}
