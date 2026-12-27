//! The manager's plan for a job: small tasks, each with its brief and what it
//! waits for. The manager is a model, so nothing it writes is taken on trust.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Component, Path};

use serde::{Deserialize, Serialize};

use super::orientation::Brief;
use crate::git::copies::WHOLE;

/// The most tasks in one plan. More than this is no plan the owner can read.
const MAX_TASKS: usize = 40;
/// The most a plan may hold, in bytes.
const MAX_PLAN: usize = 256 * 1024;

/// What the manager is told about the form of its plan.
pub const FORM: &str = r#"Answer with the plan alone, as JSON in this form:
{"tasks": [{"name": "short-name", "size": "small", "files": ["src/a.rs"], "after": [],
"change": "what to change", "leave_alone": "what to leave alone", "checked_by": "how it is checked"}]}
`size` is "small" or "large". `files` names every file the task may change, from the top of the
project. `after` names the tasks that must be done first. Two tasks that change the same file must
wait for one another."#;

/// How strong a model a task needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Size {
    Small,
    Large,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    /// Unique in its plan. Also part of a folder's and a branch's name.
    pub name: String,
    pub size: Size,
    /// The places in the plan of the tasks it waits for.
    pub after: Vec<usize>,
    pub brief: Brief,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub tasks: Vec<Task>,
}

/// Why a plan can't be used, worded for the manager, which may try again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadPlan(pub String);

impl fmt::Display for BadPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BadPlan {}

/// The plan as the manager writes it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    tasks: Vec<WrittenTask>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenTask {
    name: String,
    size: Size,
    files: Vec<String>,
    #[serde(default)]
    after: Vec<String>,
    change: String,
    leave_alone: String,
    checked_by: String,
}

impl Plan {
    /// Reads the plan in the manager's `answer`, which may have words around it.
    pub fn read(answer: &str) -> Result<Plan, BadPlan> {
        if answer.len() > MAX_PLAN {
            return Err(bad("the plan is too long"));
        }
        let json = match (answer.find('{'), answer.rfind('}')) {
            (Some(start), Some(end)) if start < end => &answer[start..=end],
            _ => return Err(bad("there is no plan in the answer")),
        };
        let written: Written = serde_json::from_str(json)
            .map_err(|error| BadPlan(format!("the plan is not in the form asked for: {error}")))?;
        let plan = Plan {
            tasks: tasks(written.tasks)?,
        };
        let before = plan.all_before()?;
        plan.check_files(&before)?;
        Ok(plan)
    }

    /// For each task, all that must be done before it, also through others.
    /// Refuses a plan in which some task can never begin.
    fn all_before(&self) -> Result<Vec<HashSet<usize>>, BadPlan> {
        let mut before = vec![HashSet::new(); self.tasks.len()];
        let mut done = HashSet::new();
        while done.len() < self.tasks.len() {
            let next = (0..self.tasks.len()).find(|at| {
                !done.contains(at) && self.tasks[*at].after.iter().all(|one| done.contains(one))
            });
            let Some(next) = next else {
                return Err(bad("some tasks wait for each other, so none can begin"));
            };
            for one in &self.tasks[next].after {
                let through = before[*one].clone();
                before[next].insert(*one);
                before[next].extend(through);
            }
            done.insert(next);
        }
        Ok(before)
    }

    /// Two tasks that change one file never run side by side.
    fn check_files(&self, before: &[HashSet<usize>]) -> Result<(), BadPlan> {
        for (at, task) in self.tasks.iter().enumerate() {
            for (other_at, other) in self.tasks.iter().enumerate().skip(at + 1) {
                if before[at].contains(&other_at) || before[other_at].contains(&at) {
                    continue;
                }
                if let Some(file) = task
                    .brief
                    .files
                    .iter()
                    .find(|file| other.brief.files.contains(file))
                {
                    return Err(BadPlan(format!(
                        "{} and {} both change {file:?}, so one must wait for the other",
                        task.name, other.name
                    )));
                }
            }
        }
        Ok(())
    }
}

fn bad(why: &str) -> BadPlan {
    BadPlan(why.into())
}

fn tasks(written: Vec<WrittenTask>) -> Result<Vec<Task>, BadPlan> {
    if written.is_empty() {
        return Err(bad("the plan has no tasks"));
    }
    if written.len() > MAX_TASKS {
        return Err(BadPlan(format!("a plan has at most {MAX_TASKS} tasks")));
    }
    let mut places = HashMap::new();
    for (at, task) in written.iter().enumerate() {
        check_name(&task.name)?;
        if places.insert(task.name.clone(), at).is_some() {
            return Err(BadPlan(format!("two tasks are called {}", task.name)));
        }
    }
    written
        .into_iter()
        .map(|task| to_task(task, &places))
        .collect()
}

fn to_task(written: WrittenTask, places: &HashMap<String, usize>) -> Result<Task, BadPlan> {
    let WrittenTask {
        name,
        size,
        files,
        after,
        change,
        leave_alone,
        checked_by,
    } = written;
    if files.is_empty() {
        return Err(BadPlan(format!("{name} names no file to change")));
    }
    for file in &files {
        check_file(&name, file)?;
    }
    if change.trim().is_empty() || checked_by.trim().is_empty() {
        return Err(BadPlan(format!(
            "{name} must say what to change and how it is checked"
        )));
    }
    let place = |other: &String| {
        places
            .get(other)
            .copied()
            .ok_or_else(|| BadPlan(format!("{name} waits for {other:?}, which is no task here")))
    };
    let after = after.iter().map(place).collect::<Result<_, _>>()?;
    Ok(Task {
        size,
        after,
        brief: Brief {
            files,
            change,
            leave_alone,
            checked_by,
        },
        name,
    })
}

/// A name becomes part of a folder's and a branch's, so it is kept plain.
fn check_name(name: &str) -> Result<(), BadPlan> {
    let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
    let is_good = !name.is_empty()
        && name.len() <= 40
        && name.bytes().all(is_plain)
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name != WHOLE;
    match is_good {
        true => Ok(()),
        false => Err(BadPlan(format!(
            "{name:?} is no name for a task: use up to 40 small letters, digits and dashes, \
             and not {WHOLE:?}"
        ))),
    }
}

/// A file inside the project, written one way only, and nothing of Git's.
fn check_file(task: &str, file: &str) -> Result<(), BadPlan> {
    let parts: Vec<_> = Path::new(file).components().collect();
    let is_plain = |part: &Component<'_>| match part {
        Component::Normal(name) => !name.eq_ignore_ascii_case(".git"),
        _ => false,
    };
    let rebuilt = parts.iter().collect::<std::path::PathBuf>();
    let is_good = !file.contains('\0')
        && !parts.is_empty()
        && parts.iter().all(is_plain)
        && rebuilt.as_os_str() == file;
    match is_good {
        true => Ok(()),
        false => Err(BadPlan(format!(
            "{task} names {file:?}, which is no file inside the project"
        ))),
    }
}

#[cfg(test)]
pub mod testing {
    use super::*;

    /// A task that changes a file of its own.
    pub fn task(name: &str, size: Size, after: &[usize]) -> Task {
        Task {
            name: name.into(),
            size,
            after: after.to_vec(),
            brief: Brief {
                files: vec![format!("{name}.txt")],
                change: format!("change {name}"),
                leave_alone: "the rest".into(),
                checked_by: "the tests".into(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn written(name: &str, files: &[&str], after: &[&str]) -> Value {
        json!({
            "name": name, "size": "small", "files": files, "after": after,
            "change": "do it", "leave_alone": "", "checked_by": "the tests",
        })
    }

    fn read(tasks: &[Value]) -> Result<Plan, BadPlan> {
        Plan::read(&json!({ "tasks": tasks }).to_string())
    }

    fn refused(tasks: &[Value], why: &str) {
        let error = read(tasks).unwrap_err().to_string();
        assert!(error.contains(why), "{error}");
    }

    #[test]
    fn a_plan_is_read_with_words_around_it() {
        let plan =
            json!({ "tasks": [written("a", &["a.rs"], &[]), written("b", &["a.rs"], &["a"])] });
        let plan = Plan::read(&format!("Here it is:\n```json\n{plan}\n```\nDone.")).unwrap();
        assert_eq!(plan.tasks[1].after, [0]);
        assert_eq!(plan.tasks[0].brief.files, ["a.rs"]);
        assert_eq!(plan.tasks[0].brief.change, "do it");
    }

    #[test]
    fn an_answer_without_a_plan_is_refused() {
        for answer in ["", "I can't do that.", "} {", "{\"tasks\": 3}"] {
            assert!(Plan::read(answer).is_err(), "{answer}");
        }
        assert!(Plan::read(&format!("{{{}}}", " ".repeat(MAX_PLAN))).is_err());
        let mut extra = written("a", &["a"], &[]);
        extra["run"] = json!("rm");
        refused(&[extra], "unknown field");
        refused(&[], "no tasks");
        let many: Vec<_> = (0..=MAX_TASKS)
            .map(|at| written(&format!("t{at}"), &[&format!("f{at}")], &[]))
            .collect();
        refused(&many, "at most 40");
        assert!(read(&many[..MAX_TASKS]).is_ok());
    }

    #[test]
    fn a_name_is_plain_and_used_once() {
        let longest = "a".repeat(40);
        assert!(read(&[written(&longest, &["a"], &[])]).is_ok());
        let long = "a".repeat(41);
        for name in ["", "A", "a b", "../a", "-a", "a-", "a/b", "whole", &long] {
            refused(&[written(name, &["a"], &[])], "is no name for a task");
        }
        refused(
            &[written("a", &["a"], &[]), written("a", &["b"], &[])],
            "two tasks are called a",
        );
    }

    #[test]
    fn a_task_names_only_files_inside_the_project() {
        for file in [
            "",
            "/etc/passwd",
            "../x",
            "a/../b",
            "./a",
            "a//b",
            "a/",
            ".git/config",
            "a/.GIT/hooks",
            "a\0b",
        ] {
            refused(&[written("a", &[file], &[])], "no file inside the project");
        }
        refused(&[written("a", &[], &[])], "names no file");
        assert!(read(&[written("a", &[".github/x.yml", "a b/c"], &[])]).is_ok());
    }

    #[test]
    fn a_brief_says_what_to_change_and_how_it_is_checked() {
        for field in ["change", "checked_by"] {
            let mut task = written("a", &["a"], &[]);
            task[field] = json!(" \n");
            refused(&[task], "must say");
        }
    }

    #[test]
    fn tasks_that_wait_in_a_ring_or_for_nobody_are_refused() {
        refused(&[written("a", &["a"], &["b"])], "which is no task here");
        refused(&[written("a", &["a"], &["a"])], "wait for each other");
        refused(
            &[
                written("a", &["a"], &["c"]),
                written("b", &["b"], &["a"]),
                written("c", &["c"], &["b"]),
            ],
            "wait for each other",
        );
    }

    /// Every way through such a plan would be more than a job could ever walk.
    #[test]
    fn a_plan_in_which_all_wait_for_all_is_read_at_once() {
        let names: Vec<_> = (0..MAX_TASKS).map(|at| format!("t{at}")).collect();
        let dense: Vec<_> = (0..MAX_TASKS)
            .map(|at| {
                let twice = names[..at].iter().chain(&names[..at]);
                let after: Vec<_> = twice.map(String::as_str).collect();
                written(&names[at], &["same.txt"], &after)
            })
            .collect();
        assert!(read(&dense).is_ok());
    }

    #[test]
    fn two_tasks_on_one_file_must_wait_for_one_another() {
        let first = written("a", &["x", "y"], &[]);
        refused(
            &[first.clone(), written("b", &["y"], &[])],
            "both change \"y\"",
        );
        // Waiting through a third one is enough, in either order of writing.
        let last = written("c", &["y"], &["b"]);
        let middle = written("b", &["z"], &["a"]);
        assert!(read(&[first.clone(), middle.clone(), last.clone()]).is_ok());
        assert!(read(&[last, middle, first]).is_ok());
    }
}
