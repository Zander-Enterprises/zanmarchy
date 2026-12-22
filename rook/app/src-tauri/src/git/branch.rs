//! Lists, creates and deletes branches. Deleting one always asks first. The
//! rules are in docs/rook-git.md; switching is in `switch.rs`.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::time::Duration;

use serde::Serialize;

use super::confirm::{Action, Confirmations, Dangerous, Question, State};
use super::read::{Name, Reader, failed, hex, odd, plain, text};
use super::repos::{ASK_LIMIT, is_protected, is_protected_by_any};
use super::run::{Args, Cancel, DEFAULT_TIME_LIMIT, Deadline, GitError, Kind, Options};
use super::status::Distance;

/// How many branches are listed. Local ones come first.
pub const BRANCH_LIMIT: usize = 5_000;

/// How much of Git's list is read. Titles in it can be of any length.
const LIST_BYTES: u64 = 16 * 1024 * 1024;

/// How many characters of a commit's title are shown.
pub const TITLE_LIMIT: usize = 500;

const HEADS: &str = "refs/heads/";
const REMOTES: &str = "refs/remotes/";

/// Where a new branch or the history starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// The commit that is checked out.
    Current,
    Local(Name),
    /// Such as `origin/main`, as of the last fetch.
    Remote(Name),
}

impl Place {
    /// The whole name, which can't be taken for a tag, a file or a commit.
    pub(super) fn whole(&self) -> Name {
        match self {
            Place::Current => Name::new(b"HEAD"),
            Place::Local(name) => with_prefix(HEADS, name),
            Place::Remote(name) => with_prefix(REMOTES, name),
        }
    }

    /// Without `refs/heads/` or `refs/remotes/`.
    pub(super) fn short(&self) -> Name {
        match self {
            Place::Current => Name::new(b"HEAD"),
            Place::Local(name) | Place::Remote(name) => name.clone(),
        }
    }
}

fn with_prefix(prefix: &str, name: &Name) -> Name {
    Name::new(&[prefix.as_bytes(), name.bytes()].concat())
}

pub(super) fn whole_local(name: &Name) -> Name {
    with_prefix(HEADS, name)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Branch {
    /// Without `refs/heads/` or `refs/remotes/`.
    pub name: Name,
    pub is_remote: bool,
    pub is_current: bool,
    /// False for every branch while the default branch is not known.
    pub is_default: bool,
    /// Its last commit.
    pub commit: String,
    pub title: String,
    /// In seconds since 1970. None when Git can't read the commit's date.
    pub time: Option<i64>,
    pub upstream: Option<Follows>,
    /// Another working folder of this repository that has it open.
    pub open_in: Option<Name>,
    /// It is only another name for this ref.
    pub points_to: Option<Name>,
}

/// The branch's upstream.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Follows {
    pub name: Name,
    pub standing: Standing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// As of the last fetch.
    Known(Distance),
    /// The upstream does not exist (any more).
    Gone,
    /// Counting took too long.
    NotKnown,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Branches {
    pub branches: Vec<Branch>,
    /// There are more than are listed.
    pub more: bool,
}

/// What the owner is asked before a branch is deleted.
#[derive(Clone, Debug)]
pub struct ToDelete {
    pub commit: String,
    /// Commits that no other local branch, no tag and no remote branch has.
    pub only_here: u64,
    pub question: Question,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Deleted {
    pub commit: String,
    /// The command that makes the branch again.
    pub bring_back: String,
    /// What to say with it: `BRINGS_BACK`.
    pub about: &'static str,
}

/// What the command that makes a deleted branch again does, and how long.
const BRINGS_BACK: &str = "Until Git cleans up, which can remove commits that are on no branch or tag, this brings it back, but not its upstream or its description:";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BranchError {
    BadName,
    NoCommits,
    NoSuchBranch,
    Current,
    Default,
    /// It is open in this other working folder.
    OpenElsewhere(Name),
    /// A half-finished rebase or bisect, here or in another working folder,
    /// goes back to it.
    InAnOperation,
    /// It is only another name for this ref.
    PointsTo(Name),
    /// This ref is only another name for it.
    PointedAtBy(Name),
    /// It failed, and the state after that could not be read.
    Unsure(GitError),
    Git(GitError),
}

impl fmt::Display for BranchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let why = match self {
            BranchError::BadName => {
                "Git does not take this as a branch name, or it holds characters that can't be seen: use letters, digits, `-`, `_`, `.` and `/`."
            }
            BranchError::NoCommits => {
                "This repository has no commits yet, so there is nothing to start a branch from."
            }
            BranchError::NoSuchBranch => "This branch is not there any more: refresh the list.",
            BranchError::Current => {
                "This is the current branch: switch to another one before you delete it."
            }
            BranchError::Default => {
                "This is the default branch, or may be it, so Rook does not delete it."
            }
            BranchError::OpenElsewhere(folder) => {
                return write!(
                    f,
                    "This branch is open in another working folder, {}. If that folder is gone, run `git worktree prune` in a terminal.",
                    folder.shown()
                );
            }
            BranchError::InAnOperation => {
                "A half-finished rebase or bisect still needs this branch: finish or stop that first."
            }
            BranchError::PointsTo(other) => {
                return write!(
                    f,
                    "This is only another name for {}, so Rook leaves it alone.",
                    other.shown()
                );
            }
            BranchError::PointedAtBy(other) => {
                return write!(
                    f,
                    "{} is only another name for this branch and would lead nowhere, so Rook does not delete it.",
                    other.shown()
                );
            }
            BranchError::Unsure(e) => {
                return write!(
                    f,
                    "Something went wrong, and Rook could not read what the repository looks like now: check `git status` in a terminal.\n{e}"
                );
            }
            BranchError::Git(e) => return write!(f, "{e}"),
        };
        f.write_str(why)
    }
}

impl std::error::Error for BranchError {}

impl From<GitError> for BranchError {
    fn from(e: GitError) -> BranchError {
        BranchError::Git(e)
    }
}

/// Fields of one branch, each ended by a NUL.
macro_rules! format_with {
    ($track:literal) => {
        concat!(
            "%(refname)%00%(objectname)%00%(HEAD)%00%(worktreepath)%00%(symref)%00",
            "%(upstream)%00",
            $track,
            "%00%(committerdate:unix)%00%(contents:subject)%00",
        )
    };
}
const FORMAT: &str = format_with!("%(upstream:track,nobracket)");
/// Counting ahead and behind walks the history once for each branch.
const FORMAT_WITHOUT_COUNTS: &str = format_with!("unknown");
const FIELDS: usize = 9;

/// Every local and remote branch, local ones first. `default` is the answer of
/// `repos::default_branch`, which may ask a server, so this does not.
pub fn branches(reader: &Reader<'_>, default: Option<&str>) -> Result<Branches, GitError> {
    branches_within(DEFAULT_TIME_LIMIT, reader, default)
}

fn branches_within(
    time_limit: Duration,
    reader: &Reader<'_>,
    default: Option<&str>,
) -> Result<Branches, GitError> {
    let read = |format: &str| {
        let args = Args::new("for-each-ref")
            .opt_value("--count", (BRANCH_LIMIT + 1).to_string())
            .opt_value("--format", format)
            .opt("refs/heads")
            .opt("refs/remotes");
        let options = Options {
            time_limit,
            cancel: reader.cancel.cloned(),
            keep: Some(LIST_BYTES),
            ..Options::default()
        };
        reader.git.run(reader.path, Kind::Read, &args, options)
    };
    let raw = match read(FORMAT) {
        Err(GitError::TimedOut) => read(FORMAT_WITHOUT_COUNTS)?.stdout,
        output => output?.stdout,
    };
    let is_cut = raw.len() as u64 >= LIST_BYTES;
    parse(&raw, is_cut, default, BRANCH_LIMIT)
}

fn parse(
    raw: &[u8],
    is_cut: bool,
    default: Option<&str>,
    limit: usize,
) -> Result<Branches, GitError> {
    let mut found = Branches {
        branches: Vec::new(),
        more: is_cut,
    };
    let fields: Vec<&[u8]> = raw.split(|&b| b == 0).collect();
    for (number, record) in fields.chunks(FIELDS).enumerate() {
        if record.len() < FIELDS {
            // After the last branch comes only its line break.
            if !is_cut && !matches!(record, [b"" | b"\n"]) {
                return Err(odd("branches"));
            }
            break;
        }
        if number == limit {
            found.more = true;
            break;
        }
        found.branches.extend(branch(record, default)?);
    }
    Ok(found)
}

/// None for `refs/remotes/origin/HEAD` and the like, which only say what the
/// remote's default branch is.
fn branch(record: &[&[u8]], default: Option<&str>) -> Result<Option<Branch>, GitError> {
    let [
        whole,
        commit,
        head,
        folder,
        symref,
        upstream,
        track,
        time,
        title,
    ] = record
    else {
        return Err(odd("branches"));
    };
    let whole = whole.strip_prefix(b"\n").unwrap_or(whole);
    let (name, is_remote) = match whole.strip_prefix(HEADS.as_bytes()) {
        Some(name) => (name, false),
        None => {
            let name = whole.strip_prefix(REMOTES.as_bytes());
            (name.ok_or_else(|| odd("branches"))?, true)
        }
    };
    if is_remote && !symref.is_empty() {
        return Ok(None);
    }
    let is_current = *head == b"*";
    let some = |bytes: &[u8]| (!bytes.is_empty()).then(|| Name::new(bytes));
    Ok(Some(Branch {
        name: Name::new(name),
        is_remote,
        is_current,
        is_default: !is_remote && default.is_some_and(|default| default.as_bytes() == name),
        commit: text(commit)?,
        title: title_of(title),
        time: seconds(time),
        upstream: match some(upstream) {
            Some(whole) => Some(Follows {
                name: short(&whole),
                standing: standing(track)?,
            }),
            None => None,
        },
        open_in: some(folder).filter(|_| !is_current),
        points_to: some(symref).map(|whole| short(&whole)),
    }))
}

fn short(whole: &Name) -> Name {
    let bytes = whole.bytes();
    let prefixes = [HEADS, REMOTES];
    let short = prefixes
        .iter()
        .find_map(|p| bytes.strip_prefix(p.as_bytes()));
    Name::new(short.unwrap_or(bytes))
}

/// `ahead 1, behind 2`, only one of them, nothing when both are at the same
/// commit, `gone`, or the `unknown` of `FORMAT_WITHOUT_COUNTS`.
fn standing(track: &[u8]) -> Result<Standing, GitError> {
    let track = text(track)?;
    match track.as_str() {
        "gone" => return Ok(Standing::Gone),
        "unknown" => return Ok(Standing::NotKnown),
        _ => {}
    }
    let mut distance = Distance {
        ahead: 0,
        behind: 0,
    };
    for part in track.split(", ").filter(|part| !part.is_empty()) {
        let (word, count) = part.split_once(' ').ok_or_else(|| odd("upstream"))?;
        let count = count.parse().map_err(|_| odd("upstream"))?;
        match word {
            "ahead" => distance.ahead = count,
            "behind" => distance.behind = count,
            _ => return Err(odd("upstream")),
        }
    }
    Ok(Standing::Known(distance))
}

/// A commit's title, safe to show and not longer than `TITLE_LIMIT`.
pub(super) fn title_of(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut chars = text.chars();
    let start: String = chars.by_ref().take(TITLE_LIMIT).collect();
    let mut title = plain(&start, false);
    if chars.next().is_some() {
        title.push('…');
    }
    title
}

pub(super) fn seconds(bytes: &[u8]) -> Option<i64> {
    std::str::from_utf8(bytes).ok()?.parse().ok()
}

/// The commit of exactly this ref, given by its whole name. `rev-parse` would
/// also take a tag that is itself called `refs/heads/main`.
pub(super) fn commit_at(reader: &Reader<'_>, whole: &Name) -> Result<Option<String>, GitError> {
    let args = Args::new("for-each-ref")
        .opt_value("--format", "%(refname)%00%(objectname)%00")
        .name(whole);
    let raw = reader.read(&args)?;
    let fields: Vec<&[u8]> = raw.split(|&b| b == 0).collect();
    // The name also stands for every ref in a folder of that name.
    let (records, _) = fields.as_chunks::<2>();
    let mut found = records.iter();
    let found = found.find(|[name, _]| name.strip_prefix(b"\n").unwrap_or(name) == whole.bytes());
    found.map(|[_, commit]| text(commit)).transpose()
}

/// Creates a branch and stays where it is. Git's own rules decide on the name.
pub fn create(reader: &Reader<'_>, name: &str, start: &Place) -> Result<(), BranchError> {
    let new = Name::new(name.as_bytes());
    // Git takes `@` here, but everywhere else it means HEAD.
    if new.shown() != name || name == "@" {
        return Err(BranchError::BadName);
    }
    let check = Args::new("check-ref-format").opt("--branch").name(name);
    match reader.read_line(&check) {
        // Git answers `@{-1}` with the name of the branch before this one.
        Ok(taken) if taken == name.as_bytes() => {}
        Ok(_) | Err(GitError::BadName(_) | GitError::Failed { .. }) => {
            return Err(BranchError::BadName);
        }
        Err(e) => return Err(e.into()),
    }
    let whole = start.whole();
    let commit = match start {
        Place::Current => reader.head()?,
        _ => commit_at(reader, &whole)?,
    };
    let Some(commit) = commit else {
        return Err(match start {
            Place::Current => BranchError::NoCommits,
            _ => BranchError::NoSuchBranch,
        });
    };
    let from = match start {
        Place::Current => Name::new(commit.as_bytes()),
        _ => whole,
    };
    let args = Args::new("branch")
        .opt("--quiet")
        .opt(match start {
            Place::Remote(remote) if is_same_branch(remote, &new) => "--track=direct",
            // `topic` made from `origin/main` must not count as `main` there.
            _ => "--no-track",
        })
        .name(name)
        .name(from);
    let options = Options {
        cancel: reader.cancel.cloned(),
        no_fetch: true,
        ..Options::default()
    };
    reader.git.run(reader.path, Kind::Change, &args, options)?;
    Ok(())
}

/// Whether a remote branch is `<remote>/<name>`, with a remote whose own name
/// holds no `/`.
fn is_same_branch(remote: &Name, name: &Name) -> bool {
    let bytes = remote.bytes();
    let slash = bytes.iter().position(|&b| b == b'/');
    slash.is_some_and(|at| &bytes[at + 1..] == name.bytes())
}

/// The question to put before the owner. It holds for this branch at this
/// commit, with this many commits only there. It may ask servers for their
/// default branches, so it can take a while without a network.
pub fn ask_to_delete(
    reader: &Reader<'_>,
    confirmations: &Confirmations,
    name: &Name,
) -> Result<ToDelete, BranchError> {
    let Some(commit) = commit_at(reader, &whole_local(name))? else {
        return Err(BranchError::NoSuchBranch);
    };
    if let Some(why) = in_use(reader, name)? {
        return Err(why);
    }
    if may_be_default(reader, name)? {
        return Err(BranchError::Default);
    }
    let only_here = only_here(reader, name)?;
    let commits = match only_here {
        0 => "All its commits are also on another local branch, a tag or a remote branch as of the last fetch.".to_string(),
        1 => "1 commit is only there: no other local branch, no tag and no remote branch as of the last fetch has it.".to_string(),
        n => format!("{n} commits are only there: no other local branch, no tag and no remote branch as of the last fetch has them."),
    };
    let description = format!(
        "Delete the local branch {}, now at {commit}? {commits} {BRINGS_BACK} {}",
        name.shown(),
        bring_back(name, &commit)
    );
    let state = state_of(&commit, only_here, false, name);
    let question = confirmations
        .ask(reader.path, action(name), state, description)
        .map_err(|e| failed(format!("Rook could not make a confirmation: {e}")))?;
    Ok(ToDelete {
        commit,
        only_here,
        question,
    })
}

/// Deletes a local branch, only with the token of a question asked before, and
/// only while everything the owner was told still holds.
pub fn delete(
    reader: &Reader<'_>,
    confirmations: &Confirmations,
    token: Option<&str>,
    name: &Name,
) -> Result<Deleted, BranchError> {
    let whole = whole_local(name);
    let Some(commit) = commit_at(reader, &whole)? else {
        return Err(BranchError::NoSuchBranch);
    };
    // Not `git branch -D`: that would also delete a branch that got a new
    // commit in this moment. This one goes only while it is at `commit`.
    let args = Args::new("update-ref")
        .opt("--no-deref")
        .opt("-d")
        .name(&whole)
        .name(&commit);
    let options = Options {
        cancel: reader.cancel.cloned(),
        ..Options::default()
    };
    let deleted = reader.git.change_confirmed(
        reader.path,
        confirmations,
        token,
        &action(name),
        |_| state_now(reader, name),
        &args,
        options,
    );
    match deleted {
        Ok(_) => {}
        Err(e @ (GitError::Refused(_) | GitError::Busy)) => return Err(e.into()),
        Err(e) => {
            // A stop can also come after the branch was gone, during a hook.
            let after = Reader::new(reader.git, reader.path);
            match commit_at(&after, &whole) {
                Ok(None) => {}
                Ok(Some(_)) => return Err(e.into()),
                Err(_) => return Err(BranchError::Unsure(e)),
            }
        }
    }
    // As `git branch -D` does, so that a later branch of this name does not
    // get the old one's upstream. Most branches have no such settings, and
    // Git then fails; the branch is gone either way.
    let mut section = OsString::from("branch.");
    section.push(name);
    let forget = Args::new("config").opt("--remove-section").name(section);
    let _ = reader.git.change(reader.path, &forget);
    Ok(Deleted {
        bring_back: bring_back(name, &commit),
        about: BRINGS_BACK,
        commit,
    })
}

fn action(name: &Name) -> Action {
    Action {
        kind: Dangerous::DeleteBranch,
        // In hex: two names can look the same.
        target: hex(name.bytes()),
    }
}

fn state_of(commit: &str, only_here: u64, is_in_use: bool, name: &Name) -> State {
    State::new(&[
        ("branch", &hex(name.bytes())),
        ("commit", commit),
        ("only here", &only_here.to_string()),
        ("in use", if is_in_use { "yes" } else { "no" }),
    ])
}

/// What `ask_to_delete` told the owner, read again.
fn state_now(reader: &Reader<'_>, name: &Name) -> Result<State, GitError> {
    let Some(commit) = commit_at(reader, &whole_local(name))? else {
        return Ok(state_of("", 0, false, name));
    };
    let is_in_use = in_use(reader, name)?.is_some();
    Ok(state_of(&commit, only_here(reader, name)?, is_in_use, name))
}

/// Why this branch can't go, whatever its commits are.
pub(super) fn in_use(reader: &Reader<'_>, name: &Name) -> Result<Option<BranchError>, GitError> {
    let whole = whole_local(name);
    let refs = Args::new("for-each-ref").opt_value(
        "--format",
        "%(refname)%00%(HEAD)%00%(worktreepath)%00%(symref)%00",
    );
    let raw = reader.read(&refs)?;
    let fields: Vec<&[u8]> = raw.split(|&b| b == 0).collect();
    // Comes last: a switch may ignore it, but none of the other reasons.
    let mut alias = None;
    for [refname, head, folder, symref] in fields.as_chunks::<4>().0 {
        let refname = refname.strip_prefix(b"\n").unwrap_or(refname);
        if *symref == whole.bytes() {
            alias = Some(BranchError::PointedAtBy(Name::new(refname)));
        }
        if refname != whole.bytes() {
            continue;
        }
        if *head == b"*" {
            return Ok(Some(BranchError::Current));
        }
        if !folder.is_empty() {
            return Ok(Some(BranchError::OpenElsewhere(Name::new(folder))));
        }
        if !symref.is_empty() {
            return Ok(Some(BranchError::PointsTo(Name::new(symref))));
        }
    }
    if is_in_an_operation(reader, name)? {
        return Ok(Some(BranchError::InAnOperation));
    }
    Ok(alias)
}

/// During a rebase or a bisect, HEAD is on no branch, and only these files say
/// which one Git goes back to or moves at the end.
const RETURNS_TO: [&str; 4] = [
    "rebase-merge/head-name",
    "rebase-merge/update-refs",
    "rebase-apply/head-name",
    "BISECT_START",
];

fn is_in_an_operation(reader: &Reader<'_>, name: &Name) -> Result<bool, GitError> {
    let common = Args::new("rev-parse")
        .opt("--path-format=absolute")
        .opt("--git-common-dir");
    let common = PathBuf::from(OsString::from_vec(reader.read_line(&common)?));
    let not_read = |e| {
        failed(format!(
            "Rook could not look at the other working folders: {e}"
        ))
    };
    let mut folders = vec![common.clone()];
    match fs::read_dir(common.join("worktrees")) {
        Ok(entries) => {
            for entry in entries {
                folders.push(entry.map_err(not_read)?.path());
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(not_read(e)),
    }
    let whole = whole_local(name);
    for folder in &folders {
        for file in RETURNS_TO {
            let lines = match fs::read(folder.join(file)) {
                Ok(lines) => lines,
                Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                    continue;
                }
                Err(e) => return Err(not_read(e)),
            };
            let mut lines = lines.split(|&b| b == b'\n');
            if lines.any(|line| line == whole.bytes() || line == name.bytes()) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Whether it is the default branch of any remote, or could be one because a
/// remote's is not known.
pub(super) fn may_be_default(reader: &Reader<'_>, name: &Name) -> Result<bool, GitError> {
    let name = String::from_utf8_lossy(name.bytes());
    let remotes = remotes(reader)?;
    if remotes.is_empty() {
        return Ok(is_protected(&name, None));
    }
    let within = Deadline::new(ASK_LIMIT, reader.cancel.cloned());
    let is_default = is_protected_by_any(reader.git, reader.path, &remotes, &name, &within);
    if reader.cancel.is_some_and(Cancel::is_cancelled) {
        return Err(GitError::Cancelled);
    }
    Ok(is_default)
}

fn remotes(reader: &Reader<'_>) -> Result<Vec<String>, GitError> {
    // A remote can have several addresses.
    let remotes: BTreeSet<String> = reader
        .settings(r"^remote\..+\.url$")?
        .iter()
        .filter_map(|(key, _)| key.strip_prefix("remote.")?.strip_suffix(".url"))
        .map(String::from)
        .collect();
    Ok(remotes.into_iter().collect())
}

/// Whether `place` is what a server has of the local branch `name`.
pub(super) fn is_servers_copy(
    reader: &Reader<'_>,
    place: &Place,
    name: &Name,
) -> Result<bool, GitError> {
    let Place::Remote(copy) = place else {
        return Ok(false);
    };
    // Not by the ending alone: `origin/x/main` is another branch than `main`.
    let is_copy = |remote: &String| {
        let rest = copy.bytes().strip_prefix(remote.as_bytes());
        rest.and_then(|rest| rest.strip_prefix(b"/")) == Some(name.bytes())
    };
    Ok(remotes(reader)?.iter().any(is_copy))
}

/// Commits that go with the branch: no other local branch, no tag and no
/// remote branch has them. The stash, notes and HEADs on no branch don't count
/// as having one.
fn only_here(reader: &Reader<'_>, name: &Name) -> Result<u64, GitError> {
    let args = Args::new("rev-list")
        .opt("--count")
        .name(whole_local(name))
        .opt("--not")
        // A pattern, but no branch name can hold `*`, `?`, `[` or `\`. It
        // counts for `--branches` only.
        .opt_value("--exclude", name)
        .opt("--branches")
        .opt("--tags")
        .opt("--remotes")
        .opt("--");
    count(reader, &args)
}

/// Commits at HEAD that nothing else has.
pub(super) fn only_at_head(reader: &Reader<'_>) -> Result<u64, GitError> {
    let args = Args::new("rev-list")
        .opt("--count")
        .opt("HEAD")
        .opt("--not")
        .opt("--branches")
        .opt("--tags")
        .opt("--remotes")
        .opt("--");
    count(reader, &args)
}

fn count(reader: &Reader<'_>, args: &Args) -> Result<u64, GitError> {
    let answer = reader.stored().read_line(args)?;
    text(&answer)?.parse().map_err(|_| odd("count"))
}

fn bring_back(name: &Name, commit: &str) -> String {
    let name = quoted(name).filter(|_| !name.bytes().starts_with(b"-"));
    // For a name that can't be typed, or that Git no longer takes.
    let name = name.unwrap_or_else(|| "'a-new-name'".into());
    format!("git branch {name} {commit}")
}

/// A name for a command that is made to be pasted: it can hold `$`, `;`, a quote
/// and more. None when it holds something that can't be typed, or a `\`: between
/// quotes, fish reads that differently than other shells.
pub(super) fn quoted(name: &Name) -> Option<String> {
    let typed = std::str::from_utf8(name.bytes()).ok()?;
    (typed == name.shown() && !typed.contains('\\'))
        .then(|| format!("'{}'", typed.replace('\'', r"'\''")))
}

#[cfg(test)]
mod tests;
