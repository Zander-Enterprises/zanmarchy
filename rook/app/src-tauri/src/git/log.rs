//! Reads the history in pages, and one commit with its files and their diffs.
//! It never loads the whole history. The rules are in docs/rook-git.md.

use serde::Serialize;

use super::branch::{Place, commit_at, seconds, title_of};
use super::commit::Person;
use super::diff::CommittedDiff;
use super::read::{
    Name, Reader, Record, SUBMODULE, failed, is_whole_id, odd, plain, records, text,
};
use super::run::{Args, GitError};
use super::status::{CHANGE_LIMIT, Change, Kind, kind};

/// The most commits in one page.
pub const PAGE_LIMIT: usize = 500;

/// How much of a page is read. Titles and names can be of any length.
const PAGE_BYTES: u64 = 16 * 1024 * 1024;

/// How many bytes of a commit's message are shown.
pub const MESSAGE_LIMIT: usize = 256 * 1024;

/// How much of one commit is read: the message and what comes before it.
const COMMIT_BYTES: u64 = 1024 * 1024;

/// How many characters of a person's name or address are shown.
const PERSON_LIMIT: usize = 200;

/// A name for a commit in the history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "name", rename_all = "snake_case")]
pub enum Mark {
    /// What is checked out.
    Head,
    Local(Name),
    Remote(Name),
    Tag(Name),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub id: String,
    /// More than one for a merge, none for the first commit.
    pub parents: Vec<String>,
    pub author: Person,
    /// When it was written, in seconds since 1970. None when Git can't read it.
    pub time: Option<i64>,
    pub marks: Vec<Mark>,
    /// This copy of the repository is shallow and ends here: the commit has
    /// parents, but not in this copy.
    pub is_cut_off: bool,
    pub title: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Page {
    pub commits: Vec<Entry>,
    /// There are older ones.
    pub more: bool,
}

/// One file of a commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CommitFile {
    pub path: Name,
    /// The old name of a renamed file.
    pub from: Option<Name>,
    pub kind: Kind,
    pub submodule: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Commit {
    pub entry: Entry,
    pub committer: Person,
    pub committed: Option<i64>,
    /// The whole message, title included, with its line breaks.
    pub message: String,
    /// The message is longer than `MESSAGE_LIMIT`.
    pub message_is_cut: bool,
    /// What it changed since its first parent; for the first commit, all its
    /// files. At most `CHANGE_LIMIT`, and none when `is_cut_off`.
    pub files: Vec<CommitFile>,
    pub total: usize,
    /// The first parent or the empty tree.
    #[serde(skip)]
    base: Option<String>,
}

/// The commit a history starts at. The screen keeps it for all pages, so that
/// they fit together whatever is committed in between. None when the branch
/// does not exist or has no commits yet.
pub fn newest(reader: &Reader<'_>, place: &Place) -> Result<Option<String>, GitError> {
    match place {
        Place::Current => reader.head(),
        _ => commit_at(reader, &place.whole()),
    }
}

/// The fields of an `Entry`. The title comes last: it can be cut off.
const ENTRY: &str = "%H%x00%P%x00%an%x00%ae%x00%at%x00%D%x00%s";
const ENTRY_FIELDS: usize = 7;

/// One page of the history that starts at the commit `start`: at most `count`
/// commits after the first `skip`.
pub fn page(reader: &Reader<'_>, start: &str, skip: usize, count: usize) -> Result<Page, GitError> {
    let count = count.clamp(1, PAGE_LIMIT);
    let args = entries(skip, count).name(commit_id(start)?);
    read_page(reader, args, count)
}

/// At most `count` commits that the commit `from` has and `without` does not.
pub fn between(
    reader: &Reader<'_>,
    from: &str,
    without: &str,
    count: usize,
) -> Result<Page, GitError> {
    let count = count.clamp(1, PAGE_LIMIT);
    let args = entries(0, count)
        .name(commit_id(from)?)
        .name(format!("^{}", commit_id(without)?));
    read_page(reader, args, count)
}

/// Asks for one more than `count`, to learn whether there are more.
fn entries(skip: usize, count: usize) -> Args {
    log(ENTRY)
        .opt("-z")
        .opt_value("--max-count", (count + 1).to_string())
        .opt_value("--skip", skip.to_string())
}

fn read_page(reader: &Reader<'_>, args: Args, count: usize) -> Result<Page, GitError> {
    let raw = reader
        .stored()
        .read_part(&args.opt("--"), Some(PAGE_BYTES))?;
    parse_page(&raw, raw.len() as u64 >= PAGE_BYTES, count)
}

fn parse_page(raw: &[u8], is_cut: bool, count: usize) -> Result<Page, GitError> {
    let mut page = Page {
        commits: Vec::new(),
        more: is_cut,
    };
    let fields: Vec<&[u8]> = raw.split(|&b| b == 0).collect();
    for record in fields.chunks(ENTRY_FIELDS) {
        if record.len() < ENTRY_FIELDS {
            // After the last commit comes nothing.
            if !is_cut && !matches!(record, [b""]) {
                return Err(odd("history"));
            }
            break;
        }
        if page.commits.len() == count {
            page.more = true;
            break;
        }
        page.commits.push(entry(record)?);
    }
    // An empty page that says there is more would be asked for again for ever.
    if is_cut && page.commits.is_empty() {
        return Err(failed("The next commit is too large for Rook to show"));
    }
    Ok(page)
}

/// `log` with every option that a setting could change in what it prints.
fn log(format: &'static str) -> Args {
    Args::new("log")
        .opt("--no-patch")
        // `log.showSignature` would run `gpg` for each commit.
        .opt("--no-show-signature")
        .opt("--encoding=UTF-8")
        .opt("--decorate=full")
        // Given ones win over `log.excludeDecoration`.
        .opt("--decorate-refs=HEAD")
        .opt("--decorate-refs=refs/heads/")
        .opt("--decorate-refs=refs/remotes/")
        .opt("--decorate-refs=refs/tags/")
        .opt_value("--format", format)
}

/// Only a whole id: a name such as `HEAD~3` would mean another commit later.
fn commit_id(id: &str) -> Result<&str, GitError> {
    is_whole_id(id)
        .then_some(id)
        .ok_or_else(|| failed("Rook was given something that is not a commit's id"))
}

fn entry(record: &[&[u8]]) -> Result<Entry, GitError> {
    let [id, parents, name, email, time, marks, title] = record else {
        return Err(odd("history"));
    };
    let (marks, is_cut_off) = parse_marks(marks);
    Ok(Entry {
        id: text(id)?,
        parents: text(parents)?
            .split_whitespace()
            .map(String::from)
            .collect(),
        author: person(name, email),
        time: seconds(time),
        marks,
        is_cut_off,
        title: title_of(title),
    })
}

/// Written by whoever made the commit, so only ever plain text.
fn person(name: &[u8], email: &[u8]) -> Person {
    let short = |bytes: &[u8]| {
        let text = String::from_utf8_lossy(bytes);
        let start: String = text.chars().take(PERSON_LIMIT).collect();
        plain(&start, false)
    };
    Person {
        name: short(name),
        email: short(email),
    }
}

/// Reads `HEAD -> refs/heads/main, tag: refs/tags/v1, grafted`. No name holds a
/// space, but one can hold a comma. With grafts off, `grafted` is where a
/// shallow copy ends.
fn parse_marks(bytes: &[u8]) -> (Vec<Mark>, bool) {
    let mut marks = Vec::new();
    let mut is_cut_off = false;
    let mut words = bytes.split(|&b| b == b' ').peekable();
    while let Some(word) = words.next() {
        let word = match words.peek() {
            Some(_) => word.strip_suffix(b",").unwrap_or(word),
            None => word,
        };
        if word == b"HEAD" {
            marks.push(Mark::Head);
        } else if word == b"grafted" {
            is_cut_off = true;
        } else if let Some(name) = word.strip_prefix(b"refs/heads/") {
            marks.push(Mark::Local(Name::new(name)));
        } else if let Some(name) = word.strip_prefix(b"refs/tags/") {
            marks.push(Mark::Tag(Name::new(name)));
        } else if let Some(name) = word.strip_prefix(b"refs/remotes/") {
            // `origin/HEAD` only says what the remote's default branch is.
            if !name.ends_with(b"/HEAD") {
                marks.push(Mark::Remote(Name::new(name)));
            }
        }
    }
    (marks, is_cut_off)
}

/// The message, last: it can be cut off.
const COMMIT: &str = concat!(
    "%H%x00%P%x00%an%x00%ae%x00%at%x00%D%x00%s%x00",
    "%cn%x00%ce%x00%ct%x00%B",
);
const COMMIT_FIELDS: usize = 11;

/// One commit with its whole message and the files it changed.
pub fn commit(reader: &Reader<'_>, id: &str) -> Result<Commit, GitError> {
    let reader = reader.stored();
    let args = log(COMMIT)
        .opt("--max-count=1")
        .name(commit_id(id)?)
        .opt("--");
    let raw = reader.read_part(&args, Some(COMMIT_BYTES))?;
    let fields: Vec<&[u8]> = raw.splitn(COMMIT_FIELDS, |&b| b == 0).collect();
    if fields.len() < COMMIT_FIELDS {
        return Err(if raw.len() as u64 >= COMMIT_BYTES {
            failed("This commit is too large for Rook to show")
        } else {
            odd("commit")
        });
    }
    let entry = entry(&fields[..ENTRY_FIELDS])?;
    let (message, message_is_cut) = message(fields[COMMIT_FIELDS - 1]);

    let base = match entry.parents.first() {
        _ if entry.is_cut_off => None,
        Some(parent) => Some(parent.clone()),
        None => Some(reader.empty_tree()?),
    };
    let changes = match &base {
        Some(base) => changed_files(&reader, base, &entry.id)?,
        None => Vec::new(),
    };
    let total = changes.len();
    let files = changes.into_iter().take(CHANGE_LIMIT).map(file);
    Ok(Commit {
        committer: person(fields[7], fields[8]),
        committed: seconds(fields[9]),
        message,
        message_is_cut,
        files: files.collect::<Result<_, _>>()?,
        total,
        base,
        entry,
    })
}

/// Its lines, each as plain text, without the empty ones at the end.
fn message(bytes: &[u8]) -> (String, bool) {
    let is_cut = bytes.len() > MESSAGE_LIMIT;
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(MESSAGE_LIMIT)]);
    let lines: Vec<String> = text
        .trim_end()
        .lines()
        .map(|line| plain(line, true))
        .collect();
    (lines.join("\n"), is_cut)
}

fn changed_files(reader: &Reader<'_>, from: &str, to: &str) -> Result<Vec<Record>, GitError> {
    let list = |renames| {
        let args = Args::new("diff-tree")
            .opt("-r")
            .opt("-z")
            .opt("--raw")
            .opt("--no-abbrev")
            .opt(renames)
            .name(from)
            .name(to)
            .opt("--");
        reader.read(&args)
    };
    let raw = match list("--find-renames") {
        // Looking for renames reads the files. A partial clone may not have
        // them, but it can still tell which ones changed.
        Err(GitError::Failed { .. }) => list("--no-renames")?,
        raw => raw?,
    };
    records(&raw)
}

fn file(record: Record) -> Result<CommitFile, GitError> {
    Ok(CommitFile {
        kind: kind(record.status)?.ok_or_else(|| odd("raw diff"))?,
        submodule: record.old_mode == SUBMODULE || record.new_mode == SUBMODULE,
        path: record.path,
        from: record.from,
    })
}

/// The lines that one commit changed in one of its files, with the limits that
/// all diffs have. None when the commit does not have this change.
pub fn commit_diff(
    reader: &Reader<'_>,
    commit: &Commit,
    file: &CommitFile,
) -> Result<Option<CommittedDiff>, GitError> {
    let Some(base) = &commit.base else {
        return Ok(None);
    };
    let change = Change {
        path: file.path.clone(),
        from: file.from.clone(),
        staged: Some(file.kind),
        unstaged: None,
        conflict: None,
        submodule: file.submodule,
    };
    reader
        .stored()
        .diff_committed(base, &commit.entry.id, &change)
}

#[cfg(test)]
pub(super) mod tests;
