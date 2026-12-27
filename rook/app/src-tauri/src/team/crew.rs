//! The real crew of a job: a manager that plans, coders in copies of their own
//! and a reviewer in a session of its own, each told only what its role may know.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use super::Role;
use super::agent::{self, Desk};
use super::bible::Bible;
use super::hand_in;
use super::job::{Control, Crew, MAX_TRIES, Source, Trouble, Verdict};
use super::orientation::{Rules, Task as Told, Work};
use super::plan::{FORM, Plan, Task};
use crate::git::copies::{Copies, NotTaken};
use crate::git::run::Git;
use crate::policy::{Policy, Refusal};

const REVIEW: &str = "Check the change now. Your answer begins with a line that holds only PASS or \
     only FINDINGS. After FINDINGS, say what is wrong and where, one line for each.";

/// Where the copies of every job go: `rook-jobs` in the cache folder. Not in
/// `~/.local`, which Rook guards for the login, nor among the owner's projects.
/// What was kept is on a branch of the project, so a lost copy loses no such work.
pub fn place(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let folder = |name| {
        var(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let cache = folder("XDG_CACHE_HOME").or_else(|| Some(folder("HOME")?.join(".cache")))?;
    Some(cache.join("rook-jobs"))
}

/// The words for each role: the owner's, or else Rook's.
pub type Words = HashMap<&'static str, String>;

pub struct Team<'a> {
    pub desk: &'a Desk,
    pub git: &'a Git,
    pub copies: &'a Copies,
    pub words: &'a Words,
    /// The model that reviews.
    pub reviewer: String,
    /// Each task's newest commit, by the task's name.
    pub taken: Mutex<HashMap<String, String>>,
}

/// Has the manager split what the owner asks for into tasks. `folder` is the
/// project, which it can only read. A plan that can't be used goes back to it
/// with the reason.
pub fn plan(
    desk: &Desk,
    words: &Words,
    manager: &str,
    folder: &Path,
    asked: &str,
    control: &Control,
) -> Result<Plan, Trouble> {
    let task = Told::Manager {
        notes: &[],
        chat: asked,
        done: None,
    };
    let first = format!(
        "{}\n\n{FORM}",
        told(desk, words, manager, folder, Role::Manager, task)?
    );
    let mut prompt = first.clone();
    let mut tries = 1;
    loop {
        let answer = agent::ask(desk, manager, folder, &prompt, control)?;
        match Plan::read(&answer) {
            Ok(plan) => return Ok(plan),
            Err(why) if tries == MAX_TRIES => {
                return Err(Trouble::Failed(format!(
                    "the manager made no usable plan: {why}"
                )));
            }
            Err(why) => prompt = format!("{first}\n\nYour last plan could not be used: {why}."),
        }
        tries += 1;
    }
}

/// Rook's rules as they are now, and the real path of a folder they let agents
/// work in.
fn place_of(desk: &Desk, folder: &Path) -> Result<(Policy, PathBuf), Trouble> {
    let refused = |why: Refusal| Trouble::Broken(why.for_owner());
    let policy = Policy::new(&desk.var).map_err(refused)?;
    let folder = policy.session_folder(folder).map_err(refused)?;
    Ok((policy, folder))
}

/// The orientation of `role` for its task in `folder`.
fn told(
    desk: &Desk,
    words: &Words,
    model: &str,
    folder: &Path,
    role: Role,
    task: Told<'_>,
) -> Result<String, Trouble> {
    let chosen = (desk.engine)(model).map_err(Trouble::SourceGone)?;
    let (policy, folder) = place_of(desk, folder)?;
    let bible = Bible::read(
        &policy,
        chosen.engine.kind(),
        &folder,
        chosen.max_message / 2,
    );
    // No role works without rules that are there but can't be used.
    if let Bible::Unusable(_) = bible {
        return Err(Trouble::Broken(bible.note().unwrap_or_default()));
    }
    let own = words.get(role.key()).map(String::as_str);
    let words = own.unwrap_or(role.default_words()).to_string();
    Ok(Rules { bible, words }.for_task(task))
}

impl Crew for Team<'_> {
    fn code(
        &self,
        source: &Source,
        task: &Task,
        findings: &[String],
        control: &Control,
    ) -> Result<Work, Trouble> {
        let broken = |error: crate::git::run::GitError| Trouble::Broken(error.to_string());
        let copy = self.copies.of_task(self.git, &task.name).map_err(broken)?;
        let brief = &task.brief;
        let orientation = Told::Coder { brief, findings };
        let model = &source.name;
        let prompt = told(
            self.desk,
            self.words,
            model,
            &copy,
            Role::Coder,
            orientation,
        )?;
        let prompt = format!("{prompt}\n\n{}", hand_in::FORM);
        let answer = agent::ask(self.desk, model, &copy, &prompt, control)?;
        let files = hand_in::read(&answer).map_err(Trouble::Failed)?;
        let (policy, copy) = place_of(self.desk, &copy)?;
        hand_in::write(&policy, &copy, &brief.files, &files, control).map_err(Trouble::Failed)?;
        let message = format!("{}\n\n{}\n", task.name, brief.change.trim());
        let taken = self
            .copies
            .take(self.git, &task.name, &brief.files, &message)
            .map_err(|error| match error {
                NotTaken::Coder(why) => Trouble::Failed(why),
                NotTaken::Git(error) => broken(error),
            })?;
        let mut all = self.taken.lock().unwrap_or_else(PoisonError::into_inner);
        all.insert(task.name.clone(), taken.commit);
        Ok(Work {
            change: taken.patch,
            checks: "Rook ran no tests: it can't yet.".into(),
        })
    }

    fn review(&self, task: &Task, work: &Work, control: &Control) -> Result<Verdict, String> {
        let copy = self.copies.of_task(self.git, &task.name);
        let copy = copy.map_err(|error| error.to_string())?;
        let brief = &task.brief;
        let orientation = Told::Reviewer { brief, work };
        let model = &self.reviewer;
        let said = |trouble: Trouble| trouble.to_string();
        let prompt = told(
            self.desk,
            self.words,
            model,
            &copy,
            Role::Reviewer,
            orientation,
        );
        let prompt = format!("{}\n\n{REVIEW}", prompt.map_err(said)?);
        // Something the coder can mend, unlike a review that fails.
        if prompt.len() > (self.desk.engine)(model)?.max_message {
            let why = "the change is too long for the reviewer's model; make a smaller one";
            return Ok(Verdict::Findings(why.into()));
        }
        let ask = || {
            let answer = agent::ask(self.desk, model, &copy, &prompt, control);
            verdict(&answer.map_err(said)?)
        };
        // One unclear or broken answer says nothing about the work.
        ask().or_else(|_| ask())
    }

    fn keep(&self, task: &Task) -> Result<(), String> {
        let all = self.taken.lock().unwrap_or_else(PoisonError::into_inner);
        let commit = all.get(&task.name).cloned();
        drop(all);
        let commit = commit.ok_or("there is no work to keep")?;
        let kept = self.copies.keep(self.git, &commit);
        kept.map_err(|error| error.to_string())?;
        // The work is on the job's branch, so a copy that stays costs only room.
        drop(self.copies.remove(self.git, &task.name));
        Ok(())
    }
}

/// Only a clear PASS passes.
fn verdict(answer: &str) -> Result<Verdict, String> {
    let answer = answer.trim();
    let (first, rest) = answer.split_once('\n').unwrap_or((answer, ""));
    match (first.trim(), rest.trim()) {
        ("PASS", _) => Ok(Verdict::Pass),
        ("FINDINGS", what) if !what.is_empty() => Ok(Verdict::Findings(what.into())),
        _ => Err("the reviewer gave no clear answer".into()),
    }
}

#[cfg(test)]
pub(super) mod tests;
