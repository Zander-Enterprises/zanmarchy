//! What Rook remembers about a merge it began, so that it can still be aborted
//! exactly after a restart. It is in the Git folder, next to Git's own files.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::super::read::{Name, Reader, Stamp, failed, hex};
use super::super::run::GitError;
use super::super::status::Status;
use super::ToMerge;

const FILE: &str = "rook-merge.json";

/// Reading, writing and running, for the owner, the group and others.
const PLAIN: u32 = 0o777;

/// Names are in hex, because a name need not be text.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(in super::super) struct Record {
    /// The branch merged into, and its commit.
    into: String,
    head: String,
    merge_head: String,
    /// Tells this merge from a later one of the same two commits: see `begun`.
    begun: String,
    /// The branch that is merged.
    from: String,
    /// Permissions of the files that the merge replaces. Git keeps only
    /// whether a file is a program, so a private one would not be private again.
    permissions: BTreeMap<String, u32>,
    /// Each file as the merge should have left it, as `Found::mark` has it.
    left: BTreeMap<String, String>,
}

impl Record {
    pub(super) fn new(
        seen: &ToMerge,
        begun: String,
        permissions: &[(Name, u32)],
        left: &[(Name, String)],
    ) -> Record {
        let modes = permissions.iter();
        let left = left.iter();
        Record {
            into: hex(seen.into.bytes()),
            head: seen.into_commit.clone(),
            merge_head: seen.from_commit.clone(),
            begun,
            from: hex(seen.from.short().bytes()),
            permissions: modes.map(|(n, mode)| (hex(n.bytes()), *mode)).collect(),
            left: left.map(|(n, m)| (hex(n.bytes()), m.clone())).collect(),
        }
    }

    /// Whether this is the merge that is under way now.
    pub(super) fn fits(&self, now: &Status, merge_head: &str, begun: &str) -> bool {
        let into = now.branch.as_ref().map(|name| hex(name.bytes()));
        into.as_ref() == Some(&self.into)
            && now.commit.as_ref() == Some(&self.head)
            && self.merge_head == merge_head
            && self.begun == begun
    }

    /// Rook writes only plain permissions, so anything else is not its own.
    fn is_sound(&self) -> bool {
        self.permissions.values().all(|mode| mode & !PLAIN == 0)
    }

    /// The branch that is merged.
    pub(super) fn from(&self) -> Option<Name> {
        unhex(&self.from).map(|bytes| Name::new(&bytes))
    }

    /// Of every file whose permissions before the merge are known.
    pub(super) fn permissions(&self) -> impl Iterator<Item = (Name, u32)> {
        let known = self.permissions.iter();
        known.filter_map(|(name, mode)| Some((Name::new(&unhex(name)?), mode & PLAIN)))
    }

    /// The mark of the file as the merge should have left it. None when that is
    /// not known.
    pub(super) fn left(&self, name: &Name) -> Option<&str> {
        self.left.get(&hex(name.bytes())).map(String::as_str)
    }

    /// Written whole to the disk under another name first.
    pub(super) fn write(&self, reader: &Reader<'_>) -> Result<(), GitError> {
        let path = path(reader)?;
        let beside = path.with_extension("new");
        let written = || -> io::Result<()> {
            let text = serde_json::to_vec(self)?;
            // One that a stopped Rook left behind.
            let _ = fs::remove_file(&beside);
            let mut file = File::options()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&beside)?;
            file.write_all(&text)?;
            file.sync_all()?;
            fs::rename(&beside, &path)
        };
        written().map_err(|e| failed(format!("Rook could not note down the merge: {e}")))
    }
}

fn path(reader: &Reader<'_>) -> Result<PathBuf, GitError> {
    Ok(reader.git_folder()?.join(FILE))
}

/// None when there is none or it can't be read. The merge then counts as begun
/// outside Rook, which always asks and copies.
pub(super) fn read(reader: &Reader<'_>) -> Result<Option<Record>, GitError> {
    let text = fs::read(path(reader)?).ok();
    let record: Option<Record> = text.and_then(|text| serde_json::from_slice(&text).ok());
    Ok(record.filter(Record::is_sound))
}

/// What only the merge under way has: Git writes `MERGE_HEAD` anew for each, so
/// its inode number and times differ even for the same two commits.
pub(super) fn begun(reader: &Reader<'_>) -> Result<String, GitError> {
    let meta = reader.git_folder()?.join("MERGE_HEAD").symlink_metadata();
    let meta = meta.map_err(|e| failed(format!("Rook could not look at MERGE_HEAD: {e}")))?;
    Ok(hex(&Stamp::of(&meta).bytes()))
}

/// After the merge has ended. If it ended outside Rook, the file stays, but it
/// fits no later merge: see `begun`.
pub(in super::super) fn remove(reader: &Reader<'_>) {
    if let Ok(path) = path(reader) {
        let _ = fs::remove_file(path);
    }
}

/// The commits that the merge under way brings in: one, or several for a merge
/// of many branches at once. Empty without a merge.
pub(in super::super) fn heads(reader: &Reader<'_>) -> Result<Vec<String>, GitError> {
    let text = match fs::read_to_string(reader.git_folder()?.join("MERGE_HEAD")) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(failed(format!("Rook could not read MERGE_HEAD: {e}"))),
    };
    Ok(text.lines().map(String::from).collect())
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    let byte = |pair: &[u8; 2]| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok();
    pairs.iter().map(byte).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> Record {
        Record {
            into: hex(b"work"),
            head: "a".into(),
            merge_head: "b".into(),
            begun: "c".into(),
            from: hex(b"topic"),
            permissions: BTreeMap::from([(hex(b"f"), 0o600)]),
            left: BTreeMap::new(),
        }
    }

    #[test]
    fn a_record_fits_only_the_very_same_merge() {
        let on = |branch: Option<&[u8]>, commit: Option<&str>| Status {
            branch: branch.map(Name::new),
            commit: commit.map(String::from),
            ..Status::default()
        };
        let same = on(Some(b"work"), Some("a"));
        let record = record();
        assert!(record.fits(&same, "b", "c"));
        assert!(!record.fits(&on(Some(b"other"), Some("a")), "b", "c"));
        assert!(!record.fits(&on(None, Some("a")), "b", "c"));
        assert!(!record.fits(&on(Some(b"work"), Some("x")), "b", "c"));
        assert!(!record.fits(&on(Some(b"work"), None), "b", "c"));
        assert!(!record.fits(&same, "x", "c"));
        assert!(!record.fits(&same, "b", "x"));
    }

    #[test]
    fn a_record_with_other_than_plain_permissions_is_not_rooks() {
        let mut record = record();
        assert!(record.is_sound());
        record.permissions.insert(hex(b"g"), 0o4755);
        assert!(!record.is_sound());
    }

    #[test]
    fn names_come_back_byte_for_byte_and_odd_text_is_refused() {
        let name = b"a\xff\n/b";
        assert_eq!(unhex(&hex(name)).as_deref(), Some(name.as_slice()));
        for bad in ["a", "zz", "\u{e9}"] {
            assert_eq!(unhex(bad), None, "{bad}");
        }
    }
}
