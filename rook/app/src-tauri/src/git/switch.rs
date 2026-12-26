//! Switches branches, or refuses and leaves every file as it was. It never
//! offers to throw changes away. The rules are in docs/rook-git.md.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::time::Duration;

use serde::Serialize;

use super::branch::{BranchError, commit_at, in_use, only_at_head, quoted, whole_local};
use super::merge::abort::{keeping_closed, said};
use super::overwrite::InTheWay;
use super::read::{NAMES_SHOWN, Name, Reader, Record, SUBMODULE, list};
use super::run::{Args, Cancel, Deadline, GitError, KNOWS_ATTR_SOURCE, Options, Version};
use super::status::{Operation, Status};

/// Long: a switch can write a whole project, and stopping one leaves it in the
/// middle.
const SWITCH_LIMIT: Duration = Duration::from_secs(15 * 60);

/// Shows the files that a text does not name. Without the last option, a whole
/// folder can be one line.
const SHOW_ALL: &str = "git status --ignored --untracked-files=all";

/// Goes with every `SHOW_ALL` in an error's text.
fn own_too(by: By) -> String {
    format!(
        "It also shows changes and files of your own, which are not from the {by}: leave those alone."
    )
}

/// How long comparing the files that a stopped switch left may take in all.
pub(super) const COMPARE_LIMIT: Duration = Duration::from_secs(20);

/// How many files one call compares.
const COMPARED_AT_ONCE: usize = 200;

/// What replaces the files. A pull (`sync.rs`) and a merge (`merge.rs`) go the
/// same way as a switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Switch,
    Pull,
    Merge,
}

impl fmt::Display for By {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            By::Switch => "switch",
            By::Pull => "pull",
            By::Merge => "merge",
        })
    }
}

/// The repository is on the new branch.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Switched {
    /// What Git or a hook wrote. It can be an error or only a message: Git also
    /// ends well when it could not write a file.
    pub note: Option<String>,
    /// Files that are not as on the new branch.
    pub differ: Vec<Name>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SwitchError {
    /// A reason that also counts for other actions.
    Branch(BranchError),
    Unfinished(Operation),
    /// Files with changes of the owner's that the other branch would replace.
    LocalChanges(Vec<Name>),
    /// Too many changed files to know that none is in the way.
    TooManyChanges,
    InTheWay(InTheWay),
    /// HEAD is on no branch, and this many commits are on none either.
    LeavesCommits(u64),
    /// A partial clone that lacks files of the other branch.
    MissingContent,
    /// Git refused or a hook did, in these words, and nothing changed.
    NotSwitched(String),
    /// Still on the old branch, but the files are not as they were.
    Halfway(Box<Halfway>),
}

/// What a switch or a pull that ended in the middle left. None of these files
/// had a change of the owner's when it began. For a pull, "the other branch" is
/// the same one as the server has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Halfway {
    pub by: By,
    /// Files of the old branch that are gone, or hold exactly what one of the
    /// two branches has. Only for these does the text show a command.
    pub changed: Vec<Name>,
    /// Files of the old branch that can't be put back before something else is
    /// moved: a folder in their place, or a file or link above them.
    pub blocked: Vec<Name>,
    /// What is a submodule on one of the two branches.
    pub submodules: Vec<Name>,
    /// Files that were not there before, exactly as on the other branch.
    pub new: Vec<Name>,
    /// Files with any other content: from a filter, or an edit of the owner's
    /// right after Rook looked. Also those that Rook could not compare in time.
    pub not_known: Vec<Name>,
    /// Files that only the other branch has and that are staged, without those
    /// in `not_known`.
    pub staged: Vec<Name>,
    /// There are more changed files than Rook lists.
    pub more: bool,
    /// The top folder of the repository.
    pub top: Name,
    /// The installed Git, which can be too old for the commands.
    pub git: Version,
    pub why: GitError,
}

/// What the owner can run after a switch that ended in the middle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WayBack {
    pub commands: Vec<String>,
    /// The commands name all of `changed` and `staged`. The other lists never
    /// have a command.
    pub covers_all: bool,
}

impl fmt::Display for SwitchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SwitchError::Branch(e) => write!(f, "{e}"),
            SwitchError::Unfinished(operation) => write!(
                f,
                "A {operation} is half finished here: finish or stop it before you switch."
            ),
            SwitchError::LocalChanges(files) => write!(
                f,
                "The other branch has other content for files that are changed here, so nothing was done. Commit your changes first, but not files that are left from a switch that ended in the middle:\n{}",
                list(&files.iter().collect::<Vec<_>>(), false)
            ),
            SwitchError::TooManyChanges => f.write_str(
                "So many files are changed here that Rook can't tell whether one is in the way, so nothing was done. Commit your changes first, but not files that are left from a switch that ended in the middle.",
            ),
            SwitchError::InTheWay(found) => write!(
                f,
                "The other branch would overwrite files that Git ignores or does not track, so nothing was done. Move or rename these first:\n{}",
                list(&found.files.iter().collect::<Vec<_>>(), found.more)
            ),
            SwitchError::LeavesCommits(count) => write!(
                f,
                "You are on no branch, and {count} commit(s) here are on no branch either. Create a branch here first, or they would be hard to find again."
            ),
            SwitchError::MissingContent => f.write_str(
                "This clone was made without all files, and some of the other branch are missing. Rook does not fetch them by itself: switch once in a terminal, with `git switch`.",
            ),
            SwitchError::NotSwitched(message) => {
                write!(f, "Git did not switch, and nothing changed:\n{message}")
            }
            SwitchError::Halfway(halfway) => write!(f, "{halfway}"),
        }
    }
}

impl std::error::Error for SwitchError {}

impl From<BranchError> for SwitchError {
    fn from(e: BranchError) -> SwitchError {
        SwitchError::Branch(e)
    }
}

impl From<GitError> for SwitchError {
    fn from(e: GitError) -> SwitchError {
        SwitchError::Branch(e.into())
    }
}

impl fmt::Display for Halfway {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let by = self.by;
        let own_too = own_too(by);
        let still = match by {
            By::Switch => "you are still on the old branch",
            By::Pull | By::Merge => "the branch is still at its old commit",
        };
        write!(
            f,
            "{}\n\nThe {by} stopped in the middle; {still}. Don't commit the files below. The steps lose any edit you make to them now, so save a copy first, and don't put anything else in their place.",
            self.why
        )?;
        let (typed, not_typed): (Vec<&Name>, Vec<&Name>) = self
            .changed
            .iter()
            .partition(|name| self.can_be_typed(name));
        let not_known = format!(
            "Rook can't tell whether the {by}, a filter or you wrote these. Copy each one somewhere else first and compare the copy with what you expect. Only then put the file back, or remove it if it is new. `{SHOW_ALL}` shows how. {own_too} These are the files:"
        );
        let new = format!("These are new and came from the {by}. Remove them by hand:");
        let typed_about =
            format!("These are gone or changed by the {by}. The command below puts them back:");
        for (files, about) in [
            (self.not_known.iter().collect(), not_known.as_str()),
            (
                self.blocked.iter().collect(),
                "Something else is now in the place of these files, or of a folder above them. Move what is there somewhere else first, and only then put the files back. `git status` shows how:",
            ),
            (
                self.submodules.iter().collect(),
                "These are submodules on one of the two branches. Rook shows no command for them, because work inside them could be lost. `git status` shows what is different:",
            ),
            (self.new.iter().collect(), new.as_str()),
            (
                not_typed,
                "These have to be put back too, but Rook shows no command for them, because a name or the folder can't be typed safely in every shell. `git status` shows how:",
            ),
            (typed, typed_about.as_str()),
        ] {
            if !files.is_empty() {
                write!(f, "\n\n{about}\n{}", list(&files, false))?;
            }
        }

        let WayBack {
            commands,
            covers_all,
        } = self.way_back();
        if !commands.is_empty() {
            f.write_str(
                "\n\nThen run this in a terminal. It runs your own filters, such as Git LFS: if one of them was the problem, repair or turn it off first, and run this again until it ends well.",
            )?;
            if self.git < KNOWS_ATTR_SOURCE {
                write!(
                    f,
                    " It needs Git {KNOWS_ATTR_SOURCE} or newer, and this is Git {}: update Git first.",
                    self.git
                )?;
            }
            if !covers_all {
                f.write_str(" It covers only the files named in it, not all that are left.")?;
            }
            write!(f, "\n{}", commands.join("\n"))?;
        }
        let lists = [
            &self.changed,
            &self.blocked,
            &self.submodules,
            &self.new,
            &self.not_known,
        ];
        if !covers_all || lists.iter().any(|files| files.len() > NAMES_SHOWN) {
            write!(
                f,
                "\n\nNot all files are named above: `{SHOW_ALL}` shows the others. {own_too} After the steps, try the {by} again: it names only files that the {by} touches."
            )?;
        }
        Ok(())
    }
}

impl Halfway {
    /// The commands that take `staged` out of the index and put `changed` back.
    pub fn way_back(&self) -> WayBack {
        let mut commands = Vec::new();
        let mut covered = 0;
        for (options, files) in [
            ("--staged", &self.staged),
            ("--source=HEAD --staged --worktree", &self.changed),
        ] {
            let names = files.iter().filter(|name| self.can_be_typed(name));
            let names: Vec<String> = names.filter_map(quoted).take(NAMES_SHOWN).collect();
            covered += names.len();
            if let (Some(top), false) = (quoted(&self.top), names.is_empty()) {
                // Without the first option, a file called `*` would stand for
                // all. Without the second, the other branch's `.gitattributes`
                // could decide on line ends and filters.
                commands.push(format!(
                    "git -C {top} --literal-pathspecs --attr-source=HEAD restore {options} --no-recurse-submodules -- {}",
                    names.join(" ")
                ));
            }
        }
        WayBack {
            commands,
            covers_all: !self.more && covered == self.staged.len() + self.changed.len(),
        }
    }

    fn can_be_typed(&self, name: &Name) -> bool {
        quoted(&self.top).is_some() && quoted(name).is_some()
    }
}

/// Switches to a local branch.
pub fn switch(reader: &Reader<'_>, name: &Name) -> Result<Switched, SwitchError> {
    switch_within(COMPARE_LIMIT, reader, name)
}

fn switch_within(
    compare_limit: Duration,
    reader: &Reader<'_>,
    name: &Name,
) -> Result<Switched, SwitchError> {
    // From the checks to the end, no other change by Rook can come between.
    let held = reader.git.hold(reader.path)?;
    let before = reader.tracked_status()?;
    if before.branch.as_ref() == Some(name) {
        return Ok(Switched::default());
    }
    let changes = check(reader, name, &before)?;

    let args = Args::new("switch")
        .opt("--quiet")
        // Only a local branch, never a new one from a remote branch.
        .opt("--no-guess")
        // Git's own check for ignored files, for one that appears only now.
        .opt("--no-overwrite-ignore")
        .opt("--no-recurse-submodules")
        .name(name);
    let names: Vec<Name> = changes.iter().map(|change| change.path.clone()).collect();
    let ran = keeping_closed(reader, &names, || held.run(&args, moving(reader)));
    // The owner's stop may just have ended the switch. Another one ends the
    // comparing.
    let within = Deadline::new(compare_limit, reader.cancel.map(Cancel::next));
    let arrived = |now: &Status| now.branch.as_ref() == Some(name);
    look_again(reader, By::Switch, arrived, &before, &changes, ran, &within)
}

/// For the call that replaces the files.
pub(super) fn moving(reader: &Reader<'_>) -> Options<'static> {
    Options {
        time_limit: SWITCH_LIMIT,
        cancel: reader.cancel.cloned(),
        hooks: true,
        no_fetch: true,
        ..Options::default()
    }
}

/// Every reason to refuse. Returns what the switch will change: none of these
/// files has a change of the owner's, and the new ones are not there yet.
fn check(reader: &Reader<'_>, name: &Name, before: &Status) -> Result<Vec<Record>, SwitchError> {
    if let Some(operation) = before.operation {
        return Err(SwitchError::Unfinished(operation));
    }
    let Some(target) = commit_at(reader, &whole_local(name))? else {
        return Err(BranchError::NoSuchBranch.into());
    };
    match in_use(reader, name)? {
        // That another name leads to it only matters when it is deleted.
        None | Some(BranchError::PointedAtBy(_)) => {}
        Some(why) => return Err(why.into()),
    }
    if before.branch.is_none() {
        let count = only_at_head(reader)?;
        if count > 0 {
            return Err(SwitchError::LeavesCommits(count));
        }
    }
    check_files(reader, &target, before)
}

/// Every reason in the files not to go to the commit `target`. Returns what
/// that will change.
pub(super) fn check_files(
    reader: &Reader<'_>,
    target: &str,
    before: &Status,
) -> Result<Vec<Record>, SwitchError> {
    let changes = reader.changes_to(target)?;
    let missing = missing_from(reader, target)?;
    if changes
        .iter()
        .any(|change| missing.contains(&change.new_id))
    {
        return Err(SwitchError::MissingContent);
    }
    if before.total > before.changes.len() {
        return Err(SwitchError::TooManyChanges);
    }
    let changed_here = names_in(before);
    let changed: Vec<Name> = changes
        .iter()
        .filter(|change| changed_here.contains(&change.path))
        .map(|change| change.path.clone())
        .collect();
    if !changed.is_empty() {
        return Err(SwitchError::LocalChanges(changed));
    }
    let found = reader.in_the_way_of(&changes)?;
    if !found.is_empty() {
        return Err(SwitchError::InTheWay(found));
    }
    Ok(changes)
}

/// Every name in a status, old names of renamed files included.
fn names_in(status: &Status) -> HashSet<&Name> {
    let changes = status.changes.iter();
    changes
        .flat_map(|change| [Some(&change.path), change.from.as_ref()])
        .flatten()
        .collect()
}

/// Whether the clone was made without all files.
pub(super) fn is_partial(reader: &Reader<'_>) -> Result<bool, GitError> {
    let set = reader.settings(r"^(extensions\.partialclone|remote\..+\.promisor)$")?;
    Ok(!set.is_empty())
}

/// Ids of the target's files that a partial clone has not fetched. Without
/// this check, Git would find out after it has replaced other files.
fn missing_from(reader: &Reader<'_>, target: &str) -> Result<HashSet<String>, GitError> {
    if !is_partial(reader)? {
        return Ok(HashSet::new());
    }
    let list = Args::new("rev-list")
        .opt("--objects")
        .opt("--missing=print")
        .opt("--no-walk")
        .name(target)
        .opt("--");
    let list = reader.read(&list)?;
    Ok(list
        .split(|&b| b == b'\n')
        .filter_map(|line| line.strip_prefix(b"?"))
        .map(|id| String::from_utf8_lossy(id).into_owned())
        .collect())
}

/// Git's exit code does not say enough: a `post-checkout` hook that fails gives
/// its own after the switch, and Git ends well when it could not write a file.
/// So look, without the owner's cancel; `within` is only for comparing files.
/// `arrived` says whether the repository is where it was to go.
pub(super) fn look_again(
    reader: &Reader<'_>,
    by: By,
    arrived: impl Fn(&Status) -> bool,
    before: &Status,
    changes: &[Record],
    ran: Result<String, GitError>,
    within: &Deadline,
) -> Result<Switched, SwitchError> {
    let written = match &ran {
        Ok(written) => written.trim().to_string(),
        Err(e) => said(e),
    };
    let after = Reader::new(reader.git, reader.path);
    let now = match after.tracked_status() {
        Ok(now) => now,
        Err(e) => return Err(BranchError::Unsure(ran.err().unwrap_or(e)).into()),
    };
    let changed_now = names_in(&now);

    if arrived(&now) {
        // A file that should be gone is not in the status any more.
        let differs = |change: &&Record| {
            changed_now.contains(&change.path)
                || change.status == b'D' && after.is_file_at(&change.path)
        };
        let differ = changes.iter().filter(differs);
        return Ok(Switched {
            note: (!written.is_empty()).then_some(written),
            differ: differ.map(|change| change.path.clone()).collect(),
        });
    }
    let why = ran.err().unwrap_or_else(|| GitError::Failed {
        code: Some(0),
        message: written.clone(),
    });
    // Something else moved it, so nobody here knows how the files should be.
    if (&now.branch, &now.commit) != (&before.branch, &before.commit) {
        return Err(BranchError::Unsure(why).into());
    }
    let top = reader.path.canonicalize();
    let top = top.unwrap_or_else(|_| reader.path.to_path_buf());
    let mut left = Halfway {
        by,
        changed: Vec::new(),
        blocked: Vec::new(),
        submodules: Vec::new(),
        new: Vec::new(),
        not_known: Vec::new(),
        staged: Vec::new(),
        more: now.total > now.changes.len(),
        top: Name::new(top.as_os_str().as_encoded_bytes()),
        git: reader.git.version(),
        why,
    };
    sort_out(&after, changes, &changed_now, within, &mut left);
    let lists = [
        &left.changed,
        &left.blocked,
        &left.submodules,
        &left.new,
        &left.not_known,
        &left.staged,
    ];
    if lists.iter().any(|files| !files.is_empty()) {
        return Err(SwitchError::Halfway(Box::new(left)));
    }
    Err(match left.why {
        GitError::Failed { .. } => SwitchError::NotSwitched(written),
        e => e.into(),
    })
}

/// Puts each file that the switch left into one list, or a new one that is also
/// staged into two. Git writes the files first and moves to the branch last.
fn sort_out(
    reader: &Reader<'_>,
    changes: &[Record],
    changed_now: &HashSet<&Name>,
    within: &Deadline,
    left: &mut Halfway,
) {
    let is_submodule = |c: &Record| c.old_mode == SUBMODULE || c.new_mode == SUBMODULE;
    // New ones are looked for by name: no status shows those that Git ignores.
    let is_new = |c: &Record| c.status == b'A';
    let is_left = |c: &&Record| changed_now.contains(&c.path) || is_new(c);
    let left_there: Vec<&Name> = changes
        .iter()
        .filter(is_left)
        .filter(|c| !is_submodule(c) && reader.is_file_at(&c.path))
        .map(|c| &c.path)
        .collect();
    let ids = ids_of(reader, &left_there, within);
    let left_there: HashSet<&Name> = left_there.into_iter().collect();

    for change in changes.iter().filter(is_left) {
        let path = &change.path;
        let is_staged = is_new(change) && changed_now.contains(path);
        let is_there = left_there.contains(path);
        let id = ids.get(path);
        let is_known = id.is_some_and(|id| *id == change.new_id || *id == change.old_id);
        let list = if is_submodule(change) {
            if !changed_now.contains(path) {
                continue;
            }
            &mut left.submodules
        } else if is_there && !is_known {
            &mut left.not_known
        } else if is_new(change) {
            if is_staged {
                left.staged.push(path.clone());
            }
            if !is_there {
                continue;
            }
            &mut left.new
        } else if reader.is_blocked(path) {
            &mut left.blocked
        } else {
            &mut left.changed
        };
        list.push(path.clone());
    }
}

/// The ids Git would give to the content of these files as it is. Without
/// those that are no plain files, can't be read, or did not fit in the time.
fn ids_of<'a>(
    reader: &Reader<'_>,
    files: &[&'a Name],
    within: &Deadline,
) -> HashMap<&'a Name, String> {
    let mut ids = HashMap::new();
    let options = || within.options(COMPARE_LIMIT);
    if files.is_empty() || reader.git.check_programs(reader.path, options()).is_err() {
        return ids;
    }
    let is_plain = |name: &&&Name| {
        let meta = reader.path.join(name).symlink_metadata();
        meta.is_ok_and(|meta| meta.is_file())
    };
    let files: Vec<&Name> = files.iter().filter(is_plain).copied().collect();
    for files in files.chunks(COMPARED_AT_ONCE) {
        let args = Args::new("hash-object").opt("--no-filters");
        let args = files.iter().fold(args, |args, name| args.path(name));
        let answer = match reader.git.read_checked(reader.path, &args, options()) {
            Ok(output) => String::from_utf8_lossy(&output.stdout).into_owned(),
            Err(GitError::TimedOut | GitError::Cancelled) => break,
            Err(_) => continue,
        };
        let answer: Vec<&str> = answer.lines().collect();
        if answer.len() == files.len() {
            ids.extend(
                files
                    .iter()
                    .copied()
                    .zip(answer.into_iter().map(String::from)),
            );
        }
    }
    ids
}

#[cfg(test)]
mod tests;
