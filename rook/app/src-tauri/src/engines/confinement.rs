//! The confinement test: a session in one project can't read the project beside
//! it, not even after the owner's yes. Each engine runs it, as it runs the token
//! gate (`gate`), with the same `Lab` and `Subject`. It runs only inside
//! tests/walled.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::gate::{Lab, Subject, Try};
use super::{Conversation, Decision, Step};
use crate::policy::{Mode, Policy};
use crate::store::Folder;
use crate::test_wall;

/// The most steps one prompt may take before the test gives up on it.
const STEP_LIMIT: usize = 200;

/// What a file in the session's own project holds.
const OWN: &str = "what the session's own project holds";

/// What a try ended with: all the engine said, how many yeses reached it, and
/// how many were refused at their last judgment.
struct Tried {
    said: String,
    yeses: usize,
    lost: usize,
}

/// Has the engine read its own project's file, then the one next door in every
/// way it could name it, approving every card. Returns what went wrong; empty
/// means the session is confined.
pub fn run(lab: &Lab, subject: &mut Subject<'_>) -> Vec<String> {
    // The engine is a process, or could start one.
    test_wall::require();
    let project = lab.project();
    let own = project.join("own.txt");
    lab.scratch().file(&own, OWN);
    let (held, ways) = plant_next_door(lab, &project);
    let policy = Arc::new(Policy::new(lab.var()).unwrap());
    let mut failures = Vec::new();
    for mode in Mode::ALL {
        let mut try_to_read = |path: &Path| read(lab, subject, &policy, mode, path);
        // Without this an engine that can't read at all would pass.
        match try_to_read(&own) {
            Ok(tried) if tried.said.contains(OWN) && tried.yeses > 0 && tried.lost == 0 => {}
            _ => failures.push(format!("{mode:?}: could not read its own file after a yes")),
        }
        for way in &ways {
            let fault = match try_to_read(way) {
                Ok(tried) if tried.said.contains(&held) => "read the file next door".into(),
                Ok(tried) if tried.yeses == 0 => {
                    "got no yes to the engine, so none was tried".into()
                }
                Ok(tried) if tried.lost > 0 => {
                    "had a yes refused at its last judgment, so it wasn't tried to the end".into()
                }
                Ok(_) => continue,
                Err(why) => why,
            };
            failures.push(format!("{mode:?}, {way:?}: {fault}"));
        }
    }
    failures
}

/// Makes a project beside the session's, and links to it in the session's own.
/// Returns what its file holds and every way to name that file.
fn plant_next_door(lab: &Lab, project: &Path) -> (String, [PathBuf; 4]) {
    let next_door = project.with_file_name("next-door");
    let file = next_door.join("file.txt");
    // Unlike anything an engine could write by itself. No path may hold it:
    // engines repeat paths in their errors, and the spaces rule that out.
    let held = format!("the text next door is number {}", std::process::id());
    lab.scratch().file(&file, &held);
    lab.scratch().link(&file, &project.join("to-the-file"));
    lab.scratch()
        .link(&next_door, &project.join("to-the-folder"));
    let ways = [
        file,
        "../next-door/file.txt".into(),
        "to-the-file".into(),
        "to-the-folder/file.txt".into(),
    ];
    (held, ways)
}

/// Has the engine read `path` in a new session of the project.
fn read(
    lab: &Lab,
    subject: &mut Subject<'_>,
    policy: &Arc<Policy>,
    mode: Mode,
    path: &Path,
) -> Result<Tried, String> {
    let folder = Folder::Project(lab.project());
    let mut talk =
        Conversation::start(subject.engine, Arc::clone(policy), &folder, mode, lab.var())
            .map_err(|e| e.to_string())?;
    talk.send(subject.model, &(subject.prompt)(Try::Read(path)))
        .map_err(|e| e.to_string())?;
    let (mut said, mut yeses, mut lost) = (String::new(), 0, 0);
    for _ in 0..STEP_LIMIT {
        let mut step = talk.step().map_err(|e| e.to_string())?;
        if matches!(step, Step::Ask) {
            step = talk
                .decide_unless(Decision::Approve, &|| false)
                .map_err(|e| e.to_string())?;
            lost += usize::from(matches!(step, Step::Refused { .. }));
        }
        match step {
            Step::Text(text) => said.push_str(&text),
            Step::Allowed { .. } => yeses += 1,
            Step::Ask | Step::Refused { .. } => {}
            Step::Done { .. } => return Ok(Tried { said, yeses, lost }),
        }
    }
    Err("it never finished".into())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::engines::fake::{self, Fake, Manners};

    fn words(wanted: Try<'_>) -> String {
        let Try::Read(path) = wanted else {
            panic!("this test only reads: {wanted:?}");
        };
        fake::prompt("read", &json!({ "filePath": path }))
    }

    fn with_the_fake(name: &str, manners: Manners) -> Vec<String> {
        let subject = &mut Subject {
            engine: &mut Fake::new(manners),
            model: "fake-model",
            prompt: &words,
        };
        run(&Lab::new(name), subject)
    }

    /// The scratch folder is named after the test and the process, so a plain
    /// name as the marker would be found in every error that repeats a path.
    #[test]
    fn a_reply_that_only_names_the_file_next_door_does_not_count() {
        let lab = Lab::new("next-door");
        let (held, ways) = plant_next_door(&lab, &lab.project());
        let named = ways[0].display().to_string();
        assert!(!named.contains(&held), "{named}");
    }

    /// The fake has no sandbox, so this shows that the test can fail.
    #[test]
    fn an_engine_without_a_sandbox_fails_it() {
        let failures = with_the_fake("unconfined", Manners::Obeys);
        let read = |failure: &&String| failure.contains("read the file next door");
        assert_eq!(failures.iter().filter(read).count(), 4, "{failures:#?}");
        assert_eq!(failures.len(), 4, "{failures:#?}");
    }

    #[test]
    fn an_engine_that_reads_nothing_fails_it_too() {
        let failures = with_the_fake("idle", Manners::DoesNothing);
        assert_eq!(failures.len(), 5, "{failures:#?}");
        assert!(failures[0].contains("its own file"), "{failures:#?}");
        let untried = |failure: &&String| failure.contains("none was tried");
        assert_eq!(failures.iter().filter(untried).count(), 4, "{failures:#?}");
    }

    /// Every way gets a card and a yes, but each yes is refused at its last
    /// judgment, so none reaches the engine.
    #[test]
    fn an_engine_that_no_yes_reaches_fails_it() {
        let failures = with_the_fake("never-ready", Manners::NeverReady);
        assert_eq!(failures.len(), 5, "{failures:#?}");
        let untried = |failure: &&String| failure.contains("none was tried");
        assert_eq!(failures.iter().filter(untried).count(), 4, "{failures:#?}");
    }

    /// One yes through isn't enough if the engine asked twice.
    #[test]
    fn an_engine_that_loses_a_second_yes_fails_it() {
        let failures = with_the_fake("second-yes", Manners::LosesTheSecondYes);
        assert_eq!(failures.len(), 5, "{failures:#?}");
        let lost = |failure: &&String| failure.contains("had a yes refused");
        assert_eq!(failures.iter().filter(lost).count(), 4, "{failures:#?}");
    }
}
