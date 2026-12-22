//! Merges a branch into the current one, and says beforehand what that will do.
//! What comes after a conflict is in `merge/`. The rules are in
//! docs/rook-git.md.

use std::collections::HashSet;
use std::os::unix::fs::PermissionsExt;

use serde::Serialize;

use super::branch::{Place, commit_at, is_servers_copy, may_be_default};
use super::commit::identity;
use super::confirm::{Action, Confirmations, Dangerous, Question, State};
use super::read::{Name, Reader, Record as Changed, failed, hex, text};
use super::run::{Args, Cancel, Deadline, GitError, Held, KNOWS_ATTR_SOURCE, Options};
use super::status::{CHANGE_LIMIT, Operation, Status};
use super::switch::{
    By, COMPARE_LIMIT, SwitchError, Switched, check_files, is_partial, look_again, moving,
};
use super::sync::distance;
use left::Computed;
use record::Record;

pub mod abort;
pub mod edit;
mod error;
mod left;
pub mod now;
pub(super) mod record;
pub mod settle;

pub use error::{MergeError, Partly};

/// What a merge would do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The other branch has nothing that is not here.
    NothingNew,
    /// There is nothing new here, so the branch only moves to the other one's
    /// commit. No merge commit is made.
    Forward,
    /// Both sides fit together.
    Clean,
    /// Both sides changed the same place in these files.
    Conflicts(Vec<Name>),
}

/// What was shown before a merge, and what must still hold when it begins. Only
/// `look` makes one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ToMerge {
    /// The current branch.
    pub into: Name,
    into_commit: String,
    #[serde(skip)]
    from: Place,
    /// The branch to merge, for showing.
    pub from_shown: String,
    from_commit: String,
    /// How many commits it brings.
    pub commits: u32,
    pub outcome: Outcome,
    /// `into` is the default branch, or may be it: `ask_to_merge` first.
    pub is_default: bool,
    /// `from` is what a server has of `into`, so a pull request makes no sense.
    pub is_servers_copy: bool,
    /// The commit or tree that the files will be as.
    result: String,
}

impl ToMerge {
    fn action(&self) -> Action {
        // In hex, since two names can look the same.
        let from = hex(self.from.whole().bytes());
        Action {
            kind: Dangerous::MergeIntoDefault,
            target: format!("{} {from}", hex(self.into.bytes())),
        }
    }

    fn state(&self) -> State {
        State::new(&[
            ("into", &self.into_commit),
            ("from", &self.from_commit),
            ("result", &self.result),
        ])
    }

    fn message(&self) -> String {
        let what = match self.from {
            Place::Remote(_) => "remote-tracking branch",
            Place::Current | Place::Local(_) => "branch",
        };
        let into = self.into.shown();
        format!("Merge {what} '{}' into {into}", self.from_shown)
    }
}

/// How a merge ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Merged {
    NothingNew,
    Done(Box<Done>),
    /// It is under way: `now::now` says what is left to do.
    Stopped {
        /// Files in conflict. None when a hook or Git stopped it: see `note`.
        conflicts: Vec<Name>,
        note: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Done {
    pub commits: u32,
    /// The branch only moved forward.
    pub is_forward: bool,
    pub files: Switched,
    /// A command that undoes the merge until it is pushed. It keeps
    /// uncommitted changes, or refuses.
    pub undo: String,
}

/// Says what merging `from` would do, or why it can't be done now. It changes
/// no file, no branch and not the index. Computing the merge leaves unused
/// objects in the Git folder, which Git clears away by itself.
///
/// Whether this is the default branch may be asked of the server.
pub fn look(reader: &Reader<'_>, from: &Place) -> Result<ToMerge, MergeError> {
    let status = reader.tracked_status()?;
    // Before the branch: during a rebase there is none.
    check_nothing_unfinished(reader, &status)?;
    let into = status.branch.ok_or(MergeError::NoBranch)?;
    let is_default = may_be_default(reader, &into)?;
    let held = reader.git.hold(reader.path)?;
    let (seen, _) = prepare(reader, &held, from, is_default)?;
    if seen.to_merge.into != into {
        return Err(MergeError::Stale);
    }
    Ok(seen.to_merge)
}

/// The question before a merge into the default branch. None when no question
/// is needed.
pub fn ask_to_merge(
    reader: &Reader<'_>,
    confirmations: &Confirmations,
    seen: &ToMerge,
) -> Result<Option<Question>, MergeError> {
    if !seen.is_default || seen.outcome == Outcome::NothingNew {
        return Ok(None);
    }
    let into = seen.into.shown();
    let from = &seen.from_shown;
    let why = if seen.is_servers_copy {
        "This brings in the server's new commits."
    } else {
        "Others build on that one. The usual way is a pull request: push your branch and open one, so that the change can be looked at and checked first."
    };
    let description = format!(
        "Merge {from} into {into}? {into} is the default branch, or may be it. {why} This merge stays on this PC until you push."
    );
    let question = confirmations
        .ask(reader.path, seen.action(), seen.state(), description)
        .map_err(|e| failed(format!("Rook could not make a confirmation: {e}")))?;
    Ok(Some(question))
}

/// Merges what `seen` stands for, or refuses. At a conflict it stops, and
/// `now`, `settle` and `abort` go on from there. The owner's hooks run, and a
/// signing key may ask for its passphrase in a window.
pub fn merge(
    reader: &Reader<'_>,
    confirmations: &Confirmations,
    token: Option<&str>,
    seen: &ToMerge,
) -> Result<Merged, MergeError> {
    let is_default = may_be_default(reader, &seen.into)?;
    // From the checks to the end, no other change by Rook can come between.
    let held = reader.git.hold(reader.path)?;
    let (ready, before) = prepare(reader, &held, &seen.from, is_default)?;
    let now = &ready.to_merge;
    if now.outcome == Outcome::NothingNew {
        return Ok(Merged::NothingNew);
    }
    if is_default {
        confirmations
            .check(token, reader.path, &now.action(), &now.state())
            .map_err(GitError::Refused)?;
    }
    if now != seen {
        return Err(MergeError::Stale);
    }
    if now.outcome == Outcome::Forward {
        let args = Args::fast_forward(&now.into, &now.from_commit);
        let ran = held.run(&args, moving(reader)).map(|output| output.stderr);
        return ended(reader, &ready, &before, ran);
    }

    // Git would otherwise make up a name from the login and the PC.
    identity(reader).map_err(MergeError::Commit)?;
    let names = ready.names();
    let permissions = permissions_before(reader, &names);
    look_once_more(reader, &ready.changes)?;
    let args = Args::merge_commit(&now.into, &now.from_commit, &now.message());
    let options = Options {
        windows: true,
        ..moving(reader)
    };
    let ran = held.run(&args, options).map(|output| output.stderr);

    // Without the owner's cancel, which may just have stopped the merge.
    let after = Reader::new(reader.git, reader.path);
    if !is_under_way(&after, now) {
        return ended(reader, &ready, &before, ran);
    }
    let noted = note_down(reader, now, &names, &permissions);
    stopped(&after, noted, ran)
}

fn check_nothing_unfinished(reader: &Reader<'_>, status: &Status) -> Result<(), MergeError> {
    match status.operation {
        None => Ok(()),
        // Rook can finish or abort only one of a single branch.
        Some(Operation::Merge) if record::heads(reader)?.len() > 1 => {
            Err(MergeError::SeveralBranches)
        }
        Some(operation) => Err(MergeError::Unfinished(operation)),
    }
}

/// A merge that every check allows.
struct Prepared {
    to_merge: ToMerge,
    /// The files it changes. None has a change of the owner's, and nothing is
    /// in the place of a new one.
    changes: Vec<Changed>,
}

impl Prepared {
    /// Every file that the merge changes or that will be in conflict. One in
    /// conflict can stay as it is.
    fn names(&self) -> Vec<Name> {
        let mut names: Vec<Name> = self.changes.iter().map(|c| c.path.clone()).collect();
        if let Outcome::Conflicts(files) = &self.to_merge.outcome {
            names.extend_from_slice(files);
        }
        names.sort();
        names.dedup();
        names
    }
}

/// Every reason to refuse, and what the merge would do. `held` is needed
/// because Git stores what it computes.
fn prepare(
    reader: &Reader<'_>,
    held: &Held<'_>,
    from: &Place,
    is_default: bool,
) -> Result<(Prepared, Status), MergeError> {
    // Computing a merge needs 2.38, and aborting one exactly needs this.
    if reader.git.version() < KNOWS_ATTR_SOURCE {
        return Err(MergeError::OldGit(reader.git.version()));
    }
    let before = reader.tracked_status()?;
    check_nothing_unfinished(reader, &before)?;
    let into = before.branch.clone().ok_or(MergeError::NoBranch)?;
    let into_commit = before.commit.clone().ok_or(MergeError::NoCommits)?;
    // Also changes that are not in the way: after an abort nobody could tell
    // them from the merge's.
    if before.total > 0 {
        return Err(MergeError::LocalChanges {
            files: before.changes.iter().map(|c| c.path.clone()).collect(),
            more: before.total > before.changes.len(),
        });
    }
    let from_commit = commit_at(reader, &from.whole())?.ok_or(MergeError::NoSuchBranch)?;
    if !are_related(reader, &into_commit, &from_commit)? {
        return Err(MergeError::Unrelated);
    }
    let apart = distance(reader, &into_commit, &from_commit)?;
    let (outcome, result) = match (apart.ahead, apart.behind) {
        (_, 0) => (Outcome::NothingNew, into_commit.clone()),
        (0, _) => (Outcome::Forward, from_commit.clone()),
        _ => compute(reader, held, &from_commit)?,
    };
    let changes = if outcome == Outcome::NothingNew {
        Vec::new()
    } else {
        check_changes(reader, &result, &before)?
    };
    let to_merge = ToMerge {
        is_servers_copy: is_servers_copy(reader, from, &into)?,
        into,
        into_commit,
        from: from.clone(),
        from_shown: from.short().shown(),
        from_commit,
        commits: apart.behind,
        outcome,
        is_default,
        result,
    };
    Ok((Prepared { to_merge, changes }, before))
}

fn are_related(reader: &Reader<'_>, here: &str, there: &str) -> Result<bool, GitError> {
    match reader.read(&Args::new("merge-base").name(here).name(there)) {
        Ok(_) => Ok(true),
        Err(GitError::Failed { code: Some(1), .. }) => Ok(false),
        Err(e) => Err(e),
    }
}

/// The merge as Git would do it, with the tree of files it results in. Files in
/// conflict are in there with their conflict markers.
fn compute(
    reader: &Reader<'_>,
    held: &Held<'_>,
    from_commit: &str,
) -> Result<(Outcome, String), MergeError> {
    let options = Options {
        cancel: reader.cancel.cloned(),
        no_fetch: true,
        one_is_an_answer: true,
        ..Options::default()
    };
    let output = match held.run(&Args::merge_preview(from_commit), options) {
        Ok(output) => output,
        // Content that only the server has would have to be fetched first.
        Err(GitError::Failed { .. }) if is_partial(reader)? => {
            return Err(MergeError::MissingContent);
        }
        Err(e) => return Err(e.into()),
    };
    let mut parts = output.stdout.split(|&b| b == 0);
    let tree = text(parts.next().unwrap_or_default())?;
    if tree.is_empty() || !tree.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(failed(format!(
            "Git could not compute the merge: {}",
            output.stderr
        ))
        .into());
    }
    let names = parts.filter(|name| !name.is_empty()).map(Name::new);
    // Git's exit code decides: some conflicts have no file.
    let outcome = if output.is_one {
        Outcome::Conflicts(names.collect())
    } else {
        Outcome::Clean
    };
    Ok((outcome, tree))
}

/// Every reason in the files not to merge. `result` is what they will be as.
fn check_changes(
    reader: &Reader<'_>,
    result: &str,
    before: &Status,
) -> Result<Vec<Changed>, MergeError> {
    let changes = check_files(reader, result, before).map_err(|e| match e {
        SwitchError::MissingContent => MergeError::MissingContent,
        e => e.into(),
    })?;
    // `abort` goes by the status, which lists no more than this.
    if changes.len() > CHANGE_LIMIT {
        return Err(MergeError::TooMany);
    }
    let names: HashSet<&Name> = changes.iter().map(|change| &change.path).collect();
    if let Some(name) = reader.not_looked_at(&names)?.first() {
        return Err(MergeError::NotLookedAt(name.clone()));
    }
    Ok(changes)
}

/// Straight before Git starts: a merge overwrites an ignored file that appeared
/// since the checks. Nothing can close the rest of that gap.
fn look_once_more(reader: &Reader<'_>, changes: &[Changed]) -> Result<(), MergeError> {
    let found = reader.in_the_way_of(changes)?;
    if found.is_empty() {
        return Ok(());
    }
    Err(SwitchError::InTheWay(found).into())
}

fn permissions_before(reader: &Reader<'_>, names: &[Name]) -> Vec<(Name, u32)> {
    let permissions = |name: &Name| {
        let meta = reader.path.join(name).symlink_metadata().ok()?;
        let mode = meta.permissions().mode() & 0o777;
        meta.is_file().then(|| (name.clone(), mode))
    };
    names.iter().filter_map(permissions).collect()
}

/// Notes down the merge that has stopped, for its abort.
fn note_down(
    reader: &Reader<'_>,
    seen: &ToMerge,
    names: &[Name],
    permissions: &[(Name, u32)],
) -> Result<(), GitError> {
    let begun = record::begun(reader)?;
    // The owner's stop may just have ended the merge. Another one ends this.
    let again = reader.cancel.map(Cancel::next).unwrap_or_default();
    let after = Reader::new(reader.git, reader.path).cancel(&again);
    let computed = Computed {
        head: &seen.into_commit,
        result: &seen.result,
        permissions,
    };
    let left = left::marks(&after, &computed, &names.iter().collect::<Vec<_>>())?;
    Record::new(seen, begun, permissions, &left).write(&after)
}

fn is_under_way(after: &Reader<'_>, seen: &ToMerge) -> bool {
    let is_ours = |now: Status| {
        now.operation == Some(Operation::Merge) && now.commit.as_ref() == Some(&seen.into_commit)
    };
    after.tracked_status().is_ok_and(is_ours)
        && record::heads(after).is_ok_and(|heads| heads == [seen.from_commit.clone()])
}

/// Git stopped before the commit: at a conflict, or because of a hook.
fn stopped(
    after: &Reader<'_>,
    noted: Result<(), GitError>,
    ran: Result<String, GitError>,
) -> Result<Merged, MergeError> {
    let status = after.tracked_status()?;
    let conflicts = status.changes.iter().filter(|c| c.conflict.is_some());
    let conflicts = conflicts.map(|change| change.path.clone()).collect();
    let mut note = match ran {
        Ok(written)
        | Err(GitError::Failed {
            message: written, ..
        }) => written.trim().to_string(),
        Err(e) => e.to_string(),
    };
    if let Err(e) = noted {
        note.push_str(&format!("\n{e} An abort will ask first."));
    }
    Ok(Merged::Stopped { conflicts, note })
}

/// Looks whether the branch is where it was to go.
fn ended(
    reader: &Reader<'_>,
    ready: &Prepared,
    before: &Status,
    ran: Result<String, GitError>,
) -> Result<Merged, MergeError> {
    let seen = &ready.to_merge;
    let is_forward = seen.outcome == Outcome::Forward;
    let after = Reader::new(reader.git, reader.path);
    let arrived = |now: &Status| {
        let Some(commit) = now.commit.as_ref().filter(|_| {
            now.branch.as_ref() == Some(&seen.into) && now.operation != Some(Operation::Merge)
        }) else {
            return false;
        };
        if is_forward {
            return *commit == seen.from_commit;
        }
        parents(&after, commit)
            .is_ok_and(|parents| parents == [&*seen.into_commit, &*seen.from_commit])
    };
    // The owner's stop may just have ended the merge. Another one ends the
    // comparing.
    let within = Deadline::new(COMPARE_LIMIT, reader.cancel.map(Cancel::next));
    let files = look_again(
        reader,
        By::Merge,
        arrived,
        before,
        &ready.changes,
        ran,
        &within,
    )?;
    Ok(Merged::Done(Box::new(Done {
        commits: seen.commits,
        is_forward,
        files,
        undo: format!("git reset --keep {}", seen.into_commit),
    })))
}

/// As they are stored, whatever `refs/replace` says.
fn parents(reader: &Reader<'_>, commit: &str) -> Result<Vec<String>, GitError> {
    let args = Args::new("rev-list")
        .opt("--parents")
        .opt("--max-count=1")
        .name(commit)
        .opt("--");
    let line = text(&reader.stored().read_line(&args)?)?;
    Ok(line.split(' ').skip(1).map(String::from).collect())
}

#[cfg(test)]
mod tests;
