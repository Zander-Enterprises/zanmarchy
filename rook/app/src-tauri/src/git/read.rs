//! What all reads of a repository share: the `Reader` that runs them, names
//! as bytes, and the parts of Git's answers that several of them hold.

use std::borrow::Borrow;
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};

use super::run::{Args, Cancel, Git, GitError, Kind as CallKind, Options};

/// Git's modes for a file that is not there, and for the special kinds.
pub(super) const NO_FILE: &str = "000000";
pub(super) const SUBMODULE: &str = "160000";
pub(super) const LINK: &str = "120000";

/// A file or branch name, byte for byte as Git has it. It need not be UTF-8,
/// and may hold line breaks.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Name(OsString);

impl Name {
    pub fn new(bytes: &[u8]) -> Name {
        Name(OsString::from_vec(bytes.to_vec()))
    }

    pub fn bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }

    /// For showing only: two different names can look the same here.
    pub fn shown(&self) -> String {
        plain(&String::from_utf8_lossy(self.bytes()), false)
    }

    /// Without the `/` Git puts after an untracked repository's folder.
    pub(super) fn without_slash(&self) -> Name {
        Name::new(self.bytes().strip_suffix(b"/").unwrap_or(self.bytes()))
    }
}

impl AsRef<OsStr> for Name {
    fn as_ref(&self) -> &OsStr {
        &self.0
    }
}

impl AsRef<Path> for Name {
    fn as_ref(&self) -> &Path {
        Path::new(&self.0)
    }
}

/// `shown` for the screen, and `id`, the exact bytes in hex, to tell names
/// apart that look the same.
impl Serialize for Name {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut name = serializer.serialize_struct("Name", 2)?;
        name.serialize_field("shown", &self.shown())?;
        name.serialize_field("id", &hex(self.bytes()))?;
        name.end()
    }
}

/// How many files each list in a text for the owner names.
pub(super) const NAMES_SHOWN: usize = 20;

/// The first names, and how many there are besides. `more`: `files` is itself
/// not the whole list.
pub(super) fn list<N: Borrow<Name>>(files: &[N], more: bool) -> String {
    let shown = files.iter().map(|name| {
        let name: &Name = name.borrow();
        name.shown()
    });
    first_lines(&shown.collect::<Vec<_>>(), more)
}

pub(super) fn first_lines(all: &[String], more: bool) -> String {
    let mut lines: Vec<String> = all.iter().take(NAMES_SHOWN).cloned().collect();
    if more {
        lines.push("and more".into());
    } else if all.len() > NAMES_SHOWN {
        lines.push(format!("and {} more", all.len() - NAMES_SHOWN));
    }
    lines.join("\n")
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether `id` is the whole ID of a commit, as Git writes it: SHA-1 or
/// SHA-256, in lower case.
pub(super) fn is_whole_id(id: &str) -> bool {
    let is_hex = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    matches!(id.len(), 40 | 64) && id.bytes().all(is_hex)
}

/// Untrusted text with control characters, and those that reorder the text
/// around them, written out as escapes such as `\n` and `\u{202e}`.
pub(super) fn plain(text: &str, keep_tabs: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let reorders = matches!(
            c,
            '\u{061c}'
                | '\u{200e}'
                | '\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2066}'..='\u{2069}'
        );
        if (c.is_control() && !(keep_tabs && c == '\t')) || reorders {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

/// What a file looks like from outside. It changes whenever the file does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Stamp([i64; 7]);

impl Stamp {
    pub(super) fn of(meta: &std::fs::Metadata) -> Stamp {
        Stamp([
            i64::from(meta.mode()),
            meta.ino().cast_signed(),
            meta.size().cast_signed(),
            meta.mtime(),
            meta.mtime_nsec(),
            meta.ctime(),
            meta.ctime_nsec(),
        ])
    }

    pub(super) fn bytes(&self) -> Vec<u8> {
        self.0.iter().flat_map(|n| n.to_be_bytes()).collect()
    }
}

/// Reads one repository. `path` is the top of its working folder.
#[derive(Clone, Copy)]
pub struct Reader<'a> {
    pub(super) git: &'a Git,
    pub(super) path: &'a Path,
    pub(super) cancel: Option<&'a Cancel>,
    as_stored: bool,
}

impl<'a> Reader<'a> {
    pub fn new(git: &'a Git, path: &'a Path) -> Reader<'a> {
        Reader {
            git,
            path,
            cancel: None,
            as_stored: false,
        }
    }

    /// Reads commits as they are stored, without `refs/replace` and
    /// `info/grafts`: for the history, and for counting what would be lost.
    pub(super) fn stored(self) -> Reader<'a> {
        Reader {
            as_stored: true,
            ..self
        }
    }

    /// Lets another thread stop these reads.
    pub fn cancel(self, cancel: &'a Cancel) -> Reader<'a> {
        Reader {
            cancel: Some(cancel),
            ..self
        }
    }

    pub(super) fn read(&self, args: &Args) -> Result<Vec<u8>, GitError> {
        self.read_part(args, None)
    }

    /// The first `keep` bytes of an answer that can be of any length. As many
    /// as `keep` mean that it may have been longer.
    pub(super) fn read_part(&self, args: &Args, keep: Option<u64>) -> Result<Vec<u8>, GitError> {
        let options = Options {
            cancel: self.cancel.cloned(),
            as_stored: self.as_stored,
            keep,
            ..Options::default()
        };
        let output = self.git.run(self.path, CallKind::Read, args, options)?;
        Ok(output.stdout)
    }

    /// A read whose answer is one line, such as an object's id.
    pub(super) fn read_line(&self, args: &Args) -> Result<Vec<u8>, GitError> {
        let mut answer = self.read(args)?;
        if answer.last() == Some(&b'\n') {
            answer.pop();
        }
        Ok(answer)
    }

    /// Git's settings whose names match, in the order in which they count: the
    /// last one wins.
    pub(super) fn settings(
        &self,
        pattern: &'static str,
    ) -> Result<Vec<(String, String)>, GitError> {
        let args = Args::new("config")
            .opt("--get-regexp")
            .opt("--null")
            .opt(pattern);
        config_pairs(self.read(&args))
    }

    /// The commit HEAD is at, or the empty tree when there are no commits.
    pub(super) fn head_or_empty(&self) -> Result<String, GitError> {
        match self.head()? {
            Some(id) => Ok(id),
            None => self.empty_tree(),
        }
    }

    /// The commit HEAD is at. None when there are no commits.
    pub(super) fn head(&self) -> Result<Option<String>, GitError> {
        let args = Args::new("rev-parse")
            .opt("--verify")
            .opt("--quiet")
            .name("HEAD");
        match self.read_line(&args) {
            Ok(id) => text(&id).map(Some),
            Err(GitError::Failed { code: Some(1), .. }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Those of `names` that are marked with `git update-index
    /// --assume-unchanged` or `--skip-worktree`. Git does not see changes on the
    /// disk in them: no status shows them, and nothing stops before they go.
    pub(super) fn not_looked_at(&self, names: &HashSet<&Name>) -> Result<Vec<Name>, GitError> {
        let answer = self.read(&Args::new("ls-files").opt("-v").opt("-z"))?;
        let mut found = Vec::new();
        for entry in answer.split(|&b| b == 0).filter(|entry| !entry.is_empty()) {
            // A letter, a space and the name. The letter is a small one for the
            // first mark and an S for the second.
            let [letter, b' ', name @ ..] = entry else {
                return Err(odd("ls-files"));
            };
            if letter.is_ascii_lowercase() || *letter == b'S' {
                let name = Name::new(name);
                if names.contains(&name) {
                    found.push(name);
                }
            }
        }
        Ok(found)
    }

    pub(super) fn empty_tree(&self) -> Result<String, GitError> {
        let format = self.read_line(&Args::new("rev-parse").opt("--show-object-format"))?;
        // Git knows the empty tree by these ids without storing it.
        let empty = match format.as_slice() {
            b"sha256" => "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321",
            _ => "4b825dc642cb6eb9a060e54bf8d69288fbee4904",
        };
        Ok(empty.into())
    }
}

/// A read that failed in Rook's own part of the work.
pub(super) fn failed(message: impl Into<String>) -> GitError {
    GitError::Failed {
        code: None,
        message: message.into(),
    }
}

/// Git answered in a form this code does not know. Never guess: a wrong list
/// leads to a wrong commit.
pub(super) fn odd(what: &str) -> GitError {
    failed(format!("Rook could not read Git's answer ({what})"))
}

/// An id, a mode or a number of Git's.
pub(super) fn text(bytes: &[u8]) -> Result<String, GitError> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Ok(text.to_string()),
        Err(_) => Err(odd("not text")),
    }
}

/// Pairs of key and value from `config --get-regexp --null`, in Git's order:
/// the last one counts. Section and key come in lower case. Git answers 1
/// without a word when nothing matches, or a `--file` does not exist. With a
/// message, 1 means it could not read the settings, which is an error.
pub(super) fn config_pairs(
    answer: Result<Vec<u8>, GitError>,
) -> Result<Vec<(String, String)>, GitError> {
    let answer = match answer {
        Ok(answer) => answer,
        Err(GitError::Failed {
            code: Some(1),
            message,
        }) if message.trim().is_empty() => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let text = String::from_utf8_lossy(&answer);
    Ok(text
        .split('\0')
        .filter(|record| !record.is_empty())
        .map(|record| match record.split_once('\n') {
            Some((key, value)) => (key.to_string(), value.to_string()),
            None => (record.to_string(), String::new()),
        })
        .collect())
}

/// What `ls-files --stage -z` or `--unmerged -z` says about exactly this file,
/// not about a folder's files: `<mode> <id> <stage>` for each entry.
pub(super) fn index_entries<'a>(answer: &'a [u8], path: &Name) -> Result<Vec<&'a [u8]>, GitError> {
    let mut entries = Vec::new();
    for line in answer.split(|&b| b == 0).filter(|line| !line.is_empty()) {
        let tab = line.iter().position(|&b| b == b'\t');
        let (entry, name) = line.split_at(tab.ok_or_else(|| odd("ls-files"))?);
        if &name[1..] == path.bytes() {
            entries.push(entry);
        }
    }
    Ok(entries)
}

/// Git's own record of one changed file: modes, and ids of the content.
#[derive(Debug)]
pub(super) struct Record {
    pub(super) status: u8,
    pub(super) old_mode: String,
    pub(super) new_mode: String,
    pub(super) old_id: String,
    /// Zeros for a file in the working folder.
    pub(super) new_id: String,
    /// The old name of a renamed file.
    pub(super) from: Option<Name>,
    pub(super) path: Name,
}

/// Reads what `--raw -z` prints: `:<mode> <mode> <id> <id> <status>`, then the
/// name or, for a rename, both names, each ended by a NUL.
pub(super) fn records(raw: &[u8]) -> Result<Vec<Record>, GitError> {
    let mut records = Vec::new();
    let mut parts = raw.split(|&b| b == 0);
    while let Some(part) = parts.next() {
        if part.is_empty() {
            continue;
        }
        let line = text(part.strip_prefix(b":").ok_or_else(|| odd("raw diff"))?)?;
        let fields: Vec<&str> = line.split(' ').collect();
        let [old_mode, new_mode, old_id, new_id, status] = fields[..] else {
            return Err(odd("raw diff"));
        };
        let status = *status.as_bytes().first().ok_or_else(|| odd("raw diff"))?;
        let mut name = || {
            let name = parts.next().filter(|name| !name.is_empty());
            name.map(Name::new).ok_or_else(|| odd("raw diff"))
        };
        let from = if status == b'R' { Some(name()?) } else { None };
        records.push(Record {
            status,
            old_mode: old_mode.into(),
            new_mode: new_mode.into(),
            old_id: old_id.into(),
            new_id: new_id.into(),
            from,
            path: name()?,
        });
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_shown_as_plain_text() {
        let name = Name::new(b"a\nb\x1b[31m\xff\xe2\x80\xae.txt");
        assert_eq!(name.shown(), "a\\nb\\u{1b}[31m\u{fffd}\\u{202e}.txt");
        let json = serde_json::to_value(&name).unwrap();
        assert_eq!(json["shown"], name.shown());
        assert_eq!(json["id"], "610a621b5b33316dffe280ae2e747874");
        assert_eq!(plain("a\tb", true), "a\tb");
    }

    #[test]
    fn raw_records_are_read_whole_or_not_at_all() {
        let raw = b":100644 100755 aa bb M\0f\0:100644 100644 aa bb R090\0old\0new\0";
        let records = records(raw).unwrap();
        assert_eq!(records.len(), 2);
        assert_eq!((records[0].status, &records[0].from), (b'M', &None));
        assert_eq!(records[1].from, Some(Name::new(b"old")));
        assert_eq!(records[1].path, Name::new(b"new"));
        let bad: [&[u8]; 4] = [
            b"100644 100755 aa bb M\0f\0",
            b":100644 aa bb M\0f\0",
            b":100644 100755 aa bb M\0",
            b":100644 100644 aa bb R090\0old\0",
        ];
        for raw in bad {
            assert!(super::records(raw).is_err(), "{raw:?}");
        }
    }
}
